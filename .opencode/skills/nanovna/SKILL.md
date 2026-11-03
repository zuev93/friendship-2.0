---
name: nanovna
description: Drive the NanoVNA-H over USB and turn S21 into filter numbers. Use when measuring BPF, HPF, S21, S11, capture, sweep, marker, or insertion loss. Do not ask the user to paste a plot.
---

# NanoVNA

Do not write a Python or PowerShell file into the repo. Inline the serial calls, compute in the same command, delete nothing you did not create. Close the port when done. NanoVNA-Saver holding the COM blocks the open.

## Port

NanoVNA-H, firmware 1.2.44. `VID_0483&PID_5740`. Not ST-Link `VID_0483&PID_374F`. 115200 8N1, newline `` `r ``. Prompt `ch>`.

## Commands that work

| Want | Send |
| --- | --- |
| Current grid | `sweep` |
| Set grid | `sweep <startHz> <stopHz> 101` |
| Bin frequencies | `frequencies` |
| S11 real imag | `data 0` |
| S21 real imag | `data 1` |
| LCD | `capture` then read 153613 bytes. Do not use unless the user asked for a frame. |
| Scale | `trace <0\|1> scale <dB/div>` then `trace <0\|1> refpos <n>` |
| Marker | `marker 1 <index>` — index into `frequencies`, not Hz |

Prefer `frequencies` + `data 1` (and `data 0` if S11 is needed). That is the measurement. `capture` is ~100× slower (153613 bytes) and is only for a saved LCD frame the user asked for. Do not set scale or marker just to grab a screenshot.

`sweep` resets the vertical scale. Scale and marker matter only when a capture was requested. Set them after `sweep`, then `capture`.

`refpos` is the grid index of the reference level, counted from the bottom, not divisions down from the top. Verified on this NanoVNA-H 1.2.44: `scale 5` + `refpos 7` puts 0 dB on the top line and about −35 dB at the bottom. `refpos 1` puts 0 near the bottom and +30 on top. Do not use `scale 10` + `refpos 2` — that paints +50 above 0 and crams the filter into the bottom cells. A passive S21/S11 frame wants 0 at the top.

## Capture

Header is 9 bytes, then 320×240 RGB565 little-endian. Wait about 2 s after `sweep` before `data` or `capture`. dB = `20*log10(hypot(re, im))`. Pair `frequencies` with `data` by line order. Ignore non-numeric lines. Default path is `data`, not `capture`.

## Filter numbers

Shelf = median of S21 on the flat passband, not the last 30% if the high end sags. fc = interpolated shelf−3 dB. f−6 = interpolated shelf−6 dB. Shelf start = first point within 1 dB of the shelf. Ripple = peak-to-peak from shelf start to the right edge.

Horizontal window for an HPF frame: left = f−6, right = fc of the next HPF. If the radio set-frequency is past that right edge, extend the stop so the marker is on screen, not glued to the border. Marker index = nearest `frequencies` bin to the set frequency.

BPF with no peak: do not invent fc. Report the floor.

## Do not

- `capture` unless the user asked for an LCD frame. Read `data 1` / `data 0`.
- Ask the user to read the screen or paste a plot.
- Leave `*.py`, `fit-*`, or `scale-check*` in `docs/`.
- Treat an open-port sweep as the filter. CH0/CH1 must be clipped through the board.
- Change the grid unless the user asked for a zoomed frame. Calibration belongs to the current grid. Absolute dB after a new `sweep` is shape, not a thru-cal.
