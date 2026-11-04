# Prototype bring-up tracker

Assembly, measurement, and leftover work for this prototype. Not a design spec. Update the board file when a part is fitted or a sweep is done. Leave a row blank rather than guessing a number.

Status: `blocked` needs a part or a fix before the check can pass. `open` can be done now. `done` has a recorded result.

## Boards

| Board | Firmware module | Assembly | Notes |
| --- | --- | --- | --- |
| Mixer | enabled | complete | Checked with generator. Signal is going through with ~7db, trim is tuned (si5351 gives pretty good meandr, no actual tuning is required). |
| Crystal filter | enabled | complete | Levels are too low. Il ~ -2.5db |
| BPF / HPF | enabled | blocked | [bpf.md](bpf.md). Missing `SN74CBTLV3253DGVR`. HPF is working but 3 top bands are flaky. BPF are not tested nor tuned. Firmware must be updated with real cuttof frequencies. |
| LPF | enabled | open | [lpf.md](lpf.md). IL −1.4 dB. 160/80 2nd harmonic is −6…−10 dB. SWR zeros 496/489. |
| HF PA | enabled | blocked | [hf-amp.md](hf-amp.md). Driver burned, replace it. Logic ran. Power not measured. |
| IF amplifier | disabled | unknown | same. Two AD8367. |
| Audio panel | enabled | blocked | [audio-panel.md](audio-panel.md). +5 V bad, CS4272 silent on I2C. |
| Front panel | separate firmware | open | [front-panel.md](front-panel.md). Checked except WM8940. No +8 V for the hand mic. |
| Control / power | enabled | open | [control-power.md](control-power.md). Built and basically working. USB firmware update unfinished. USB audio not checked. Problems with power +3.3v. Transient current spike seems to overload the bus and power controller shuts down. |

Firmware-disabled means the task is not spawned. It is not a statement about the PCB.
