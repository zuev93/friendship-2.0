# Friendship 2.0 - Druzhba-M Modern Transceiver

## Project Context
Modern digital redesign of the classic Soviet "Druzhba-M" HF transceiver. Superheterodyne architecture preserved, analog components replaced with digital equivalents. Firmware written in Rust (embedded, no_std, async) using the Embassy framework.

## Architecture
Distributed system with two STM32 microcontrollers communicating via SPI:
- **Main Controller**: STM32H563VI - core transceiver logic, signal processing, peripheral control
- **Front Panel Controller**: STM32H563VI - user interface, displays, encoders, buttons, audio output

## Code Structure
- `common/src/drivers/`: Hardware abstraction drivers (shared between controllers)
- `main-controller/src/`:
  - `main_board/modules/`: Mixer, Detector, IF Amp, Crystal Filter, Audio Panel
  - `peripherals/modules/`: BPF, LPF, HF Amp (external boards on I2C4)
  - `control_board/modules/`: Power control, Audio (I2S on SPI6)
  - `front_panel/`: SPI link to front panel controller
  - `i2c_map.rs`: All I2C address definitions
  - `hardware.rs`: Hardware initialization and pin assignments
- `front-panel-controller/src/`:
  - `hardware/`: Button, encoder, display, WM8940, LED, SPI slave link drivers
  - `state/`: Input/output state management
  - `tasks/`: Async task handlers

## I2C Bus Layout
- **I2C1 (Main Board)**: 400kHz async. Mixer, Crystal Filter, IF Amp, Detector, Audio Panel
- **I2C3 (Control Board)**: blocking. Power monitoring (INA3221)
- **I2C4 (Peripherals)**: 400kHz async+DMA. BPF, LPF, HF Amp
- **I2C1 (Front Panel)**: 100kHz. WM8940 audio codec

## Rules
1. User is the ONLY architect. Never make architectural decisions independently.
2. Never add comments to code unless explicitly requested.
3. Never use unsafe code unless explicitly approved.
4. Never use #[allow(dead_code)] or any other allow attributes - fix the code instead.
5. Always check existing codebase, Cargo.toml, hardware.rs, datasheets BEFORE asking.
6. Read documentation and search web for technical questions about chips/peripherals.
7. When stuck - STOP and ASK, never assume.
8. Report problems immediately, don't work around them.
9. Write clean, working code following instructions exactly.
10. **NEVER modify pin assignments without asking the user first**.
11. Never use `let _` on `Result` - this silently ignores errors. Always handle `Result` explicitly via `match`, `if let Err(...)`, or `unwrap` with meaningful context.
12. Never define free functions outside `impl` blocks. All functions must belong to a type (struct/enum). Use `fn name()` or `fn name(&self)` inside `impl`.
13. **No ad-hoc `Watch::receiver()` / `try_get()` for module inputs.** If a `#[druzhba_macros::module]` needs a Watch value (MODE, VOLUME, FREQUENCY, …), declare `#[dep(WATCH)]` field and handle changes in `update()`. Do not open extra receivers inside workers/tasks to poll the same state. Worker tasks read mode/config from the module (mutex field updated by dep task) or a flag/`Signal` set only from that module’s `update()`. Free-standing tasks that are not modules still must not proliferate receivers for values that already belong to a module graph — extend the owning module instead.

## Build Commands (CRITICAL)
**User uses `cargo run -p druzhba-front-panel-controller` from workspace root for flashing and debugging.**

- From workspace root: `cargo run -p druzhba-front-panel-controller`
- NOT `cd front-panel-controller && cargo run` (produces different binary)

**Reason:** Using `-p` flag from workspace root produces the correct binary for flashing/debugging. Running from package subdirectory may produce different compilation results.

## Live USB Debug Access (VERIFIED)
When main-controller USB composite is plugged in, agent can talk without reflash. Details: `.opencode/notes.md`.

**`tools/radio.ps1` is THE way to talk to the radio CLI. Do not write ad-hoc serial scripts.** Subcommands: `port`, `wait-usb`, `run`, `snap`, `watch`, `mode-wait`, `cycle`, `flash-main`, `flash-front`. It detects end of reply from the CLI protocol and refuses TX/PTT commands.
```powershell
pwsh tools/radio.ps1 snap                       # fwinfo, frontinfo, mode, status, errors, cpu
pwsh tools/radio.ps1 run mode errors -Json
pwsh tools/radio.ps1 watch frontinfo -Every 2 -For 10
pwsh tools/radio.ps1 cycle -Count 3 -RxSeconds 60   # power cycle (only when asked)
pwsh tools/radio.ps1 flash-main -Build              # build release, flash, activate, fwinfo
```

- **CLI** `VID_1209&PID_0001&MI_02` (last seen COM6): `version` / `status` / `mode` / `power` / `stats` / `fwinfo` (line `\r\n`)
- **CAT** `MI_00` (last seen COM5, not a fixed COM7): `ID;` `IF;` `FA;` …
- **UAC**: Speakers "Druzhba-M Transceiver" = PC→TX; Microphone "Druzhba-M Transceiver" = RX→PC
- **FW update (main)**: CLI is the path. `tools/fw_flash.ps1` on `MI_02`, then `-Activate` (`fwactivate` sets `SWAP_BANK` and resets). Do not erase the active bank. **FW update (front)**: `tools/fw_flash_front.ps1` over main's USB (rollback on the front); `radio.ps1 flash-front` wraps it.
- ST-Link / `probe-rs` / `cargo run` is the exception: USB does not enumerate, or the user asked. Do not switch to it because a probe is missing. Do everything else over radio USB (CLI, CAT, UAC).
- Resolve COM by VID/PID if numbers change. ST-Link VCP is COM3 (not radio).
- **NanoVNA**: agent can drive it over USB shell. Ask the user to clip it, then sweep and read S11/S21 yourself. Do not ask them to paste plots. Details: `.opencode/notes.md`.

## Code Access Rules
**ALWAYS read code yourself. NEVER ask user to show you what you can read.**

- If you need to understand code structure — read the files directly
- If you need to find something — grep/read yourself
- Only ask user to show something if it's impossible to access (e.g., runtime output, hardware state)

## Testing Policy (CRITICAL)
**Unit tests on x86. No emulation. No code splitting.**

- **Test actual code** — no "logic-only" modules, test the real firmware code with mocks
- **MockI2C for x86** — `common::MockI2C` implements `embedded_hal_async::i2c::I2c`, used as `PeripheralsI2C`/`MainBoardI2C` on x86
- **Run on x86** — `cargo test --target x86_64-pc-windows-msvc` for fast feedback
- **No emulators** — no QEMU, no Renode, no hardware simulation
- **No feature flags** — zero `#[cfg(feature = "...")]` for test separation

## Conditional Compilation Policy (CRITICAL)
**One code for firmware and tests. Minimal `#[cfg]` in module code.**

- embassy-stm32, cortex-m, cortex-m-rt — **target-specific deps** (ARM only in Cargo.toml)
- Node modules with I2C-only deps (hf_amp, lpf, bpf, mixer, crystal_filter, if_amplifier) — available on both ARM and x86, no cfg in module code
- Node modules with Peri/GPIO/SAI/Timer deps (audio_panel, audio, fan, etc.) — cfg-gated in mod.rs
- Minimum cfg lines:
  - `lib.rs`: 4 lines — cordic_math/fmac_fir soft vs hardware switching (`target_os = "none"`)
  - `runtime_stats.rs`: ~5 lines — `extern "C"` linker symbols (`__sdata`, `__edata`, `__sbss`, `__ebss`) don't exist on x86
  - `main.rs`: ~2 lines — binary entry point
  - `mod.rs` files: cfg-gate firmware-only modules (Peri/GPIO/SAI deps)
  - `types.rs` files: `PeripheralsI2C` = `embassy_stm32::I2c` on ARM, `MockI2C` on x86
  - `instrumented` macro: generates `#[cfg(target_os = "none")]` for cortex_m instrumentation code
- NEVER add `#[cfg(feature = "target")]` or similar feature flags for conditional compilation.
- DSP WAV generation tests are a separate x86 tool (xtask), not embedded tests.