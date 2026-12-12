use crate::error::BsodError;
use crate::log::{LogRecord, Severity, Source, MODULE_LEN, TEXT_LEN};
use crate::spi_protocol::{PacketSerializable, PacketType, PACKET_SIZE};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WarmUpPhase {
    // Switched rails are coming up; no module touches its chip yet.
    PowerSettle,
    // Rails are settled; modules initialise.
    Init,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    // Initial boot of the device. At this point we enable only essential systems.
    Booting,
    StandBy,
    // Boot before getting ready. At this point we enable all perifery.
    WarmUp(WarmUpPhase),
    // Power-off phase: UI/RF down, rails stay for shutdown work (sample, etc).
    CoolDown,
    Rx,
    Tx,
    // Init of a module failed. UI stays up. RF path stays down.
    Degraded,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransmitMode {
    Usb,
    Lsb,
    Cw,
    Am,
}

impl TransmitMode {
    pub fn next(self) -> Self {
        match self {
            Self::Usb => Self::Lsb,
            Self::Lsb => Self::Cw,
            Self::Cw => Self::Am,
            Self::Am => Self::Usb,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IfGainMode {
    Manual,
    AgcFast,
    AgcSlow,
}

impl IfGainMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Manual => Self::AgcFast,
            Self::AgcFast => Self::AgcSlow,
            Self::AgcSlow => Self::Manual,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RfGainMode {
    Attenuator,
    Normal,
    Preamp,
}

impl RfGainMode {
    pub fn next(self) -> Self {
        match self {
            Self::Attenuator => Self::Normal,
            Self::Normal => Self::Preamp,
            Self::Preamp => Self::Attenuator,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum PreselectorMode {
    Off = 0,
    Pre1 = 1,
    #[default]
    Pre2 = 2,
}

impl PreselectorMode {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Off),
            1 => Some(Self::Pre1),
            2 => Some(Self::Pre2),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ButtonState {
    Released,
    Pressed,
    PressedUp,
    PressedDown,
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonEvent {
    pub id: u8,
    pub state: ButtonState,
}

impl PacketSerializable for ButtonEvent {
    const PACKET_TYPE: PacketType = PacketType::ButtonEvent;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.id;
        payload[1] = match self.state {
            ButtonState::Released => 0,
            ButtonState::Pressed => 1,
            ButtonState::PressedUp => 2,
            ButtonState::PressedDown => 3,
        };
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        let state = match payload[1] {
            0 => ButtonState::Released,
            1 => ButtonState::Pressed,
            2 => ButtonState::PressedUp,
            3 => ButtonState::PressedDown,
            _ => return None,
        };
        Some(Self {
            id: payload[0],
            state,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderDirection {
    Clockwise,
    CounterClockwise,
}

#[derive(Debug, Clone, Copy)]
pub struct EncoderEvent {
    pub id: u8,
    pub direction: EncoderDirection,
    pub steps: i8,
}

impl PacketSerializable for EncoderEvent {
    const PACKET_TYPE: PacketType = PacketType::EncoderEvent;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.id;
        payload[1] = match self.direction {
            EncoderDirection::Clockwise => 1,
            EncoderDirection::CounterClockwise => 0,
        };
        payload[2] = self.steps as u8;
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        Some(Self {
            id: payload[0],
            direction: if payload[1] == 1 {
                EncoderDirection::Clockwise
            } else {
                EncoderDirection::CounterClockwise
            },
            steps: payload[2] as i8,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HeadphonesEvent {
    pub connected: bool,
}

impl PacketSerializable for HeadphonesEvent {
    const PACKET_TYPE: PacketType = PacketType::HeadphonesEvent;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = if self.connected { 1 } else { 0 };
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        Some(Self {
            connected: payload[0] != 0,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LedState {
    Off = 0,
    Red = 1,
    Green = 2,
}

#[derive(Debug, Clone, Copy)]
pub struct LedCommand {
    pub led_id: u8,
    pub state: LedState,
}

impl PacketSerializable for LedCommand {
    const PACKET_TYPE: PacketType = PacketType::LedCommand;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.led_id;
        payload[1] = self.state as u8;
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        let state = match payload[1] {
            0 => LedState::Off,
            1 => LedState::Red,
            2 => LedState::Green,
            _ => LedState::Off,
        };
        Some(Self {
            led_id: payload[0],
            state,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Wm8940Command {
    pub mic_gain: u16,
    pub dac_volume: u8,
    pub enable: bool,
}

impl PacketSerializable for Wm8940Command {
    const PACKET_TYPE: PacketType = PacketType::Wm8940Command;

    fn write_payload(&self, payload: &mut [u8]) {
        let g = self.mic_gain.to_be_bytes();
        payload[0] = g[0];
        payload[1] = g[1];
        payload[2] = self.dac_volume;
        payload[3] = if self.enable { 1 } else { 0 };
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        Some(Self {
            mic_gain: u16::from_be_bytes([payload[0], payload[1]]),
            dac_volume: payload[2],
            enable: payload[3] != 0,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Wm8940StatusEvent {
    pub ready: bool,
}

impl PacketSerializable for Wm8940StatusEvent {
    const PACKET_TYPE: PacketType = PacketType::Wm8940Status;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = if self.ready { 1 } else { 0 };
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        Some(Self {
            ready: payload[0] != 0,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MenuStateEvent {
    pub open: bool,
}

impl PacketSerializable for MenuStateEvent {
    const PACKET_TYPE: PacketType = PacketType::MenuStateEvent;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.open as u8;
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        Some(Self {
            open: payload[0] != 0,
        })
    }
}

/// Knob layers and the values their legends show (docs/controls/README.md 3.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KnobState {
    pub squelch_alt: bool,
    pub shift_alt: bool,
    pub vfo_lock: bool,
    pub vfo_coarse: bool,
    pub muted: bool,
    pub dsp_filter: bool,
    pub nr: bool,
    pub dsp_shift: i16,
    pub if_gain_raw: i16,
    pub nr_level_raw: i16,
    pub nb_level_raw: i16,
}

impl KnobState {
    const FLAGS: usize = 32;

    fn write(&self, p: &mut [u8]) {
        let flags = [
            self.squelch_alt,
            self.shift_alt,
            self.vfo_lock,
            self.vfo_coarse,
            self.muted,
            self.dsp_filter,
            self.nr,
        ];
        p[Self::FLAGS] = flags
            .iter()
            .enumerate()
            .fold(0u8, |acc, (i, on)| acc | ((*on as u8) << i));
        let values = [self.dsp_shift, self.if_gain_raw, self.nr_level_raw, self.nb_level_raw];
        for (i, v) in values.iter().enumerate() {
            let at = Self::FLAGS + 1 + i * 2;
            p[at..at + 2].copy_from_slice(&v.to_be_bytes());
        }
    }

    fn read(p: &[u8]) -> Self {
        let f = p[Self::FLAGS];
        let bit = |i: u8| f & (1 << i) != 0;
        let v = |i: usize| {
            let at = Self::FLAGS + 1 + i * 2;
            i16::from_be_bytes([p[at], p[at + 1]])
        };
        Self {
            squelch_alt: bit(0),
            shift_alt: bit(1),
            vfo_lock: bit(2),
            vfo_coarse: bit(3),
            muted: bit(4),
            dsp_filter: bit(5),
            nr: bit(6),
            dsp_shift: v(0),
            if_gain_raw: v(1),
            nr_level_raw: v(2),
            nb_level_raw: v(3),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RadioStateCommand {
    pub rssi_dbm: i8,
    pub forward_power_mw: u16,
    pub vswr_x100: u16,
    pub mode: Mode,
    pub transmit_mode: TransmitMode,
    pub agc_mode: IfGainMode,
    pub rf_gain_mode: RfGainMode,
    pub preselector: PreselectorMode,
    pub filter_bw_hz: u16,
    pub frequency: u32,
    pub band: u8,
    pub nb_active: bool,
    pub clarifier_mode: u8,
    pub clarifier_raw: i16,
    pub rf_power_centipercent: u16,
    pub volume_raw: i16,
    pub squelch_raw: i16,
    pub microphone_raw: i16,
    pub power_enc_mic: bool,
    pub cursor_index: u8,
    pub cursor_editing: bool,
    pub knobs: KnobState,
}

impl PacketSerializable for RadioStateCommand {
    const PACKET_TYPE: PacketType = PacketType::RadioStateCommand;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.rssi_dbm as u8;
        let f = self.forward_power_mw.to_be_bytes();
        payload[1] = f[0];
        payload[2] = f[1];
        let v = self.vswr_x100.to_be_bytes();
        payload[3] = v[0];
        payload[4] = v[1];
        payload[5] = match self.mode {
            Mode::Booting => 0,
            Mode::StandBy => 1,
            Mode::WarmUp(_) => 2,
            Mode::Rx => 3,
            Mode::Tx => 4,
            Mode::CoolDown => 5,
            Mode::Degraded => 6,
        };
        payload[6] = match self.transmit_mode {
            TransmitMode::Usb => 0,
            TransmitMode::Lsb => 1,
            TransmitMode::Cw => 2,
            TransmitMode::Am => 3,
        };
        payload[7] = match self.agc_mode {
            IfGainMode::Manual => 0,
            IfGainMode::AgcFast => 1,
            IfGainMode::AgcSlow => 2,
        };
        payload[8] = match self.rf_gain_mode {
            RfGainMode::Attenuator => 0,
            RfGainMode::Normal => 1,
            RfGainMode::Preamp => 2,
        };
        let bw = self.filter_bw_hz.to_be_bytes();
        payload[9] = bw[0];
        payload[10] = bw[1];
        let freq = self.frequency.to_be_bytes();
        payload[11] = freq[0];
        payload[12] = freq[1];
        payload[13] = freq[2];
        payload[14] = freq[3];
        payload[15] = self.band;
        payload[16] = if self.nb_active { 1 } else { 0 };
        payload[17] = self.clarifier_mode;
        let cr = self.clarifier_raw.to_be_bytes();
        payload[18] = cr[0];
        payload[19] = cr[1];
        let rp = self.rf_power_centipercent.to_be_bytes();
        payload[20] = rp[0];
        payload[21] = rp[1];
        let vol = self.volume_raw.to_be_bytes();
        payload[22] = vol[0];
        payload[23] = vol[1];
        let sql = self.squelch_raw.to_be_bytes();
        payload[24] = sql[0];
        payload[25] = sql[1];
        let mic = self.microphone_raw.to_be_bytes();
        payload[26] = mic[0];
        payload[27] = mic[1];
        payload[28] = if self.power_enc_mic { 1 } else { 0 };
        payload[29] = self.cursor_index;
        payload[30] = if self.cursor_editing { 1 } else { 0 };
        payload[31] = self.preselector as u8;
        self.knobs.write(payload);
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        let mode = match payload[5] {
            0 => Mode::Booting,
            1 => Mode::StandBy,
            2 => Mode::WarmUp(WarmUpPhase::Init),
            3 => Mode::Rx,
            4 => Mode::Tx,
            5 => Mode::CoolDown,
            6 => Mode::Degraded,
            _ => return None,
        };
        let transmit_mode = match payload[6] {
            0 => TransmitMode::Usb,
            1 => TransmitMode::Lsb,
            2 => TransmitMode::Cw,
            3 => TransmitMode::Am,
            _ => return None,
        };
        let agc_mode = match payload[7] {
            0 => IfGainMode::Manual,
            1 => IfGainMode::AgcFast,
            2 => IfGainMode::AgcSlow,
            _ => return None,
        };
        let rf_gain_mode = match payload[8] {
            0 => RfGainMode::Attenuator,
            1 => RfGainMode::Normal,
            2 | 3 => RfGainMode::Preamp,
            _ => return None,
        };
        let preselector = PreselectorMode::from_u8(payload[31])?;
        Some(Self {
            rssi_dbm: payload[0] as i8,
            forward_power_mw: u16::from_be_bytes([payload[1], payload[2]]),
            vswr_x100: u16::from_be_bytes([payload[3], payload[4]]),
            mode,
            transmit_mode,
            agc_mode,
            rf_gain_mode,
            preselector,
            filter_bw_hz: u16::from_be_bytes([payload[9], payload[10]]),
            frequency: u32::from_be_bytes([payload[11], payload[12], payload[13], payload[14]]),
            band: payload[15],
            nb_active: payload[16] != 0,
            clarifier_mode: payload[17],
            clarifier_raw: i16::from_be_bytes([payload[18], payload[19]]),
            rf_power_centipercent: u16::from_be_bytes([payload[20], payload[21]]),
            volume_raw: i16::from_be_bytes([payload[22], payload[23]]),
            squelch_raw: i16::from_be_bytes([payload[24], payload[25]]),
            microphone_raw: i16::from_be_bytes([payload[26], payload[27]]),
            power_enc_mic: payload[28] != 0,
            cursor_index: payload[29],
            cursor_editing: payload[30] != 0,
            knobs: KnobState::read(payload),
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub enum MenuCommand {
    Ok,
    Cancel,
    Scroll(i8),
}

impl PacketSerializable for MenuCommand {
    const PACKET_TYPE: PacketType = PacketType::MenuCommand;

    fn write_payload(&self, payload: &mut [u8]) {
        match self {
            MenuCommand::Ok => {
                payload[0] = 0;
                payload[1] = 0;
            }
            MenuCommand::Cancel => {
                payload[0] = 1;
                payload[1] = 0;
            }
            MenuCommand::Scroll(delta) => {
                payload[0] = 2;
                payload[1] = *delta as u8;
            }
        }
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        match payload[0] {
            0 => Some(MenuCommand::Ok),
            1 => Some(MenuCommand::Cancel),
            2 => Some(MenuCommand::Scroll(payload[1] as i8)),
            _ => None,
        }
    }
}

pub const WATERFALL_BINS: usize = 240;
const WATERFALL_CMD_SIZE: usize = 4 + 4 + 1 + 1 + 1 + WATERFALL_BINS;
const _: () = assert!(WATERFALL_CMD_SIZE <= PACKET_SIZE - 3);

#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum SweepStatus {
    Idle = 0,
    Sweeping = 1,
    Listening = 2,
}

impl SweepStatus {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Sweeping,
            2 => Self::Listening,
            _ => Self::Idle,
        }
    }
}

#[derive(Clone, Copy)]
pub struct WaterfallLineCommand {
    pub center_freq: u32,
    pub span_hz: u32,
    pub sweep_status: SweepStatus,
    pub live_start: u8,
    pub live_end: u8,
    pub bins: [i8; WATERFALL_BINS],
}

impl PacketSerializable for WaterfallLineCommand {
    const PACKET_TYPE: PacketType = PacketType::WaterfallLineCommand;

    fn write_payload(&self, payload: &mut [u8]) {
        let cf = self.center_freq.to_be_bytes();
        payload[0] = cf[0];
        payload[1] = cf[1];
        payload[2] = cf[2];
        payload[3] = cf[3];
        let sp = self.span_hz.to_be_bytes();
        payload[4] = sp[0];
        payload[5] = sp[1];
        payload[6] = sp[2];
        payload[7] = sp[3];
        payload[8] = self.sweep_status as u8;
        payload[9] = self.live_start;
        payload[10] = self.live_end;
        let mut i = 0;
        while i < WATERFALL_BINS {
            payload[11 + i] = self.bins[i] as u8;
            i += 1;
        }
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < WATERFALL_CMD_SIZE {
            return None;
        }
        let center_freq = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
        let span_hz = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
        let sweep_status = SweepStatus::from_u8(payload[8]);
        let live_start = payload[9];
        let live_end = payload[10];
        let mut bins = [0i8; WATERFALL_BINS];
        let mut i = 0;
        while i < WATERFALL_BINS {
            bins[i] = payload[11 + i] as i8;
            i += 1;
        }
        Some(Self {
            center_freq,
            span_hz,
            sweep_status,
            live_start,
            live_end,
            bins,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HeartbeatEvent {
    pub sent: u32,
    pub dropped: u16,
    pub queue_high_water: u8,
}

impl PacketSerializable for HeartbeatEvent {
    const PACKET_TYPE: PacketType = PacketType::Heartbeat;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[..4].copy_from_slice(&self.sent.to_be_bytes());
        payload[4..6].copy_from_slice(&self.dropped.to_be_bytes());
        payload[6] = self.queue_high_water;
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        Some(Self {
            sent: u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]),
            dropped: u16::from_be_bytes([payload[4], payload[5]]),
            queue_high_water: payload[6],
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenTimingStats {
    pub render_avg_us: u16,
    pub render_max_us: u16,
    pub present_avg_us: u16,
    pub present_max_us: u16,
    pub spi_wait_avg_us: u16,
    pub spi_wait_max_us: u16,
}

impl ScreenTimingStats {
    pub const WIRE_LEN: usize = 12;

    fn write_at(&self, payload: &mut [u8], offset: usize) {
        let fields = [
            self.render_avg_us,
            self.render_max_us,
            self.present_avg_us,
            self.present_max_us,
            self.spi_wait_avg_us,
            self.spi_wait_max_us,
        ];
        for (i, value) in fields.iter().enumerate() {
            let bytes = value.to_be_bytes();
            let at = offset + i * 2;
            payload[at] = bytes[0];
            payload[at + 1] = bytes[1];
        }
    }

    fn read_at(payload: &[u8], offset: usize) -> Self {
        let mut values = [0u16; 6];
        for (i, slot) in values.iter_mut().enumerate() {
            let at = offset + i * 2;
            *slot = u16::from_be_bytes([payload[at], payload[at + 1]]);
        }
        Self {
            render_avg_us: values[0],
            render_max_us: values[1],
            present_avg_us: values[2],
            present_max_us: values[3],
            spi_wait_avg_us: values[4],
            spi_wait_max_us: values[5],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontStatsEvent {
    pub fps: [u16; 3],
    pub front_cpu_percent: u8,
    pub screens: [ScreenTimingStats; 3],
}

impl FrontStatsEvent {
    pub const HEADER_LEN: usize = 7;
    pub const WIRE_LEN: usize = Self::HEADER_LEN + ScreenTimingStats::WIRE_LEN * 3;
}

impl PacketSerializable for FrontStatsEvent {
    const PACKET_TYPE: PacketType = PacketType::FrontStatsEvent;

    fn write_payload(&self, payload: &mut [u8]) {
        let f0 = self.fps[0].to_be_bytes();
        payload[0] = f0[0];
        payload[1] = f0[1];
        let f1 = self.fps[1].to_be_bytes();
        payload[2] = f1[0];
        payload[3] = f1[1];
        let f2 = self.fps[2].to_be_bytes();
        payload[4] = f2[0];
        payload[5] = f2[1];
        payload[6] = self.front_cpu_percent;
        for (i, screen) in self.screens.iter().enumerate() {
            screen.write_at(payload, Self::HEADER_LEN + i * ScreenTimingStats::WIRE_LEN);
        }
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < Self::WIRE_LEN {
            return None;
        }
        Some(Self {
            fps: [
                u16::from_be_bytes([payload[0], payload[1]]),
                u16::from_be_bytes([payload[2], payload[3]]),
                u16::from_be_bytes([payload[4], payload[5]]),
            ],
            front_cpu_percent: payload[6],
            screens: [
                ScreenTimingStats::read_at(payload, Self::HEADER_LEN),
                ScreenTimingStats::read_at(payload, Self::HEADER_LEN + ScreenTimingStats::WIRE_LEN),
                ScreenTimingStats::read_at(
                    payload,
                    Self::HEADER_LEN + ScreenTimingStats::WIRE_LEN * 2,
                ),
            ],
        })
    }
}

#[derive(Clone, Copy)]
pub struct CrashInfoCommand {
    pub reset_reason: u8,
    pub pc: u32,
    pub lr: u32,
    pub panic_line: u32,
    pub panic_file: [u8; 64],
    pub uptime_secs: u32,
}

impl PacketSerializable for CrashInfoCommand {
    const PACKET_TYPE: PacketType = PacketType::CrashInfoCommand;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.reset_reason;
        let pc = self.pc.to_be_bytes();
        payload[1] = pc[0];
        payload[2] = pc[1];
        payload[3] = pc[2];
        payload[4] = pc[3];
        let lr = self.lr.to_be_bytes();
        payload[5] = lr[0];
        payload[6] = lr[1];
        payload[7] = lr[2];
        payload[8] = lr[3];
        let pl = self.panic_line.to_be_bytes();
        payload[9] = pl[0];
        payload[10] = pl[1];
        payload[11] = pl[2];
        payload[12] = pl[3];
        payload[13..77].copy_from_slice(&self.panic_file);
        let up = self.uptime_secs.to_be_bytes();
        payload[77] = up[0];
        payload[78] = up[1];
        payload[79] = up[2];
        payload[80] = up[3];
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 81 {
            return None;
        }
        let mut panic_file = [0u8; 64];
        panic_file.copy_from_slice(&payload[13..77]);
        Some(Self {
            reset_reason: payload[0],
            pc: u32::from_be_bytes([payload[1], payload[2], payload[3], payload[4]]),
            lr: u32::from_be_bytes([payload[5], payload[6], payload[7], payload[8]]),
            panic_line: u32::from_be_bytes([payload[9], payload[10], payload[11], payload[12]]),
            panic_file,
            uptime_secs: u32::from_be_bytes([payload[77], payload[78], payload[79], payload[80]]),
        })
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PowerMenuData {
    pub pd_voltage_mv: u32,
    pub pd_current_ma: u32,
    pub pd_power_mw: u32,
    pub vbus_voltage_mv: u32,
    pub vbus_current_ma: i32,
    pub vbus_power_mw: u32,
    pub pa_voltage_mv: u32,
    pub pa_current_ma: i32,
    pub pa_power_mw: u32,
    pub rail_3v3_voltage_mv: u32,
    pub rail_3v3_current_ma: i32,
    pub rail_3v3_power_mw: u32,
}

impl PacketSerializable for PowerMenuData {
    const PACKET_TYPE: PacketType = PacketType::PowerMenuData;

    fn write_payload(&self, payload: &mut [u8]) {
        let mut off = 0;
        let pd_v = self.pd_voltage_mv.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&pd_v);
        off += 4;
        let pd_i = self.pd_current_ma.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&pd_i);
        off += 4;
        let pd_p = self.pd_power_mw.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&pd_p);
        off += 4;
        let vb_v = self.vbus_voltage_mv.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&vb_v);
        off += 4;
        let vb_i = self.vbus_current_ma.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&vb_i);
        off += 4;
        let vb_p = self.vbus_power_mw.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&vb_p);
        off += 4;
        let pa_v = self.pa_voltage_mv.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&pa_v);
        off += 4;
        let pa_i = self.pa_current_ma.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&pa_i);
        off += 4;
        let pa_p = self.pa_power_mw.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&pa_p);
        off += 4;
        let r3_v = self.rail_3v3_voltage_mv.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&r3_v);
        off += 4;
        let r3_i = self.rail_3v3_current_ma.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&r3_i);
        off += 4;
        let r3_p = self.rail_3v3_power_mw.to_be_bytes();
        payload[off..off + 4].copy_from_slice(&r3_p);
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 48 {
            return None;
        }
        let mut off = 0;
        let pd_voltage_mv = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let pd_current_ma = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let pd_power_mw = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let vbus_voltage_mv = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let vbus_current_ma = i32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let vbus_power_mw = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let pa_voltage_mv = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let pa_current_ma = i32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let pa_power_mw = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let rail_3v3_voltage_mv = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let rail_3v3_current_ma = i32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        off += 4;
        let rail_3v3_power_mw = u32::from_be_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ]);
        Some(Self {
            pd_voltage_mv,
            pd_current_ma,
            pd_power_mw,
            vbus_voltage_mv,
            vbus_current_ma,
            vbus_power_mw,
            pa_voltage_mv,
            pa_current_ma,
            pa_power_mw,
            rail_3v3_voltage_mv,
            rail_3v3_current_ma,
            rail_3v3_power_mw,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogEvent {
    pub record: LogRecord,
}

impl From<LogRecord> for LogEvent {
    fn from(record: LogRecord) -> Self {
        Self { record }
    }
}

impl PacketSerializable for LogEvent {
    const PACKET_TYPE: PacketType = PacketType::LogEvent;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.record.severity as u8;
        payload[1] = self.record.source as u8;
        payload[2..2 + MODULE_LEN].copy_from_slice(&self.record.module);
        let up = self.record.uptime_secs.to_be_bytes();
        payload[10] = up[0];
        payload[11] = up[1];
        payload[12] = up[2];
        payload[13] = up[3];
        payload[14..14 + TEXT_LEN].copy_from_slice(&self.record.text);
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 14 + TEXT_LEN {
            return None;
        }
        let severity = Severity::from_u8(payload[0])?;
        let source = Source::from_u8(payload[1])?;
        let mut module = [0u8; MODULE_LEN];
        module.copy_from_slice(&payload[2..2 + MODULE_LEN]);
        let uptime_secs =
            u32::from_be_bytes([payload[10], payload[11], payload[12], payload[13]]);
        let mut text = [0u8; TEXT_LEN];
        text.copy_from_slice(&payload[14..14 + TEXT_LEN]);
        Some(Self {
            record: LogRecord {
                severity,
                source,
                module,
                uptime_secs,
                text,
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BsodEvent {
    pub error: BsodError,
    pub module: [u8; MODULE_LEN],
}

impl PacketSerializable for BsodEvent {
    const PACKET_TYPE: PacketType = PacketType::BsodEvent;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = match self.error {
            BsodError::FrontPanelInitFailed => 0,
            BsodError::DisplayInitFailed => 1,
            BsodError::MainBoardInitFailed => 2,
            BsodError::PowerInitFailed => 3,
            BsodError::Crash => 4,
        };
        payload[1..1 + MODULE_LEN].copy_from_slice(&self.module);
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 1 + MODULE_LEN {
            return None;
        }
        let error = match payload[0] {
            0 => BsodError::FrontPanelInitFailed,
            1 => BsodError::DisplayInitFailed,
            2 => BsodError::MainBoardInitFailed,
            3 => BsodError::PowerInitFailed,
            4 => BsodError::Crash,
            _ => return None,
        };
        let mut module = [0u8; MODULE_LEN];
        module.copy_from_slice(&payload[1..1 + MODULE_LEN]);
        Some(Self { error, module })
    }
}

pub const FW_SPI_CHUNK_MAX: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwBeginCommand {
    pub size: u32,
    pub crc32: u32,
}

impl PacketSerializable for FwBeginCommand {
    const PACKET_TYPE: PacketType = PacketType::FwBegin;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0..4].copy_from_slice(&self.size.to_le_bytes());
        payload[4..8].copy_from_slice(&self.crc32.to_le_bytes());
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 8 {
            return None;
        }
        Some(Self {
            size: u32::from_le_bytes(payload[0..4].try_into().ok()?),
            crc32: u32::from_le_bytes(payload[4..8].try_into().ok()?),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwDataCommand {
    pub offset: u32,
    pub len: u8,
    pub data: [u8; FW_SPI_CHUNK_MAX],
}

impl PacketSerializable for FwDataCommand {
    const PACKET_TYPE: PacketType = PacketType::FwData;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0..4].copy_from_slice(&self.offset.to_le_bytes());
        payload[4] = self.len;
        let n = self.len as usize;
        payload[5..5 + n].copy_from_slice(&self.data[..n]);
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 5 {
            return None;
        }
        let len = payload[4];
        if len as usize > FW_SPI_CHUNK_MAX || payload.len() < 5 + len as usize {
            return None;
        }
        let mut data = [0u8; FW_SPI_CHUNK_MAX];
        data[..len as usize].copy_from_slice(&payload[5..5 + len as usize]);
        Some(Self {
            offset: u32::from_le_bytes(payload[0..4].try_into().ok()?),
            len,
            data,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwCommitCommand;

impl PacketSerializable for FwCommitCommand {
    const PACKET_TYPE: PacketType = PacketType::FwCommit;

    fn write_payload(&self, _payload: &mut [u8]) {}

    fn read_payload(_payload: &[u8]) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwAbortCommand;

impl PacketSerializable for FwAbortCommand {
    const PACKET_TYPE: PacketType = PacketType::FwAbort;

    fn write_payload(&self, _payload: &mut [u8]) {}

    fn read_payload(_payload: &[u8]) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwStatusQuery;

impl PacketSerializable for FwStatusQuery {
    const PACKET_TYPE: PacketType = PacketType::FwStatus;

    fn write_payload(&self, _payload: &mut [u8]) {}

    fn read_payload(_payload: &[u8]) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwStatusResponse {
    pub state: u8,
    pub error: u8,
    pub offset: u32,
    pub size: u32,
}

impl PacketSerializable for FwStatusResponse {
    const PACKET_TYPE: PacketType = PacketType::FwStatus;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.state;
        payload[1] = self.error;
        payload[2..6].copy_from_slice(&self.offset.to_le_bytes());
        payload[6..10].copy_from_slice(&self.size.to_le_bytes());
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 10 {
            return None;
        }
        Some(Self {
            state: payload[0],
            error: payload[1],
            offset: u32::from_le_bytes(payload[2..6].try_into().ok()?),
            size: u32::from_le_bytes(payload[6..10].try_into().ok()?),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwUiCommand {
    pub target: u8,
    pub phase: u8,
    pub offset: u32,
    pub size: u32,
    pub error: u8,
}

impl FwUiCommand {
    pub const TARGET_MAIN: u8 = 1;
    pub const PHASE_CLEAR: u8 = 0;
    pub const PHASE_ERASE: u8 = 1;
    pub const PHASE_WRITE: u8 = 2;
    pub const PHASE_VERIFY: u8 = 3;
    pub const PHASE_STAGED_OK: u8 = 4;
    pub const PHASE_FAIL: u8 = 5;
    pub const PHASE_REBOOTING: u8 = 6;
}

impl PacketSerializable for FwUiCommand {
    const PACKET_TYPE: PacketType = PacketType::FwUiCommand;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.target;
        payload[1] = self.phase;
        payload[2..6].copy_from_slice(&self.offset.to_le_bytes());
        payload[6..10].copy_from_slice(&self.size.to_le_bytes());
        payload[10] = self.error;
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 11 {
            return None;
        }
        Some(Self {
            target: payload[0],
            phase: payload[1],
            offset: u32::from_le_bytes(payload[2..6].try_into().ok()?),
            size: u32::from_le_bytes(payload[6..10].try_into().ok()?),
            error: payload[10],
        })
    }
}

pub const FW_INFO_VERSION_MAX: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwInfoQuery;

impl PacketSerializable for FwInfoQuery {
    const PACKET_TYPE: PacketType = PacketType::FwInfo;

    fn write_payload(&self, _payload: &mut [u8]) {}

    fn read_payload(_payload: &[u8]) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwInfoResponse {
    pub swap: u8,
    pub state: u8,
    pub version_len: u8,
    pub version: [u8; FW_INFO_VERSION_MAX],
}

impl FwInfoResponse {
    pub fn new(swap: u8, state: u8, version: &[u8]) -> Self {
        let len = version.len().min(FW_INFO_VERSION_MAX);
        let mut buf = [0u8; FW_INFO_VERSION_MAX];
        buf[..len].copy_from_slice(&version[..len]);
        Self {
            swap,
            state,
            version_len: len as u8,
            version: buf,
        }
    }

    pub fn version_bytes(&self) -> &[u8] {
        &self.version[..self.version_len as usize]
    }
}

impl PacketSerializable for FwInfoResponse {
    const PACKET_TYPE: PacketType = PacketType::FwInfo;

    fn write_payload(&self, payload: &mut [u8]) {
        payload[0] = self.swap;
        payload[1] = self.state;
        payload[2] = self.version_len;
        payload[3..3 + FW_INFO_VERSION_MAX].copy_from_slice(&self.version);
    }

    fn read_payload(payload: &[u8]) -> Option<Self> {
        if payload.len() < 3 + FW_INFO_VERSION_MAX {
            return None;
        }
        let version_len = payload[2];
        if version_len as usize > FW_INFO_VERSION_MAX {
            return None;
        }
        let mut version = [0u8; FW_INFO_VERSION_MAX];
        version.copy_from_slice(&payload[3..3 + FW_INFO_VERSION_MAX]);
        Some(Self {
            swap: payload[0],
            state: payload[1],
            version_len,
            version,
        })
    }
}

#[cfg(test)]
mod fw_info_tests {
    use super::*;
    use crate::spi_protocol::Packet;

    #[test]
    fn fw_info_response_round_trip() {
        let msg = FwInfoResponse::new(1, 2, b"0.1.0+abc1234");
        let mut pkt = Packet::new();
        msg.serialize(&mut pkt);
        assert_eq!(pkt.data[0], 0x25);
        let got = FwInfoResponse::deserialize(&pkt).unwrap();
        assert_eq!(got, msg);
        assert_eq!(got.version_bytes(), b"0.1.0+abc1234");
    }

    #[test]
    fn fw_info_query_round_trip_and_type_isolation() {
        let mut pkt = Packet::new();
        FwInfoQuery.serialize(&mut pkt);
        assert!(FwInfoQuery::deserialize(&pkt).is_some());
        assert!(FwStatusResponse::deserialize(&pkt).is_none());
    }

    #[test]
    fn fw_info_version_truncates_and_rejects_bad_len() {
        let long = [b'x'; 40];
        assert_eq!(FwInfoResponse::new(0, 0, &long).version_bytes().len(), FW_INFO_VERSION_MAX);
        let mut pkt = Packet::new();
        FwInfoResponse::new(0, 0, b"a").serialize(&mut pkt);
        pkt.data[3] = 200;
        assert!(FwInfoResponse::deserialize(&pkt).is_none());
    }
}

#[cfg(test)]
mod front_stats_tests {
    use super::*;
    use crate::spi_protocol::Packet;

    #[test]
    fn front_stats_round_trip_keeps_header_and_appends_screen_timing() {
        let msg = FrontStatsEvent {
            fps: [10, 20, 30],
            front_cpu_percent: 42,
            screens: [
                ScreenTimingStats {
                    render_avg_us: 1,
                    render_max_us: 2,
                    present_avg_us: 3,
                    present_max_us: 4,
                    spi_wait_avg_us: 5,
                    spi_wait_max_us: 6,
                },
                ScreenTimingStats {
                    render_avg_us: 11,
                    render_max_us: 12,
                    present_avg_us: 13,
                    present_max_us: 14,
                    spi_wait_avg_us: 15,
                    spi_wait_max_us: 16,
                },
                ScreenTimingStats {
                    render_avg_us: 21,
                    render_max_us: 22,
                    present_avg_us: 23,
                    present_max_us: 24,
                    spi_wait_avg_us: 25,
                    spi_wait_max_us: 26,
                },
            ],
        };
        let mut pkt = Packet::new();
        msg.serialize(&mut pkt);
        assert_eq!(pkt.data[0], PacketType::FrontStatsEvent as u8);
        assert_eq!(pkt.data[1], 0);
        assert_eq!(pkt.data[2], 10);
        assert_eq!(pkt.data[7], 42);
        assert_eq!(FrontStatsEvent::WIRE_LEN, 43);
        assert_eq!(FrontStatsEvent::deserialize(&pkt), Some(msg));
        assert!(FrontStatsEvent::read_payload(&[0; 7]).is_none());
    }
}

#[cfg(test)]
mod fw_ui_tests {
    use super::*;
    use crate::spi_protocol::Packet;

    #[test]
    fn fw_ui_command_round_trip_and_type_isolation() {
        let msg = FwUiCommand {
            target: FwUiCommand::TARGET_MAIN,
            phase: FwUiCommand::PHASE_WRITE,
            offset: 0x0001_2345,
            size: 0x000A_BCDE,
            error: 7,
        };
        let mut pkt = Packet::new();
        msg.serialize(&mut pkt);
        assert_eq!(pkt.data[0], 0x1C);
        assert_eq!(FwUiCommand::deserialize(&pkt), Some(msg));
        assert!(FwStatusResponse::deserialize(&pkt).is_none());
        assert!(FwUiCommand::read_payload(&[0; 10]).is_none());
    }
}

#[cfg(test)]
mod preselector_tests {
    use super::*;
    use crate::spi_protocol::Packet;

    #[test]
    fn default_is_pre2_and_wire_bytes_are_fixed() {
        assert_eq!(PreselectorMode::default(), PreselectorMode::Pre2);
        assert_eq!(PreselectorMode::Off as u8, 0);
        assert_eq!(PreselectorMode::Pre1 as u8, 1);
        assert_eq!(PreselectorMode::Pre2 as u8, 2);
        assert_eq!(PreselectorMode::from_u8(3), None);
    }

    #[test]
    fn radio_state_carries_preselector_and_rejects_unknown() {
        for mode in [PreselectorMode::Off, PreselectorMode::Pre1, PreselectorMode::Pre2] {
            let cmd = RadioStateCommand {
                rssi_dbm: -73,
                forward_power_mw: 5000,
                vswr_x100: 150,
                mode: Mode::Rx,
                transmit_mode: TransmitMode::Cw,
                agc_mode: IfGainMode::AgcSlow,
                rf_gain_mode: RfGainMode::Preamp,
                preselector: mode,
                filter_bw_hz: 2700,
                frequency: 7_100_000,
                band: 3,
                nb_active: true,
                clarifier_mode: 1,
                clarifier_raw: -120,
                rf_power_centipercent: 10000,
                volume_raw: 60,
                squelch_raw: 20,
                microphone_raw: 300,
                power_enc_mic: true,
                cursor_index: 2,
                cursor_editing: true,
                knobs: KnobState {
                    shift_alt: true,
                    vfo_lock: true,
                    nr: true,
                    dsp_shift: -250,
                    nb_level_raw: 700,
                    ..KnobState::default()
                },
            };
            let mut pkt = Packet::new();
            cmd.serialize(&mut pkt);
            let got = RadioStateCommand::deserialize(&pkt).unwrap();
            assert_eq!(got.preselector, mode);
            assert_eq!(got.frequency, 7_100_000);
            assert_eq!(got.rf_gain_mode, RfGainMode::Preamp);
            assert!(got.cursor_editing);
            assert_eq!(got.knobs, cmd.knobs);
            pkt.data[1 + 31] = 9;
            assert!(RadioStateCommand::deserialize(&pkt).is_none());
        }
    }
}
