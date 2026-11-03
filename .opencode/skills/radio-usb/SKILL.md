---
name: radio-usb
description: Talk to the Druzhba radio over USB. Use when setting frequency, mode, power, gain, CLI, or CAT. Triggers: FA, COM port, CLI, CAT, mode, power, gain, version, fwinfo.
---

# Radio USB

Do not write a new script file. Do not hardcode COM5/COM6. Resolve the port, send one command, close the port.

## Ports

`VID_1209&PID_0001`. Ignore ST-Link `VID_0483&PID_374F`.

| Port | Interface | Line |
| --- | --- | --- |
| CAT | `MI_00` | no newline. 8N1 |
| CLI | `MI_02` | `\r\n`. 8N1, 115200 |

PowerShell: never name a function `Cli` or `Cat` (`Clear-Item`, `Get-Content`).

```powershell
Get-CimInstance Win32_SerialPort | Where-Object { $_.PNPDeviceID -match 'VID_1209&PID_0001' } | Select-Object DeviceID, PNPDeviceID
```

## CLI

Commands: `version`, `status`, `mode`, `power`, `errors`, `gain`, `gain att|normal|pre`, `nb`, `nb 1000`, `nb on|off`, `fwinfo`, `fwtest`, `help`.

`errors` prints the main log. One line per record: severity, module, uptime, text. `errors: none` means the store is empty.

`power` is a toggle. BPF GPIO is live only outside `Booting` / `StandBy` / `CoolDown`, and only if frequency ≠ 0. Set frequency after `Rx`.

```powershell
$p = New-Object System.IO.Ports.SerialPort $com, 115200, None, 8, One
$p.DtrEnable = $true; $p.RtsEnable = $true; $p.NewLine = "`r`n"
$p.Open(); Start-Sleep -Milliseconds 50; $p.DiscardInBuffer(); $p.WriteLine('mode')
Start-Sleep -Milliseconds 250; $p.ReadExisting(); $p.Close()
```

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

Firmware flash is `tools/fw_flash.ps1` on the CLI port. `-Activate` sends `fwactivate`: set `SWAP_BANK` and reset. The staged bank becomes active. Do not erase the running bank. ST-Link is only if USB does not enumerate, or the user asked for it.
