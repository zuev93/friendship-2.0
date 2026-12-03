# Agent notes — live debug access

## USB composite (main controller) — VERIFIED LIVE

When transceiver USB-C data connected to host PC (`VID_1209&PID_0001`, serial `00000001`):

| Role | Windows | How to talk | Protocol |
|------|---------|-------------|----------|
| CAT | `MI_00` (was COM7, **2026-09-26 = COM5**) | serial 8N1, any baud | Kenwood-like: `ID;`, `IF;`, `FA;`, `MD;`, `TX;`, `RX;` |
| CLI | `MI_02` (**2026-09-26 = COM6**) | serial 8N1, line = `\r\n` | `help`, `version`, `status`, `stats`, `mode`, `power`, `vol [0-1000]`, `fwinfo` |
| UAC TX audio | Speakers: **Druzhba-M Transceiver** | Windows sound output | UAC1 Speaker → `speaker_task` → `USB_AUDIO_TX` |
| UAC RX audio | Microphone: **Druzhba-M Transceiver** | Windows sound input | RX mix → `USB_AUDIO_RX` → `mic_task` → UAC1 Mic |

ST-Link VCP is **COM3** — not radio USB.

### CLI smoke (PowerShell) — works

```powershell
$port = New-Object System.IO.Ports.SerialPort 'COM6', 115200, None, 8, One
$port.DtrEnable = $true; $port.RtsEnable = $true; $port.NewLine = "`r`n"
$port.Open()
$port.WriteLine('help')
Start-Sleep -Milliseconds 300
$port.ReadExisting()
$port.Close()
```

Verified responses (2026-07-16, help line updated 2026-09-26 from firmware):
- `help` → `Commands: version, status, stats, mode, power, vol [0-1000], fwinfo, fwtest, fwbanks, fwactivate, echo <text>, help`
- `version` → `Druzhba-M v0.1.0`
- `status` → `status: ok`
- `stats` → `cpu%`, `ram_static`, `ram_total`, `fps_*`
- `echo hello` → `hello`

### CAT smoke (COM7) — works

```powershell
$port = New-Object System.IO.Ports.SerialPort 'COM7', 115200, None, 8, One
$port.DtrEnable = $true; $port.Open()
$port.Write('ID;')
# → ID023;
$port.Write('IF;')
# → IF00005700000...
$port.Write('FA;')
# → FA00005700000;
$port.Close()
```

### Agent usage

USB is the path. Status, mode, power, frequency, errors, and firmware update go through CLI/CAT. Do not reach for ST-Link because `probe-rs list` is empty.

- **CLI `MI_02`**: `version` / `status` / `mode` / `power` / `errors` / `fwinfo` / flash.
- **CAT `MI_00`**: freq/mode/PTT. Do not hardcode COM7.
- **UAC**: PC audio. No custom Windows driver: stock `usbser` + UAC.
- COM numbers may change if re-plug; re-resolve via `VID_1209&PID_0001` (`MI_00`=CAT, `MI_02`=CLI).
- ST-Link / probe-rs is the exception: USB does not enumerate, or the user asked. Recovery only.

### Firmware update over USB CLI (main dual-bank)

**Status:** main target implemented; front-panel not yet.

Layout:
- App linked to **1 MB** (`main-controller/memory.x`) = active bank at `0x0800_0000`
- Inactive bank = second 1 MB at `0x0810_0000` (always; SWAP_BANK remaps which physical bank is active)
- Log flash store: `0x080F_E000` (top of active 1 MB bank)
- Factory/recovery only: ST-Link / `cargo run -p …`. Normal flash is CLI.
- **Front**: same dual-bank + SPI `Fw*` packets; main proxies host→SPI

CLI text:
- `fwinfo` → `fw_proto`, `bank_size`, `swap`, `targets: main,front`

Binary frames on same COM (SOF `0x7E`, CRC32 IEEE over cmd+len+payload):

| CMD | ID | Payload |
|-----|-----|---------|
| INFO | 0x01 | — |
| BEGIN | 0x02 | target(u8: 1=main, 2=front), size(u32 LE), crc32(u32 LE) |
| DATA | 0x03 | offset(u32 LE) + bytes (≤256) |
| COMMIT | 0x04 | main: verify+SWAP+reset; front: SPI commit+front reset |
| ABORT | 0x05 | — |
| STATUS | 0x06 | — |

Host flash:

```powershell
cargo build -p druzhba-main-controller
rust-objcopy -O binary target/thumbv8m.main-none-eabihf/debug/druzhba-main-controller main.bin
powershell -File tools/fw_flash.ps1 -BinPath main.bin -Target main
```

Front (separate command, never combined with main):

```powershell
powershell -File tools/fw_flash_front.ps1            # build + objcopy + flash + wait reset + frontinfo check
powershell -File tools/fw_flash_front.ps1 -BinPath front.bin
```

Exit 0 only if `frontinfo` `front_version` equals `<pkg>+<FRONT_BUILD_ID>` of the sent image. Reflashing the identical build (same version and bank) fails with code 3, because main cannot prove a swap: commit or rebuild first. A hand-made front .bin must use `rust-objcopy -O binary --only-section=.vector_table --only-section=.text --only-section=.rodata --only-section=.data` (plain objcopy emits the RAM display buffers, 403 MB). Errors: front codes 2-9 pass through (8 = FlashEcc); 10 = timeout, 11 = SPI link. Interrupted transfer: rerun. Bad image: front rolls back automatically within 3 resets (script exits non-zero, version mismatch); trial counter is in TAMP without VBAT, so power loss mid-trial is not covered. SWD recovery on front: probe-rs / `cargo run -p druzhba-front-panel-controller`. Do not touch `tools/fw_flash.ps1 -Target front` (legacy).

Agent: `tools/fw_flash.ps1` on CLI (VID_1209 MI_02), then `-Activate`. That is the flash. Do not substitute ST-Link.

**Main dual-bank status (debug findings, 2026-07):**

Proven:
- USB **stage** works: inactive bank dump == `.bin` (byte-identical, CRC OK).
- Dual-bank swap is a **common** OTA method (embassy `h50::perform_bank_swap`, ST SBSFU/AN5347).
- **Not empty-bank:** bank1==bank2 identical still fails full bring-up under `SWAP_BANK=1`.
- Sticky `STICKY` symbol (`rust-nm …flash_ops6STICKY`, often `0x20008C6C`):
  - magic `FWBK`, swap, OPTCR/OPTSR, VT words, step counter
  - **SWAP=1 + minimal loop in `main` after log_boot:** step **advances** (e.g. 0x67→0x6A) → **CPU runs**, app entered.
  - **SWAP=1 + full `Hardware::new`:** sticky stuck at **step 10** (`before embassy_stm32::init`) or later mid-path; USB CNTR often 0; no enum.
  - **SWAP=0 full path:** sticky reaches high steps (e.g. 0xCB), USB OK.
- Option bytes:
  - Was `BOOT_UBE=0xB4` **OEM-iRoT** — PAC: *In Open PRODUCT_STATE this selects bootloader* (default).
  - Set **`BOOT_UBE=0xC3` ST-iRoT (system flash)** — still boots app at `NSBOOTADD=0x08000000` with SWAP=0; SWAP=1 still no USB.
  - `PRODUCT_STATE=Open`, `TZEN=off`.
- ICACHE disable/invalidate on boot: helps entry/stability, **not enough** for full USB under SWAP=1.
- Temporary guard in `main.rs`: if `banks_swapped()` → sticky-mark busy loop (no full init) so accidental SWAP=1 doesn’t hard-brick without evidence; remove when fixed.

Current flash path: stage on CLI, then `-Activate`. `fwactivate` sets `SWAP_BANK` and resets. Do not erase or copy over the running bank. The July notes below are why SWAP=1 boot was blocked; that guard is removed. ST-Link only if USB is already gone.

Next debug (OEM-iRoT path):
1. Isolate **why `embassy_stm32::init` dies/stalls under SWAP=1** (step 10→11 never sticky).
2. Compare RCC/USB regs: SWAP=0 has `APB2ENR.usben`, USB CNTR live; SWAP=1 often APB2ENR ok only if past init, CNTR still 0.
3. Read ST OEMiRoT dual-bank image layout if product stays on OEM-iRoT (may need RoT header — not just bare app).
4. Prefer **ST-iRoT (0xC3)** for Open + bare embassy app until OEMiRoT image format is intentional.

Front SPI path still staged; needs working main field activate or BL first.

### Firmware map

- USB build: `main-controller/src/control_board/modules/usb.rs`
- CLI: `main-controller/src/control_board/usb/tasks/cli_task.rs`
- FW update: `main-controller/src/fw_update/`
- CAT: `main-controller/src/control_board/usb/cat/` + `tasks/cat_task.rs`
- UAC speaker: `.../usb/tasks/speaker_task.rs`
- UAC mic: `.../usb/uac_mic.rs` + `.../usb/tasks/mic_task.rs` (mono 48 kHz, Synchronous, no feedback — EP budget)

## NanoVNA — VERIFIED 2026-09-26

User expects the agent to ask them to clip the NanoVNA, then run the sweep from the host. Do not ask the user to read the screen or paste a plot.

- Device: **NanoVNA-H**, firmware 1.2.44
- Windows: STM32 USB CDC `VID_0483&PID_5740` (seen as **COM4**). Not ST-Link (`VID_0483&PID_374F`, COM3). Re-resolve COM if it moves.
- Shell: 115200 8N1, line = `\r`, prompt `ch>`
- Useful: `info`, `help`, `sweep <startHz> <stopHz> <points>`, `frequencies`, `data 0` (S11 real/imag), `data 1` (S21 real/imag)
- `sweep … 11` may still return more points than asked. Read `frequencies` and pair with `data`.
- Values are linear complex, not dB. Empty ports: S21 ~ 0, S11 magnitude large.
- Close the port when done. NanoVNA-Saver holding the COM will block the open.

## Filter sweep drill — do this, do not rediscover

Verified 2026-09-26. Radio USB up, mode `StandBy`, `FA` read `14200000`. NanoVNA was **not** clipped to the BPF board. Open-port curves are not filter data. Do not report them as АЧХ.

Order:

1. Resolve COMs. Do not trust old numbers.
   - Radio CAT: `VID_1209&PID_0001&MI_00`
   - Radio CLI: `VID_1209&PID_0001&MI_02`
   - NanoVNA: `VID_0483&PID_5740`
   - ST-Link VCP: `VID_0483&PID_374F` — ignore
2. CLI `version` / `status` / `mode`. Line ending `\r\n`.
3. Power. `power` is a **toggle**. If `mode` is already `Rx` or `WarmUp`, do not send it. If `StandBy`, send `power`, then poll `mode` until `Rx`. On 2026-09-26 `StandBy` → `Rx` in one 500 ms poll. If stuck `Booting`, front-panel link or `POWER_READY` never arrived — BPF will not switch.
   PowerShell: do **not** name helpers `Cli` or `Cat`. Those are `Clear-Item` and `Get-Content`. Use `Send-RadioCli` / `Send-RadioCat`.
4. BPF writes GPIO only when mode is not `Booting` / `StandBy` / `CoolDown` and frequency ≠ 0. Set frequency **after** `Rx`.
5. CAT frequency write is 11 decimal digits, no newline required: `FA00003500000;` then read `FA;`. `ID;` → `ID023;`.
6. One frequency per firmware band row in `main-controller/src/peripherals/modules/bpf.rs`. HPF and BPF both follow that frequency. Not a cartesian product. Last row `min: 0, max: Frequency::MAX` is bypass. Commented rows are not selected.
7. Ask the user to clip NanoVNA before treating S21 as the board. CH0/CH1 through the filter board alone, not through the mixer.
8. Leave the VNA grid alone unless the user asked for a zoomed frame. Skills: `.opencode/skills/nanovna`, `.opencode/skills/radio-usb`. Do not invent a new Python or PowerShell file. `sweep` resets vertical scale; set `trace 1 scale 5` and `refpos 4` after it for +20…−20 dB. Marker is `marker 1 <index>`, not Hz.
9. Test points are intersections of HPF and BPF edges in `bpf.rs`, not one ham frequency per band. Edges do not line up. With the three upper BPF rows commented, that is 18 spans (including BPF-bypass beside each real BPF, and each HPF that has no BPF). Restoring those three rows splits three bypass spans and makes 24. Also repeat each span for front-end through (U7 pin 1) and ERA-3 (U7 pin 3). No CLI/CAT command sets `RfGainMode` yet — cannot switch amp from the host.
10. 101 points over 50 MHz is ~500 kHz/step. Enough for a go/no-go at a span center if a bin lands inside. Not enough for −3 dB edges, and the 2.475–2.500 MHz overlap can contain zero bins. Do not narrow the VNA to fix that. Ask the user to recalibrate if a tighter grid is required.
11. Close every port. One COM at a time is enough.
