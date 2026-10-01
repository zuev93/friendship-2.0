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
| LCD | `capture` then read 153613 bytes |
| Scale | `trace <0\|1> scale <dB/div>` then `trace <0\|1> refpos <n>` |
| Marker | `marker 1 <index>` — index into `frequencies`, not Hz |

`sweep` resets the vertical scale. Set scale after every `sweep`, then set the marker, then `capture`.

Vertical +20…−20 dB, verified on the LCD: `trace 0 scale 5`, `trace 0 refpos 4`, same for trace 1. That is 5 dB/div, 0 dB four divisions down. Do not use −15…+15. A shelf of −10…−15 puts the −6 dB point off that scale.

## Capture

Header is 9 bytes, then 320×240 RGB565 little-endian. Wait about 2 s after `sweep` before `data` or `capture`. dB = `20*log10(hypot(re, im))`. Pair `frequencies` with `data` by line order. Ignore non-numeric lines.

## Filter numbers

Shelf = median of S21 on the flat passband, not the last 30% if the high end sags. fc = interpolated shelf−3 dB. f−6 = interpolated shelf−6 dB. Shelf start = first point within 1 dB of the shelf. Ripple = peak-to-peak from shelf start to the right edge.

Horizontal window for an HPF frame: left = f−6, right = fc of the next HPF. If the radio set-frequency is past that right edge, extend the stop so the marker is on screen, not glued to the border. Marker index = nearest `frequencies` bin to the set frequency.

BPF with no peak: do not invent fc. Report the floor.

## Do not

- Ask the user to read the screen or paste a plot.
- Leave `*.py`, `fit-*`, or `scale-check*` in `docs/`.
- Treat an open-port sweep as the filter. CH0/CH1 must be clipped through the board.
- Change the grid unless the user asked for a zoomed frame. Calibration belongs to the current grid. Absolute dB after a new `sweep` is shape, not a thru-cal.
