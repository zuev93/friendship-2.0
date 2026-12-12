use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::usb::Driver;
use embassy_usb::class::cdc_acm::CdcAcmClass;

use crate::app::events::{CPU_PERCENT, FRONT_STATS, RAM_STATS};
use crate::fw_update::{
    self, data_payload, encode_response, parse_frame, Command, FwError, FwSession, FwTarget,
    Response, BANK_SIZE, ERASE_SIZE, FRAME_SOF, MAX_CHUNK, WRITE_SIZE,
};
use crate::front_panel::tasks::fw_ui_sender::FwUiEmitter;
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

type UsbDriver = Driver<'static, stm_peripherals::USB>;

const FW_VERSION: u32 = 3;

#[instrumented(TaskId::CliTask)]
#[embassy_executor::task]
pub async fn cli_task(mut cdc: CdcAcmClass<'static, UsbDriver>) {
    let mut text_buf = [0u8; 128];
    let mut bin_buf = [0u8; 8 + 4 + MAX_CHUNK];
    let mut session = FwSession::new();
    let mut ui = FwUiEmitter::new();

    loop {
        cdc.wait_connection().await;
        let mut text_pos: usize = 0;
        let mut bin_len: usize = 0;
        session.abort();

        loop {
            let mut read_buf = [0u8; 64];
            let n = match cdc.read_packet(&mut read_buf).await {
                Ok(n) => n,
                Err(_) => break,
            };

            let mut i = 0usize;
            while i < n {
                if bin_len > 0 || read_buf[i] == FRAME_SOF {
                    let space = bin_buf.len() - bin_len;
                    let take = (n - i).min(space);
                    bin_buf[bin_len..bin_len + take].copy_from_slice(&read_buf[i..i + take]);
                    bin_len += take;
                    i += take;

                    match try_handle_binary(&mut cdc, &mut session, &mut ui, &bin_buf[..bin_len]).await {
                        Ok(Some(consumed)) => {
                            bin_buf.copy_within(consumed..bin_len, 0);
                            bin_len -= consumed;
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                } else {
                    let byte = read_buf[i];
                    i += 1;
                    if byte == b'\n' || byte == b'\r' {
                        if text_pos > 0 {
                            if write_text_response(&mut cdc, &mut session, &text_buf[..text_pos])
                                .await
                                .is_err()
                            {
                                text_pos = 0;
                                break;
                            }
                            text_pos = 0;
                        }
                    } else if text_pos < text_buf.len() {
                        text_buf[text_pos] = byte;
                        text_pos += 1;
                    }
                }
            }
        }
    }
}

async fn try_handle_binary(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    session: &mut FwSession,
    ui: &mut FwUiEmitter,
    buf: &[u8],
) -> Result<Option<usize>, embassy_usb::driver::EndpointError> {
    match parse_frame(buf) {
        Ok((cmd, total, _payload_off)) => {
            let resp = dispatch_fw(session, ui, cmd, buf).await;
            write_bin_response(cdc, resp).await?;
            Ok(Some(total))
        }
        Err(fw_update::FrameError::Short) => Ok(None),
        Err(_) => {
            if !buf.is_empty() && buf[0] != FRAME_SOF {
                return Ok(Some(1));
            }
            if buf.len() >= 4 {
                write_bin_response(cdc, Response::Err(FwError::BadState.code())).await?;
                return Ok(Some(1));
            }
            Ok(None)
        }
    }
}

async fn dispatch_fw(
    session: &mut FwSession,
    ui: &mut FwUiEmitter,
    cmd: Command,
    buf: &[u8],
) -> Response {
    match cmd {
        Command::Info => {
            let swap = {
                #[cfg(target_os = "none")]
                {
                    if fw_update::banks_swapped() {
                        1
                    } else {
                        0
                    }
                }
                #[cfg(not(target_os = "none"))]
                {
                    0
                }
            };
            let (active_base, inactive_base) = {
                #[cfg(target_os = "none")]
                {
                    (fw_update::active_base(), fw_update::inactive_base())
                }
                #[cfg(not(target_os = "none"))]
                {
                    (0x0800_0000, 0x0810_0000)
                }
            };
            Response::Info {
                target_mask: 0x03,
                bank_size: BANK_SIZE,
                write_size: WRITE_SIZE as u16,
                erase_size: ERASE_SIZE as u16,
                swap,
                version: FW_VERSION,
                active_base,
                inactive_base,
            }
        }
        Command::Begin {
            target,
            size,
            crc32,
        } => match session.begin(target, size, crc32) {
            Ok(FwTarget::Main) => {
                #[cfg(target_os = "none")]
                {
                    let span = session.erase_span();
                    ui.begin(size);
                    embassy_time::Timer::after(embassy_time::Duration::from_millis(30)).await;
                    match fw_update::erase_inactive_bank(span) {
                        Ok(()) => {
                            session.mark_erased();
                            ui.data(0);
                            Response::Ok
                        }
                        Err(e) => {
                            session.abort();
                            ui.fail(e.code());
                            Response::Err(e.code())
                        }
                    }
                }
                #[cfg(not(target_os = "none"))]
                {
                    session.mark_erased();
                    Response::Ok
                }
            }
            Ok(FwTarget::Front) => {
                #[cfg(target_os = "none")]
                {
                    match crate::front_panel::fw_proxy::FrontProxy::begin(size, crc32).await {
                        Ok(()) => {
                            session.mark_erased();
                            Response::Ok
                        }
                        Err(e) => {
                            session.abort();
                            crate::front_panel::fw_proxy::FrontProxy::error_response(e)
                        }
                    }
                }
                #[cfg(not(target_os = "none"))]
                {
                    session.mark_erased();
                    Response::Ok
                }
            }
            Err(e) => Response::Err(e.code()),
        },
        Command::Data { offset, data_len } => {
            let data = data_payload(buf, data_len);
            match session.target() {
                Some(FwTarget::Main) => {
                    #[cfg(target_os = "none")]
                    {
                        match session.accept_data(offset, data, |off, unit| {
                            fw_update::write_inactive_unit(off, unit)
                        }) {
                            Ok(()) => {
                                ui.data(session.next_offset);
                                Response::Ok
                            }
                            Err(e) => {
                                ui.fail(e.code());
                                Response::Err(e.code())
                            }
                        }
                    }
                    #[cfg(not(target_os = "none"))]
                    {
                        match session.accept_data(offset, data, |_, _| Ok(())) {
                            Ok(()) => Response::Ok,
                            Err(e) => Response::Err(e.code()),
                        }
                    }
                }
                Some(FwTarget::Front) => {
                    let Some(end) = offset.checked_add(data.len() as u32) else {
                        return Response::Err(FwError::BadOffset.code());
                    };
                    #[cfg(target_os = "none")]
                    {
                        if !crate::front_panel::fw_proxy::FrontProxy::session_open() {
                            session.abort();
                            return Response::Err(FwError::BadState.code());
                        }
                        if offset < session.next_offset && end == session.next_offset {
                            return Response::Ok;
                        }
                        match crate::front_panel::fw_proxy::FrontProxy::data(offset, data).await {
                            Ok(()) => {
                                session.mark_front_progress(end);
                                Response::Ok
                            }
                            Err(e) => crate::front_panel::fw_proxy::FrontProxy::error_response(e),
                        }
                    }
                    #[cfg(not(target_os = "none"))]
                    {
                        session.mark_front_progress(end);
                        Response::Ok
                    }
                }
                None => Response::Err(FwError::BadState.code()),
            }
        }
        Command::Commit => match session.target() {
            Some(FwTarget::Main) => match session.prepare_commit() {
                Ok((_t, size, crc)) => {
                    #[cfg(target_os = "none")]
                    {
                        ui.verify();
                        match fw_update::verify_inactive(size, crc) {
                            Ok(()) => match fw_update::write_image_meta(size, crc) {
                                Ok(()) => {
                                    fw_update::note_staged(size);
                                    ui.staged_ok();
                                    Response::Ok
                                }
                                Err(e) => {
                                    session.abort();
                                    ui.fail(e.code());
                                    Response::Err(e.code())
                                }
                            },
                            Err(e) => {
                                session.abort();
                                ui.fail(e.code());
                                Response::Err(e.code())
                            }
                        }
                    }
                    #[cfg(not(target_os = "none"))]
                    {
                        let _ = (size, crc);
                        Response::Ok
                    }
                }
                Err(e) => Response::Err(e.code()),
            },
            Some(FwTarget::Front) => {
                #[cfg(target_os = "none")]
                {
                    if !crate::front_panel::fw_proxy::FrontProxy::session_open() {
                        session.abort();
                        return Response::Err(FwError::BadState.code());
                    }
                    match crate::front_panel::fw_proxy::FrontProxy::commit().await {
                        Ok(()) => {
                            session.mark_front_ready();
                            Response::Ok
                        }
                        Err(e) => crate::front_panel::fw_proxy::FrontProxy::error_response(e),
                    }
                }
                #[cfg(not(target_os = "none"))]
                {
                    session.mark_front_ready();
                    Response::Ok
                }
            }
            None => Response::Err(FwError::BadState.code()),
        },
        Command::Abort => {
            #[cfg(target_os = "none")]
            let front_err = if session.target() == Some(FwTarget::Front) {
                crate::front_panel::fw_proxy::FrontProxy::abort().await.err()
            } else {
                None
            };
            #[cfg(not(target_os = "none"))]
            let front_err: Option<crate::front_panel::fw_front_error::FrontError> = None;
            if session.target() == Some(FwTarget::Main) {
                ui.clear();
            }
            session.abort();
            match front_err {
                #[cfg(target_os = "none")]
                Some(e) => crate::front_panel::fw_proxy::FrontProxy::error_response(e),
                #[cfg(not(target_os = "none"))]
                Some(e) => Response::Err(e.code()),
                None => Response::Ok,
            }
        }
        Command::Status => {
            let (state, offset, size, error) = session.status_tuple();
            Response::Status {
                state,
                offset,
                size,
                error,
            }
        }
        Command::EnterDfu => {
            #[cfg(target_os = "none")]
            fw_update::SystemDfu::jump();
            #[cfg(not(target_os = "none"))]
            Response::Ok
        }
    }
}

async fn write_bin_response(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    resp: Response,
) -> Result<(), embassy_usb::driver::EndpointError> {
    let mut out = [0u8; 64];
    let n = encode_response(resp, &mut out);
    if n == 0 {
        return Ok(());
    }
    cdc.write_packet(&out[..n]).await
}

async fn write_text_response(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    session: &mut FwSession,
    cmd: &[u8],
) -> Result<(), embassy_usb::driver::EndpointError> {
    if cmd == b"version" {
        let mut line = [0u8; 64];
        let prefix = b"Druzhba-M v";
        let ver = env!("FW_VERSION").as_bytes();
        line[..prefix.len()].copy_from_slice(prefix);
        line[prefix.len()..prefix.len() + ver.len()].copy_from_slice(ver);
        let len = prefix.len() + ver.len();
        line[len] = b'\r';
        line[len + 1] = b'\n';
        cdc.write_packet(&line[..len + 2]).await
    } else if cmd == b"status" {
        cdc.write_packet(b"status: ok\r\n").await
    } else if cmd.starts_with(b"echo ") {
        let text = &cmd[5..];
        cdc.write_packet(text).await?;
        cdc.write_packet(b"\r\n").await
    } else if cmd == b"stats" {
        write_stats(cdc).await
    } else if cmd == b"cpu" {
        write_cpu(cdc).await
    } else if cmd == b"polls" {
        write_polls(cdc).await
    } else if cmd == b"vol" || cmd.starts_with(b"vol ") {
        write_vol(cdc, cmd).await
    } else if cmd == b"pwr" || cmd.starts_with(b"pwr ") {
        write_pwr(cdc, cmd).await
    } else if cmd == b"mode" {
        write_mode(cdc).await
    } else if cmd == b"gain" || cmd.starts_with(b"gain ") {
        write_gain(cdc, cmd).await
    } else if cmd == b"presel" || cmd.starts_with(b"presel ") {
        write_presel(cdc, cmd).await
    } else if cmd == b"nb" || cmd.starts_with(b"nb ") {
        write_nb(cdc, cmd).await
    } else if cmd == b"errors" {
        write_errors(cdc).await
    } else if cmd == b"power" {
        use crate::app::events::MODE_CMD;
        use crate::app::tasks::arbiters::mode::ModeCommand;
        MODE_CMD.signal(ModeCommand::PowerToggle);
        cdc.write_packet(b"power: toggle\r\n").await
    } else if cmd == b"fwinfo" {
        write_fwinfo(cdc, session).await
    } else if cmd == b"frontinfo" {
        write_frontinfo(cdc).await
    } else if cmd == b"frontfw" {
        write_frontfw(cdc).await
    } else if cmd == b"fwtest" {
        write_fwtest(cdc).await
    } else if cmd == b"dfu" {
        cdc.write_packet(b"dfu: jump\r\n").await?;
        #[cfg(target_os = "none")]
        fw_update::SystemDfu::jump();
        #[cfg(not(target_os = "none"))]
        cdc.write_packet(b"dfu: host\r\n").await
    } else if cmd == b"fwactivate" {
        write_fwactivate(cdc).await
    } else if cmd == b"fwbanks" {
        write_fwbanks(cdc).await
    } else if cmd == b"help" {
        cdc.write_packet(
            b"Commands: version, status, stats, cpu, polls, mode, power, errors, gain [att|normal|pre], presel [off|1|2], vol [0-1000], pwr <delta>, nb [50-1750], fwinfo, frontinfo, frontfw, fwtest, fwbanks, fwactivate, dfu, echo <text>, help\r\n",
        )
        .await
    } else {
        cdc.write_packet(b"?\r\n").await
    }
}

async fn write_errors(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    use common::log::{LogRecord, Severity, Source};

    fn write_u32_into(buf: &mut [u8], mut pos: usize, val: u32) -> usize {
        if val == 0 {
            buf[pos] = b'0';
            return pos + 1;
        }
        let mut digits = [0u8; 10];
        let mut n = val;
        let mut count = 0;
        while n > 0 {
            digits[count] = b'0' + (n % 10) as u8;
            n /= 10;
            count += 1;
        }
        for i in (0..count).rev() {
            buf[pos] = digits[i];
            pos += 1;
        }
        pos
    }

    let store = crate::log_task::init_store();
    let mut buf = [LogRecord::new(Severity::Warn, Source::Main, "", 0, ""); 32];
    let n = {
        let s = store.lock().await;
        s.recent(&mut buf)
    };
    if n == 0 {
        return cdc.write_packet(b"errors: none\r\n").await;
    }
    for rec in buf.iter().take(n) {
        let mut line = [0u8; 64];
        let mut pos = 0;
        line[pos] = rec.severity.letter();
        pos += 1;
        line[pos] = b' ';
        pos += 1;
        let module = rec.module_str().as_bytes();
        let m = module.len().min(8);
        line[pos..pos + m].copy_from_slice(&module[..m]);
        pos += m;
        line[pos] = b' ';
        pos += 1;
        pos = write_u32_into(&mut line, pos, rec.uptime_secs);
        let sep = b"s ";
        line[pos..pos + sep.len()].copy_from_slice(sep);
        pos += sep.len();
        let text = rec.text_str().as_bytes();
        let room = line.len() - pos - 2;
        let t = text.len().min(room);
        line[pos..pos + t].copy_from_slice(&text[..t]);
        pos += t;
        line[pos] = b'\r';
        line[pos + 1] = b'\n';
        cdc.write_packet(&line[..pos + 2]).await?;
    }
    Ok(())
}

async fn write_mode(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    use crate::app::events::MODE;
    use crate::app::types::Mode;

    let name: &[u8] = match MODE.try_get() {
        Some(Mode::Booting) => b"mode: Booting\r\n",
        Some(Mode::StandBy) => b"mode: StandBy\r\n",
        Some(Mode::WarmUp(_)) => b"mode: WarmUp\r\n",
        Some(Mode::CoolDown) => b"mode: CoolDown\r\n",
        Some(Mode::Rx) => b"mode: Rx\r\n",
        Some(Mode::Tx) => b"mode: Tx\r\n",
        Some(Mode::Degraded) => b"mode: Degraded\r\n",
        None => b"mode: ?\r\n",
    };
    cdc.write_packet(name).await
}

async fn write_presel(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    cmd: &[u8],
) -> Result<(), embassy_usb::driver::EndpointError> {
    use crate::app::events::PRESELECTOR_MODE;
    use crate::app::tasks::arbiters::preselector_mode::PRESELECTOR_MODE_CMD;
    use crate::front_panel::cursor_fields::PreselectorControl;

    if let Some(arg) = cmd.strip_prefix(b"presel ") {
        let mode = core::str::from_utf8(arg)
            .ok()
            .and_then(PreselectorControl::parse);
        return match mode {
            Some(mode) => {
                PRESELECTOR_MODE_CMD.signal(mode);
                cdc.write_packet(PreselectorControl::name(mode)).await
            }
            None => cdc.write_packet(b"usage: presel off|1|2\r\n").await,
        };
    }

    match PRESELECTOR_MODE.try_get() {
        Some(mode) => cdc.write_packet(PreselectorControl::name(mode)).await,
        None => cdc.write_packet(b"presel: ?\r\n").await,
    }
}

async fn write_gain(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    cmd: &[u8],
) -> Result<(), embassy_usb::driver::EndpointError> {
    use crate::app::events::RF_GAIN_MODE;
    use crate::app::tasks::arbiters::rf_gain_mode::{RfGainModeCommand, RF_GAIN_MODE_CMD};
    use crate::app::types::RfGainMode;

    if let Some(arg) = cmd.strip_prefix(b"gain ") {
        let arg = core::str::from_utf8(arg).unwrap_or("").trim();
        let mode = if arg.eq_ignore_ascii_case("att") {
            Some(RfGainMode::Attenuator)
        } else if arg.eq_ignore_ascii_case("normal") {
            Some(RfGainMode::Normal)
        } else if arg.eq_ignore_ascii_case("pre") {
            Some(RfGainMode::Preamp)
        } else {
            None
        };
        if let Some(mode) = mode {
            RF_GAIN_MODE_CMD.signal(RfGainModeCommand::Set(mode));
            let name: &[u8] = match mode {
                RfGainMode::Attenuator => b"gain: att\r\n",
                RfGainMode::Normal => b"gain: normal\r\n",
                RfGainMode::Preamp => b"gain: pre\r\n",
            };
            return cdc.write_packet(name).await;
        }
    }

    let name: &[u8] = match RF_GAIN_MODE.try_get() {
        Some(RfGainMode::Attenuator) => b"gain: att\r\n",
        Some(RfGainMode::Normal) => b"gain: normal\r\n",
        Some(RfGainMode::Preamp) => b"gain: pre\r\n",
        None => b"gain: ?\r\n",
    };
    cdc.write_packet(name).await
}

async fn write_nb(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    cmd: &[u8],
) -> Result<(), embassy_usb::driver::EndpointError> {
    use crate::app::events::NB_LEVEL;
    use crate::app::tasks::arbiters::nb_level::{NbLevelCommand, NB_LEVEL_CMD};
    use crate::app::types::NbLevel;
    use crate::main_board::modules::crystal_filter::CrystalFilter;

    if let Some(arg) = cmd.strip_prefix(b"nb ") {
        let arg = core::str::from_utf8(arg).unwrap_or("").trim();
        if let Ok(mv) = arg.parse::<u32>() {
            let level = CrystalFilter::level_for_delta_mv(mv);
            NB_LEVEL_CMD.signal(NbLevelCommand::Set(level.raw()));
            let actual = CrystalFilter::nb_delta_mv(level);
            let mut line = [0u8; 32];
            let len = write_u32_line(&mut line, b"nb: ", actual);
            return cdc.write_packet(&line[..len]).await;
        }
        return cdc.write_packet(b"nb: ?\r\n").await;
    }

    let level = NB_LEVEL.try_get().unwrap_or(NbLevel::new(0));
    let actual = CrystalFilter::nb_delta_mv(level);
    let mut line = [0u8; 32];
    let len = write_u32_line(&mut line, b"nb: ", actual);
    cdc.write_packet(&line[..len]).await
}

async fn write_vol(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    cmd: &[u8],
) -> Result<(), embassy_usb::driver::EndpointError> {
    use crate::app::tasks::arbiters::volume::VolumeCmd;

    if cmd.starts_with(b"vol ") {
        let arg = core::str::from_utf8(&cmd[4..]).unwrap_or("");
        if let Ok(v) = arg.trim().parse::<i16>() {
            VolumeCmd::set(v);
        }
    }

    let mut line = [0u8; 32];
    let len = write_u32_line(&mut line, b"vol: ", VolumeCmd::current_raw() as u32);
    cdc.write_packet(&line[..len]).await?;
    let len = write_u32_line(&mut line, b"gain: ", VolumeCmd::gain_u8() as u32);
    cdc.write_packet(&line[..len]).await
}

async fn write_pwr(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    cmd: &[u8],
) -> Result<(), embassy_usb::driver::EndpointError> {
    use crate::app::tasks::arbiters::rf_power::RF_POWER_CMD;

    if let Some(arg) = cmd.strip_prefix(b"pwr ") {
        let arg = core::str::from_utf8(arg).unwrap_or("").trim();
        match arg.parse::<i16>() {
            Ok(v) => RF_POWER_CMD.signal(v),
            Err(_) => return cdc.write_packet(b"pwr: ?\r\n").await,
        }
    }
    cdc.write_packet(b"pwr: delta\r\n").await
}

async fn write_fwactivate(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    #[cfg(target_os = "none")]
    {
        let size = fw_update::staged_size();
        if size == 0 || !fw_update::inactive_looks_bootable() {
            return cdc.write_packet(b"fwactivate: not_bootable\r\n").await;
        }
        cdc.write_packet(b"fwactivate: swap reset\r\n").await?;
        FwUiEmitter::rebooting(size);
        embassy_time::Timer::after(embassy_time::Duration::from_millis(30)).await;
        match fw_update::perform_bank_swap() {
            Ok(()) => fw_update::system_reset(),
            Err(e) => {
                let mut line = [0u8; 32];
                let len = write_u32_line(&mut line, b"fwactivate: err=", e.code() as u32);
                cdc.write_packet(&line[..len]).await
            }
        }
    }
    #[cfg(not(target_os = "none"))]
    {
        cdc.write_packet(b"fwactivate: host\r\n").await
    }
}

async fn write_fwbanks(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    #[cfg(target_os = "none")]
    {
        let mut line = [0u8; 64];
        let swap = if fw_update::banks_swapped() {
            1u32
        } else {
            0u32
        };
        let len = write_u32_line(&mut line, b"swap: ", swap);
        cdc.write_packet(&line[..len]).await?;
        let len = write_u32_hex_line(&mut line, b"optcr: ", fw_update::optcr_raw());
        cdc.write_packet(&line[..len]).await?;
        let len = write_u32_hex_line(&mut line, b"optsr: ", fw_update::optsr_cur_raw());
        cdc.write_packet(&line[..len]).await?;

        let mut w = [0u32; 4];
        fw_update::read_flash_words(0x0800_0000, &mut w);
        cdc.write_packet(b"b0:\r\n").await?;
        for v in w {
            let len = write_u32_hex_line(&mut line, b" ", v);
            cdc.write_packet(&line[..len]).await?;
        }
        fw_update::read_flash_words(0x0810_0000, &mut w);
        cdc.write_packet(b"b1:\r\n").await?;
        for v in w {
            let len = write_u32_hex_line(&mut line, b" ", v);
            cdc.write_packet(&line[..len]).await?;
        }
        let bootable = if fw_update::inactive_looks_bootable() {
            1u32
        } else {
            0u32
        };
        let len = write_u32_line(&mut line, b"inactive_bootable: ", bootable);
        cdc.write_packet(&line[..len]).await
    }
    #[cfg(not(target_os = "none"))]
    {
        cdc.write_packet(b"fwbanks: host\r\n").await
    }
}

async fn write_fwtest(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    #[cfg(target_os = "none")]
    {
        match fw_update::test_inactive_write() {
            Ok(word) => {
                let mut line = [0u8; 48];
                let len = write_u32_line(&mut line, b"fwtest_ok: 0x", word);
                // write as hex-ish decimal for simplicity
                cdc.write_packet(b"fwtest: ok\r\n").await?;
                cdc.write_packet(&line[..len]).await
            }
            Err(e) => {
                let mut line = [0u8; 48];
                let len = write_u32_line(&mut line, b"fwtest_err: ", e.code() as u32);
                cdc.write_packet(&line[..len]).await?;
                let len = write_u32_hex_line(&mut line, b"nscr: ", fw_update::FlashTrace::nscr());
                cdc.write_packet(&line[..len]).await?;
                let len = write_u32_hex_line(&mut line, b"nssr: ", fw_update::FlashTrace::nssr());
                cdc.write_packet(&line[..len]).await?;
                let len = write_u32_line(&mut line, b"lock: ", fw_update::FlashTrace::lock());
                cdc.write_packet(&line[..len]).await
            }
        }
    }
    #[cfg(not(target_os = "none"))]
    {
        cdc.write_packet(b"fwtest: host\r\n").await
    }
}

async fn write_fwinfo(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
    _session: &mut FwSession,
) -> Result<(), embassy_usb::driver::EndpointError> {
    let swap = {
        #[cfg(target_os = "none")]
        {
            if fw_update::banks_swapped() {
                1u32
            } else {
                0u32
            }
        }
        #[cfg(not(target_os = "none"))]
        {
            0u32
        }
    };
    let mut line = [0u8; 64];
    let prefix = b"fw_version: ";
    let ver = env!("FW_VERSION").as_bytes();
    line[..prefix.len()].copy_from_slice(prefix);
    line[prefix.len()..prefix.len() + ver.len()].copy_from_slice(ver);
    let len = prefix.len() + ver.len();
    line[len] = b'\r';
    line[len + 1] = b'\n';
    cdc.write_packet(&line[..len + 2]).await?;
    let len = write_u32_line(&mut line, b"fw_proto: ", FW_VERSION);
    cdc.write_packet(&line[..len]).await?;
    let len = write_u32_line(&mut line, b"bank_size: ", BANK_SIZE);
    cdc.write_packet(&line[..len]).await?;
    let len = write_u32_line(&mut line, b"swap: ", swap);
    cdc.write_packet(&line[..len]).await?;
    cdc.write_packet(b"targets: main,front\r\n").await
}

async fn write_frontinfo(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    match crate::front_panel::fw_proxy::FrontProxy::info().await {
        Ok(info) => {
            let mut line = [0u8; 64];
            let prefix = b"front_version: ";
            let ver = info.version_bytes();
            line[..prefix.len()].copy_from_slice(prefix);
            line[prefix.len()..prefix.len() + ver.len()].copy_from_slice(ver);
            let len = prefix.len() + ver.len();
            line[len] = b'\r';
            line[len + 1] = b'\n';
            cdc.write_packet(&line[..len + 2]).await?;
            let len = write_u32_line(&mut line, b"front_bank: ", info.swap as u32 + 1);
            cdc.write_packet(&line[..len]).await?;
            let len = write_u32_line(&mut line, b"front_swap: ", info.swap as u32);
            cdc.write_packet(&line[..len]).await?;
            let state: &[u8] = match info.state {
                0 => b"front_fw_state: idle\r\n",
                1 => b"front_fw_state: receiving\r\n",
                2 => b"front_fw_state: ready\r\n",
                3 => b"front_fw_state: committing\r\n",
                4 => b"front_fw_state: error\r\n",
                5 => b"front_fw_state: erasing\r\n",
                _ => b"front_fw_state: unknown\r\n",
            };
            cdc.write_packet(state).await
        }
        Err(_) => cdc.write_packet(b"front_version: unknown\r\n").await,
    }
}

async fn write_frontfw(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    let mut line = [0u8; 64];
    #[cfg(target_os = "none")]
    {
        use crate::front_panel::fw_proxy::FrontProxy;
        let open = if FrontProxy::session_open() { 1 } else { 0 };
        let len = write_u32_line(&mut line, b"front_open: ", open);
        cdc.write_packet(&line[..len]).await?;
        match FrontProxy::status().await {
            Ok(st) => {
                let len = write_u32_line(&mut line, b"front_state: ", st.state as u32);
                cdc.write_packet(&line[..len]).await?;
                let len = write_u32_line(&mut line, b"front_error: ", st.error as u32);
                cdc.write_packet(&line[..len]).await?;
                let len = write_u32_line(&mut line, b"front_offset: ", st.offset);
                cdc.write_packet(&line[..len]).await?;
                let len = write_u32_line(&mut line, b"front_size: ", st.size);
                cdc.write_packet(&line[..len]).await
            }
            Err(e) => {
                let len = write_u32_line(&mut line, b"front_link_error: ", e.code() as u32);
                cdc.write_packet(&line[..len]).await
            }
        }
    }
    #[cfg(not(target_os = "none"))]
    {
        let len = write_u32_line(&mut line, b"front_open: ", 0);
        cdc.write_packet(&line[..len]).await
    }
}

struct LineBuf {
    buf: [u8; 64],
    len: usize,
}

impl LineBuf {
    fn new() -> Self {
        Self {
            buf: [0; 64],
            len: 0,
        }
    }

    fn s(&mut self, t: &[u8]) -> &mut Self {
        let n = t.len().min(62 - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&t[..n]);
        self.len += n;
        self
    }

    fn n(&mut self, mut v: u32) -> &mut Self {
        let mut d = [0u8; 10];
        let mut c = 0;
        loop {
            d[c] = b'0' + (v % 10) as u8;
            c += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        while c > 0 {
            c -= 1;
            self.s(&d[c..c + 1]);
        }
        self
    }

    fn pct(&mut self, hundredths: u32) -> &mut Self {
        self.n(hundredths / 100).s(b".");
        if hundredths % 100 < 10 {
            self.s(b"0");
        }
        self.n(hundredths % 100).s(b"%")
    }

    fn end(&mut self) -> &[u8] {
        self.buf[self.len] = b'\r';
        self.buf[self.len + 1] = b'\n';
        &self.buf[..self.len + 2]
    }
}

async fn write_cpu(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    let hb = crate::front_panel::tasks::spi_receiver::FrontLinkStats::snapshot();
    let mut l = LineBuf::new();
    l.s(b"hb n=").n(hb[0]).s(b" gap=").n(hb[1]).s(b" max=").n(hb[2]).s(b" wake=").n(hb[3]).s(b" idle=").n(hb[4]).s(b" cap=").n(hb[5]);
    cdc.write_packet(l.end()).await?;
    let mut l = LineBuf::new();
    l.s(b"hb front sent=").n(hb[6]).s(b" drop=").n(hb[7]).s(b" qhw=").n(hb[8]);
    cdc.write_packet(l.end()).await?;
    let snap = crate::runtime_stats::cpu_snapshot();
    if !snap.valid {
        return cdc.write_packet(b"cpu: no sample yet (5 s window)\r\n").await;
    }
    let mut l = LineBuf::new();
    l.s(b"window_ms: ").n(snap.window_ms).s(b" up_s: ").n(snap.uptime_s);
    cdc.write_packet(l.end()).await?;
    let mut l = LineBuf::new();
    l.s(b"busy: ").pct(snap.busy_pct as u32).s(b" (no WFE idle)");
    cdc.write_packet(l.end()).await?;
    let mut l = LineBuf::new();
    l.s(b"poll: ").pct(snap.poll_pct as u32).s(b" sched: ").pct(snap.sched_pct as u32);
    cdc.write_packet(l.end()).await?;
    for e in &snap.top[..snap.top_len as usize] {
        let mut l = LineBuf::new();
        l.s(b"  ").s(e.task.name().as_bytes()).s(b" ").pct(e.pct as u32).s(b" ").n(e.ms).s(b"ms");
        cdc.write_packet(l.end()).await?;
    }
    let mut l = LineBuf::new();
    l.s(b"  other ").pct(snap.other_pct as u32).s(b" ").n(snap.other_ms).s(b"ms");
    cdc.write_packet(l.end()).await
}

/// Longest single poll per task since the last `polls`, longest first; the
/// maxima reset on read, so read once, do the action, read again.
async fn write_polls(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    let polls = crate::runtime_stats::take_longest_polls::<10>();
    if polls.is_empty() {
        return cdc.write_packet(b"polls: none\r\n").await;
    }
    for (task, us) in polls {
        let mut l = LineBuf::new();
        l.s(b"poll_max ").s(task.name().as_bytes()).s(b" ").n(us).s(b"us");
        cdc.write_packet(l.end()).await?;
    }
    Ok(())
}

async fn write_stats(
    cdc: &mut CdcAcmClass<'static, UsbDriver>,
) -> Result<(), embassy_usb::driver::EndpointError> {
    let mut line = [0u8; 64];

    let cpu = CPU_PERCENT.try_get().map(|c| c.raw()).unwrap_or(0);
    let len = write_u32_line(&mut line, b"cpu%: ", cpu as u32);
    cdc.write_packet(&line[..len]).await?;

    if let Some(ram) = RAM_STATS.try_get() {
        let len = write_u32_line(&mut line, b"ram_static: ", ram.static_used as u32);
        cdc.write_packet(&line[..len]).await?;
        let len = write_u32_line(&mut line, b"ram_total: ", ram.total_ram as u32);
        cdc.write_packet(&line[..len]).await?;
    }

    if let Some(stats) = FRONT_STATS.try_get() {
        let f = stats.fps();
        let screens = stats.screens();
        let len = write_u32_line(&mut line, b"fps_meter: ", f[0] as u32);
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"rt_meter: ",
            screens[0].render_avg_us as u32,
            screens[0].render_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"pt_meter: ",
            screens[0].present_avg_us as u32,
            screens[0].present_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"sw_meter: ",
            screens[0].spi_wait_avg_us as u32,
            screens[0].spi_wait_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_u32_line(&mut line, b"fps_main: ", f[1] as u32);
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"rt_main: ",
            screens[1].render_avg_us as u32,
            screens[1].render_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"pt_main: ",
            screens[1].present_avg_us as u32,
            screens[1].present_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"sw_main: ",
            screens[1].spi_wait_avg_us as u32,
            screens[1].spi_wait_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_u32_line(&mut line, b"fps_spectrum: ", f[2] as u32);
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"rt_spectrum: ",
            screens[2].render_avg_us as u32,
            screens[2].render_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"pt_spectrum: ",
            screens[2].present_avg_us as u32,
            screens[2].present_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_avg_max_line(
            &mut line,
            b"sw_spectrum: ",
            screens[2].spi_wait_avg_us as u32,
            screens[2].spi_wait_max_us as u32,
        );
        cdc.write_packet(&line[..len]).await?;
        let len = write_u32_line(&mut line, b"front_cpu%: ", stats.front_cpu_percent() as u32);
        cdc.write_packet(&line[..len]).await?;
    }

    {
        use crate::app::audio_path_stats::AudioPathStats;
        let pairs: [(&[u8], u32); 9] = [
            (b"spk_sent: ", AudioPathStats::spk_sent()),
            (b"spk_drop: ", AudioPathStats::spk_drop()),
            (b"i2s_recv: ", AudioPathStats::i2s_recv()),
            (b"i2s_underrun: ", AudioPathStats::i2s_underrun()),
            (b"i2s_write_ok: ", AudioPathStats::i2s_write_ok()),
            (b"i2s_write_fail: ", AudioPathStats::i2s_write_fail()),
            (b"i2s_restart: ", AudioPathStats::i2s_restart()),
            (b"prod_jmax: ", AudioPathStats::prod_bound_jump_max()),
            (b"i2s_jmax: ", AudioPathStats::i2s_bound_jump_max()),
        ];
        for (prefix, val) in pairs {
            let len = write_u32_line(&mut line, prefix, val);
            cdc.write_packet(&line[..len]).await?;
        }
    }

    Ok(())
}

fn write_u32_line(buf: &mut [u8], prefix: &[u8], val: u32) -> usize {
    let mut pos = 0;
    buf[..prefix.len()].copy_from_slice(prefix);
    pos += prefix.len();
    pos = write_u32_digits(buf, pos, val);
    buf[pos] = b'\r';
    buf[pos + 1] = b'\n';
    pos + 2
}

fn write_avg_max_line(buf: &mut [u8], prefix: &[u8], avg: u32, max: u32) -> usize {
    let mut pos = 0;
    buf[..prefix.len()].copy_from_slice(prefix);
    pos += prefix.len();
    pos = write_u32_digits(buf, pos, avg);
    buf[pos] = b'/';
    pos += 1;
    pos = write_u32_digits(buf, pos, max);
    buf[pos] = b'\r';
    buf[pos + 1] = b'\n';
    pos + 2
}

fn write_u32_digits(buf: &mut [u8], mut pos: usize, val: u32) -> usize {
    if val == 0 {
        buf[pos] = b'0';
        return pos + 1;
    }
    let mut digits = [0u8; 10];
    let mut n = val;
    let mut count = 0;
    while n > 0 {
        digits[count] = b'0' + (n % 10) as u8;
        n /= 10;
        count += 1;
    }
    for i in (0..count).rev() {
        buf[pos] = digits[i];
        pos += 1;
    }
    pos
}

fn write_u32_hex_line(buf: &mut [u8], prefix: &[u8], val: u32) -> usize {
    let mut pos = 0;
    buf[..prefix.len()].copy_from_slice(prefix);
    pos += prefix.len();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for i in (0..8).rev() {
        let nibble = ((val >> (i * 4)) & 0xF) as usize;
        buf[pos] = HEX[nibble];
        pos += 1;
    }
    buf[pos] = b'\r';
    buf[pos + 1] = b'\n';
    pos + 2
}
