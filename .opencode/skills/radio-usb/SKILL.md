---
name: radio-usb
description: Talk to the Druzhba radio over USB. Use when setting frequency, mode, power, gain, CLI, or CAT. Triggers: FA, COM port, CLI, CAT, mode, power, gain, version, fwinfo.
---

# Radio USB

Use `tools/radio.ps1` for the CLI. Do not write ad-hoc serial scripts and do not hardcode COM numbers.

```powershell
pwsh tools/radio.ps1 port | wait-usb | snap
pwsh tools/radio.ps1 run mode "gain att" [-Json]
pwsh tools/radio.ps1 watch frontinfo -Every 4 -For 60
pwsh tools/radio.ps1 mode-wait Rx -Timeout 20
pwsh tools/radio.ps1 cycle -Count 3 -RxSeconds 60
pwsh tools/radio.ps1 flash-main -Build | flash-front
```

Safety: never send TX or PTT keying commands and never enable the PA. `radio.ps1 run` refuses them by name.

## Ports

`VID_1209&PID_0001`. Ignore ST-Link `VID_0483&PID_374F`.

| Port | Interface | Line |
| --- | --- | --- |
| CAT | `MI_00` | no newline. 8N1 |
| CLI | `MI_02` | `\r\n`. 8N1, 115200 |

## CLI

Commands: `version`, `status`, `mode`, `power`, `errors`, `gain`, `gain att|normal|pre`, `nb`, `nb 1000`, `nb on|off`, `fwinfo`, `fwtest`, `help`.

`errors` prints the main log. One line per record: severity, module, uptime, text. `errors: none` means the store is empty.

`power` is a toggle. BPF GPIO is live only outside `Booting` / `StandBy` / `CoolDown`, and only if frequency ≠ 0. Set frequency after `Rx`.

## CAT

Kenwood-like. Frequency is 11 decimal digits, Hz. A set often returns empty. Always read back.

```powershell
$p = New-Object System.IO.Ports.SerialPort $com, 115200, None, 8, One
$p.DtrEnable = $true
$p.Open(); Start-Sleep -Milliseconds 30; $p.DiscardInBuffer()
$p.Write('FA00007100000;'); Start-Sleep -Milliseconds 200; $p.ReadExisting() | Out-Null
$p.DiscardInBuffer(); $p.Write('FA;'); Start-Sleep -Milliseconds 200; $p.ReadExisting(); $p.Close()
```

`FA;` empty or missing means the set is unconfirmed. Read again. Do not continue a sweep on an unconfirmed frequency.

USB is the path. CLI, CAT, and UAC cover status, control, and flash. Do not look for ST-Link and do not stop because `probe-rs list` is empty.

Firmware flash: `radio.ps1 flash-main` / `flash-front` (wrap `tools/fw_flash.ps1` and `tools/fw_flash_front.ps1`). Main: `-Activate` sends `fwactivate`: set `SWAP_BANK` and reset. The staged bank becomes active. Do not erase the running bank. ST-Link is only if USB does not enumerate, or the user asked for it.
