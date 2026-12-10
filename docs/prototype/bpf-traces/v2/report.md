# BPF/HPF acceptance, phase 1 (v2)

Bench: NanoVNA-H fw 1.2.44 on COM4 (CH0 → board in, CH1 ← board out), radio CAT COM5, CLI COM6. No TX. Current firmware tables (HPF+BPF), gain normal unless noted.
NanoVNA `cal` reply: `load isoln Es Er Et cal'ed` — the unit reports the calibration as applied; the range was NOT queried or changed (not touched per rules), so treat absolute dB as indicative. Every trace is 13 segments × 101-point `scan` (data 7), 1313 points 0.1–60 MHz (finest steps ≈10 kHz in 1–30 MHz). Raw CSVs: `csv/`, parameters JSON: `v2-params.json`.
Normalized = S21 − S21_ref (ref = FA 0.5 MHz, HPF bypass U3p1 + BPF bypass U5p3, not flat: −5.0 dB @0.1 MHz, −3.6 @1–8 MHz, −0.7 @50, −2.7 @60 MHz). All S21 values below are normalized unless stated.

## Regions measured (FA set and read back OK for every one)

24 regions + gain check, names rNN = trace id (plots `v2-<id>.png`, raw CSV `csv/v2-<id>.csv`). Region 25 (50–60 MHz, U3p1+U5p3) is the same path as ref.

## Parameter table (S21 dB, freqs MHz)

Columns: IL = BPF peak or HPF shelf (median over 1.5–2.5× the row's firmware min), ctr IL = at the −1 dB centre, ripple within −1 dB band (HPF: to 2.5× fw min), steep = dB/octave between −6 and −30 dB (BPF: lower skirt; HPF: −6..−40 dB), shape = BW(−30)/BW(−3), RL = return loss min/max inside passband, floor = lowest S21 in stop band. "—" = not reached / not applicable.

| trace | FA MHz | HPF | BPF | IL/shelf dB | ctr IL | ripple | -1 lo | -1 hi | -3 lo | -3 hi | -6 lo | -20 lo | -40 lo | BW3 | fc | steep dB/oct | shape30/3 | RL min/max | floor |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| ref | 0.5000 | U3p1 byp | U5p3 byp | 0.00 | 0.00 | 0.00 | — | — | — | — | — | — | — | — | — | — | — | 4.5/15.6 | — |
| r02 | 1.1500 | U1p1 | U5p3 byp | -0.43 | -0.22 | 1.14 | 0.95 | — | 0.90 | — | 0.86 | 0.70 | 0.49 | — | — | 41.6 | — | 7.2/21.6 | -68.7 |
| r03 | 1.8875 | U1p1 | U4p1 | -0.21 | -0.23 | 0.97 | 2.30 | 2.94 | 1.36 | 3.23 | 1.28 | 0.98 | 0.83 | 1.87 | 2.09 | 46.9 | 2.4 | 7.6/20.3 | -74.4 |
| r04 | 2.4875 | U1p2 | U4p1 | -1.69 | -1.84 | 0.99 | 2.70 | 3.07 | 2.07 | 3.17 | 1.90 | 1.59 | 1.30 | 1.09 | 2.56 | 58.2 | 4.3 | 6.5/33.7 | -77.0 |
| r05 | 2.8000 | U1p2 | U5p3 byp | -0.39 | -0.17 | 1.19 | 2.17 | — | 2.06 | — | 1.97 | 1.60 | 1.10 | — | — | 40.7 | — | 7.2/21.2 | -73.1 |
| r06 | 3.5500 | U1p2 | U4p2 | -1.52 | -1.52 | 0.98 | 3.33 | 3.91 | 3.10 | 4.56 | 3.02 | 2.69 | 2.10 | 1.46 | 3.76 | 64.3 | 2.9 | 8.0/25.0 | -77.2 |
| r07 | 4.4300 | U1p2 | U5p3 byp | -0.40 | -0.17 | 1.18 | 2.17 | — | 2.06 | — | 1.97 | 1.60 | 1.10 | — | — | 40.8 | — | 7.2/21.2 | -78.2 |
| r08 | 5.7550 | U1p3 | U5p3 byp | -1.02 | -0.30 | 1.78 | 4.03 | — | 3.88 | — | 3.72 | 3.05 | 2.09 | — | — | 40.8 | — | 5.3/29.0 | -75.8 |
| r09 | 7.1000 | U1p3 | U4p3 | -2.98 | -3.02 | 0.99 | 6.52 | 7.78 | 6.23 | 8.07 | 6.04 | 5.41 | 4.15 | 1.84 | 7.09 | 72.5 | 3.4 | 10.9/35.3 | -77.2 |
| r10 | 7.6450 | U1p3 | U5p3 byp | -1.02 | -0.31 | 1.78 | 4.03 | — | 3.88 | — | 3.72 | 3.05 | 2.08 | — | — | 40.4 | — | 5.3/28.7 | -73.9 |
| r11 | 8.3700 | U1p4 | U5p3 byp | -1.62 | -0.63 | 2.04 | 6.34 | — | 6.06 | — | 5.79 | 4.72 | 3.12 | — | — | 38.1 | — | 4.4/25.9 | -89.3 |
| r12 | 10.0000 | U1p4 | U4p4 | -3.91 | -4.02 | 1.00 | 8.90 | 10.65 | 8.37 | 11.02 | 8.07 | 7.13 | 6.01 | 2.65 | 9.60 | 74.7 | 3.2 | 9.9/19.9 | -78.0 |
| r13 | 11.2500 | U1p4 | U5p3 byp | -1.62 | -0.62 | 2.12 | 6.34 | — | 6.06 | — | 5.79 | 4.72 | 3.13 | — | — | 38.4 | — | 4.4/25.9 | -75.2 |
| r14 | 12.6500 | U2p1 | U5p3 byp | -0.82 | -0.55 | 1.31 | 10.93 | — | 10.33 | — | 9.85 | 8.00 | 5.15 | — | — | 36.4 | — | 4.7/11.7 | -80.1 |
| r15 | 14.2750 | U2p1 | U5p1 | -6.81 | -6.81 | 0.89 | 13.68 | 14.51 | 13.27 | 15.98 | 12.07 | 10.94 | 9.64 | 2.71 | 14.56 | 105.2 | 3.9 | 6.7/14.0 | -77.4 |
| r16 | 15.2250 | U2p1 | U5p3 byp | -0.81 | -0.54 | 1.30 | 10.93 | — | 10.33 | — | 9.85 | 8.00 | 5.17 | — | — | 36.5 | — | 4.7/11.7 | -74.7 |
| r17 | 16.4500 | U2p2 | U5p3 byp | -0.66 | -0.04 | 2.16 | 14.88 | — | 13.84 | — | 13.13 | 10.61 | 6.69 | — | — | 34.9 | — | 3.5/10.7 | -75.9 |
| r18 | 18.2000 | U2p2 | U5p2 | -5.42 | -5.42 | 0.95 | 17.16 | 18.82 | 16.66 | 19.21 | 16.30 | 15.01 | 13.12 | 2.55 | 17.89 | 113.9 | 3.9 | 11.6/16.8 | -79.0 |
| r19 | 19.2325 | U2p2 | U5p3 byp | -0.76 | -0.09 | 2.20 | 14.79 | — | 13.82 | — | 13.12 | 10.59 | 6.67 | — | — | 34.8 | — | 3.5/10.7 | -75.3 |
| r20 | 19.8800 | U2p3 | U5p3 byp | -1.57 | -0.11 | 2.86 | 16.38 | — | 15.70 | — | 15.00 | 12.19 | 7.32 | — | — | 32.9 | — | 3.3/10.1 | -77.5 |
| r21 | 21.2250 | U2p3 | U5p4 | -9.21 | -9.21 | 0.94 | 19.31 | 21.33 | 18.92 | 21.98 | 18.55 | 16.97 | 14.86 | 3.06 | 20.39 | 110.1 | — | 6.7/11.1 | -79.4 |
| r22 | 22.3300 | U2p3 | U5p3 byp | -1.61 | -0.12 | 2.88 | 16.36 | — | 15.68 | — | 14.99 | 12.19 | 7.36 | — | — | 33.1 | — | 3.3/10.1 | -77.3 |
| r23 | 24.3700 | U2p4 | U5p3 byp | -1.89 | -1.67 | 1.19 | 26.54 | — | 21.30 | — | 18.95 | 14.62 | 8.42 | — | — | 29.1 | — | 3.7/6.9 | -77.6 |
| r24 | 38.0200 | U3p2 | U5p3 byp | 0.44 | 0.72 | 1.25 | 33.53 | — | 23.30 | — | 22.18 | 18.34 | 10.98 | — | — | 33.5 | — | 4.3/7.2 | -75.1 |

BPF fc is the geometric centre of the −3 dB points. HPF "-1/-3/-6/-20/-40 lo" are the rising-skirt frequencies relative to the filter's own shelf. HPF rows U2p3, U2p4, U3p2 have ripple 1.2–2.5 dB over the passband, so their −1 dB points depend on the shelf definition (see anomalies).

## Gain check @ 7.1 MHz (U1p3 + U4p3)

| gain | S21 @7.1 | peak | S11 @7.1 | plot |
|---|---|---|---|---|
| normal | −6.48 dB | −6.45 @7.00 | −22.4 | |
| pre | −7.72 dB | −7.64 @7.17 | −17.8 | |
| att | −17.12 dB | −17.10 @7.03 | −25.4 | [v2-gain-7p1.png](v2-gain-7p1.png) |

Preamp is 1.2 dB worse than normal, attenuator −10.6 dB vs normal. (Raw S21, includes board input path; ref is ≈−3.6 dB.)

## Cut-off proposal (no code edited)

### HPF rows (rule: start = own -1 dB point)

| row | fw min | fw max | meas -1 dB | meas -3 dB | proposed min | proposed max (= next min) | passband shelf vs ref dB | note |
|---|---|---|---|---|---|---|---|---|
| U1p1 | 1.0 | 2.475 | 0.95 | 0.90 | 0.95 | 2.17 | -0.43 | -1 dB at 0.05 MHz below fw min (table could start lower) |
| U1p2 | 2.475 | 4.86 | 2.17 | 2.06 | 2.17 | 4.03 | -0.39 | -1 dB at 0.31 MHz below fw min (table could start lower) |
| U1p3 | 4.86 | 7.74 | 4.03 | 3.88 | 4.03 | 6.34 | -1.02 | -1 dB at 0.83 MHz below fw min (table could start lower) |
| U1p4 | 7.74 | 11.5 | 6.34 | 6.06 | 6.34 | 10.93 | -1.62 | -1 dB at 1.40 MHz below fw min (table could start lower) |
| U2p1 | 11.5 | 15.7 | 10.93 | 10.33 | 10.93 | 14.88 | -0.82 | -1 dB at 0.57 MHz below fw min (table could start lower) |
| U2p2 | 15.7 | 19.265 | 14.88 | 13.84 | 14.88 | 16.38 | -0.66 | -1 dB at 0.82 MHz below fw min (table could start lower) |
| U2p3 | 19.265 | 22.706 | 16.38 | 15.70 | 16.38 | 26.54 | -1.57 | -1 dB at 2.89 MHz below fw min (table could start lower); repaired, re-measured |
| U2p4 | 22.706 | 26.038 | 26.54 | 21.30 | 26.54 | 33.53 | -1.89 | firmware starts 3.83 MHz too early (17% below -1 dB) |
| U3p2 | 26.038 | 50 | 33.53 | 23.30 | 33.53 | 50.00 | 0.44 | firmware starts 7.49 MHz too early (29% below -1 dB) |
| U3p1 (bypass) | 0 | <1.0 and >50 | n/a | n/a | keep: <1.0 and >50 | | 0 | ref trace non-flat: −5.0 dB @0.1, −3.6 @1–8, −0.7 @50, −2.7 @60 |

### BPF rows (rule: window = -1 dB points)

| row | fw min | fw max | meas -1 dB lo | -1 dB hi | -3 dB lo | -3 dB hi | proposed min | proposed max | peak f | IL peak (vs ref) | note |
|---|---|---|---|---|---|---|---|---|---|---|---|
| U4p1 | 1.3 | 2.5 | 2.30 | 2.94 | 1.36 | 3.23 | 2.30 | 2.94 | 2.64 | -0.21 | |
| U4p2 | 3.1 | 4.0 | 3.33 | 3.91 | 3.10 | 4.56 | 3.33 | 3.91 | 3.57 | -1.52 | |
| U4p3 | 6.65 | 7.55 | 6.52 | 7.78 | 6.23 | 8.07 | 6.52 | 7.78 | 6.97 | -2.98 | |
| U4p4 | 9.0 | 11.0 | 8.90 | 10.65 | 8.37 | 11.02 | 8.90 | 10.65 | 9.48 | -3.91 | |
| U5p1 | 13.8 | 14.75 | 13.68 | 14.51 | 13.27 | 15.98 | 13.68 | 14.51 | 14.04 | -6.81 | retuned by owner |
| U5p2 | 17.2 | 19.2 | 17.16 | 18.82 | 16.66 | 19.21 | 17.16 | 18.82 | 17.95 | -5.42 | retuned by owner |
| U5p4 | 20.5 | 21.95 | 19.31 | 21.33 | 18.92 | 21.98 | 19.31 | 21.33 | 20.25 | -9.21 | retuned by owner |
| U5p3 (bypass) | 0 | MAX | n/a | | | | keep as default | | | | |

### Table gaps/overlaps in measured -1 dB ranges

HPF: measured -1 dB starts vs fw: U1p1 0.95 (fw 1.0), U1p2 2.17 (fw 2.475), U1p3 4.03 (fw 4.86), U1p4 6.34 (fw 7.74), U2p1 10.93 (fw 11.5), U2p2 14.88 (fw 15.7), U2p3 16.38 (fw 19.265), U2p4 26.54 (fw 22.706), U3p2 33.53 (fw 26.038)

### Amateur bands vs firmware-selected filter -1 dB passband

| band | MHz | fw HPF/BPF at lo..hi | filter -1 dB window | band inside? | verdict |
|---|---|---|---|---|---|
| 160m | 1.8–2.0 | U1p1/U4p1 .. U1p1/U4p1 | U4p1 2.30–2.94 | NO | filter needs retuning (band outside -1 dB passband) |
| 80m | 3.5–3.8 | U1p2/U4p2 .. U1p2/U4p2 | U4p2 3.33–3.91 | yes | ok |
| 40m | 7.0–7.2 | U1p3/U4p3 .. U1p3/U4p3 | U4p3 6.52–7.78 | yes | ok |
| 30m | 10.1–10.15 | U1p4/U4p4 .. U1p4/U4p4 | U4p4 8.90–10.65 | yes | ok |
| 20m | 14.0–14.35 | U2p1/U5p1 .. U2p1/U5p1 | U5p1 13.68–14.51 | yes | ok (retuned; combo IL −6.8…−7.2 dB in band) |
| 17m | 18.068–18.168 | U2p2/U5p2 .. U2p2/U5p2 | U5p2 17.16–18.82 | yes | ok (retuned; combo IL −5.5 dB in band) |
| 15m | 21.0–21.45 | U2p3/U5p4 .. U2p3/U5p4 | U5p4 19.31–21.33 | NO | top of band 21.33–21.45 outside the -1 dB window (retuned; combo IL −9.7…−10.3 dB at 21.0–21.45; peak still at 20.25) |
| 12m | 24.89–24.99 | U2p4/U5p3 .. U2p4/U5p3 | U2p4 ≥26.54 (BPF bypass) | NO | filter needs retuning (band outside -1 dB passband) |
| 10m | 28.0–29.7 | U3p2/U5p3 .. U3p2/U5p3 | U3p2 ≥33.53 (BPF bypass) | NO | filter needs retuning (band outside -1 dB passband) |

## Plots

- Transceiver view: [v2-transceiver-view.png](v2-transceiver-view.png) (firmware boundaries dashed, amateur bands shaded)
- Overlays: [HPF norm](v2-overlay-hpf.png), [HPF raw](v2-overlay-hpf-raw.png), [BPF combos norm](v2-overlay-bpf.png), [BPF raw](v2-overlay-bpf-raw.png)
- Per filter: `v2-ref.png`, `v2-r02.png` … `v2-r24.png` (S21 raw+norm log-f, zoom, S11); see table for id→path map.

## Anomalies / notes

- BPF 20/17/15 m retuned by the owner, re-measured (U5p1/U5p2/U5p4). Before → after: peak IL −5.92 → −6.81 / −6.57 → −5.42 / −9.28 → −9.21 dB; peak f 13.64 → 14.04 / 17.50 → 17.95 / 19.6 → 20.25 MHz; −1 dB window 13.23–14.15 → 13.68–14.51 / 16.81–18.32 → 17.16–18.82 / 18.92–20.74 → 19.31–21.33 MHz; −3 dB window 12.19–15.74 → 13.27–15.98 / 16.18–18.85 → 16.66–19.21 / 18.49–21.78 → 18.92–21.98 MHz; in-band combo loss (mean, normalized) 14.0–14.35: −6.94 → −6.93 dB (−6.4…−7.5 → −6.8…−7.2); 18.068–18.168: −7.14 → −5.46 dB; 21.0–21.45: −10.84 → −10.05 dB (−10.5…−11.2 → −9.7…−10.3). 20 m and 17 m are now inside the −1 dB window; 15 m is still short (window ends 21.33, peak 20.25 MHz, below firmware window 20.5–21.95). Old traces kept as csv/v2-r{15,18,21}-before-retune.csv. New ref drifted up to +0.64 dB (mean +0.26; +0.4 at 12–16 MHz, +0.5 at 16–30 MHz) relative to old v2-ref.csv, so the three new traces are normalized to the NEW ref (saved as csv/v2-ref-after-retune.csv); other rows keep the old ref, old v2-ref.csv kept. The remaining notes below that mention U5p1/U5p2/U5p4 describe the pre-retune state.
- The 160 m filter (U4p1) peaks at 2.64 MHz, −1 dB window 2.30–2.94: 160 m (1.8–2.0) is outside. Passband IL is only −0.2 dB so this is a retune (too high), not a table issue.
- HPF U2p4 and U3p2 are far from the firmware cut-offs: −1 dB at 26.5 and 33.5 MHz (−3 dB at 21.3 and 23.3); 12 m and 10 m are in the HPF skirt/low edge. U2p3 was −5.8 dB before the owner repaired it; now −1.6 dB (see note below). Top-band HPFs also ripple 1.2–2.5 dB.
- U2p3 repaired by the owner, re-measured: shelf loss −5.81 → −1.57 dB, −1 dB point 18.39 → 16.38 MHz, −3 dB point 17.12 → 15.70 MHz, ripple 2.47 → 2.86 dB, r21 combo (U2p3+U5p4) IL at 21.0–21.45 MHz −14.3 (centre) → −10.5…−11.2 dB. Old traces kept as csv/v2-r2{0,1,2}-before-repair.csv. Ref re-measured: max drift 0.07 dB over 1–30 MHz, old v2-ref.csv kept. The repaired HPF now cuts off ~3 MHz below the firmware U2p3 minimum (19.265 MHz).
- Firmware HPF rows 1–2: the −1 dB point is below fw min for U1p1–U2p3, i.e. table starts later than needed (safe), but each BPF/HPF pair must still be rechecked after retune.
- Reference is non-flat (user already knew); all "normalized" values inherit its error, mostly above 40 MHz.
- `run errors`: boot entries only (uptime 1 s): `Lpf init error GpioInit(Bus(Nack))`, `Bpf init error GpioInit TCA9555 init Bus…`, `HfAmp MCP4728 Write / ADS1015 0x49 Nack / DacUnverified`, `Mode hardware degraded`, `Power 3V3 UVLO trip` ×3 (2.1–2.4 V), then repeated `FrontLink no heartbeat, releasing front PTT`. The BPF/HPF multiplexers did switch per region despite the boot-time TCA9555 nack (every region trace differs as expected).
- The CLI has no `standby` command (`?`); standby reached by `power` toggle, snap confirmed `mode: StandBy`.
