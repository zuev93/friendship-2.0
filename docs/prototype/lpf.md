# LPF

Nine relay filters. Switch table: `main-controller/src/peripherals/modules/lpf.rs`. Sheet: `hardware/lpf_schem/`.

Switch points are the measured fc. Sheet labels are not.

S21, thru-cal, 0.05–50 MHz, 101 points. IL is the passband shelf. fc is shelf−3 dB, about ±0.25 MHz. Clip ports were not written down. The number is this path, relays included.

| # | Relay | FW ≤ | fc | f−6 | IL | Ripple | S11 | Frame |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | K1 | 3.15 | 3.15 | 3.38 | −1.4 | 0.4 | −22 | [1](lpf-traces/k01.png) |
| 2 | K2 | 6.70 | 6.70 | 7.19 | −1.4 | 0.6 | −23 | [2](lpf-traces/k02.png) |
| 3 | K3 | 9.85 | 9.85 | 10.57 | −1.4 | 0.9 | −22 | [3](lpf-traces/k03.png) |
| 4 | K4 | 14.49 | 14.49 | 15.45 | −1.4 | 1.1 | −21 | [4](lpf-traces/k04.png) |
| 5 | K5 | 19.23 | 19.23 | 20.37 | −1.5 | 1.0 | −21 | [5](lpf-traces/k05.png) |
| 6 | K6 | 21.13 | 21.13 | 22.61 | −1.4 | 1.1 | −20 | [6](lpf-traces/k06.png) |
| 7 | K7 | 24.72 | 24.72 | 26.33 | −1.5 | 1.1 | −20 | [7](lpf-traces/k07.png) |
| 8 | K8 | 31.53 | 31.53 | 33.52 | −1.5 | 1.2 | −19 | [8](lpf-traces/k08.png) |
| 9 | K9 | 41.95 | 41.95 | 44.27 | −1.6 | 1.0 | −21 | [9](lpf-traces/k09.png) |

S11 in that table is the shelf, not the top of the window. At the top of K4/K6 the carrier is already on the skirt: 14.2 MHz is −3.7 dB, S11 −9 dB. 21.0 MHz is −4.2 dB, S11 −7 dB.

2nd harmonic of the frequency that selects the relay. Bar for this PA is about −40 dB. Elliptic notch then a rising floor is the filter shape, not a fault. The number that matters is the harmonic, not the notch depth.

| Use | Relay | 2nd | dB |
| --- | --- | --- | --- |
| 1.8 | K1 | 3.6 | −10 |
| 3.5 | K2 | 7.0 | −6 |
| 7.1 | K3 | 14.2 | −24 |
| 10.1 | K4 | 20.2 | −27 |
| 14.2 | K4 | 28.4 | −28 |
| 18.1 | K5 | 36.2 | −43 |
| 21.0 | K6 | 42 | −41 |
| 28 | K8 | 56 | off this sweep |

160 m and 80 m are not fixed by moving the firmware point or by the sheet label. 2×f sits on the skirt of the same relay. 10 m 2nd is above 50 MHz, not on this grid.

Frames: 5 dB/div, 0 dB on the top line, bottom about −35 dB. Deeper notches are off screen.

SWR zeros, 5 MHz, generator 3.5 V through the −30 dB pad: no-RF `fwd` 496, `ref` 489. 50 Ω leaves `ref` on that floor. Open ANT: `fwd` 697, `ref` 680, channels within 1 dB. No extra dB trim.

<table>
<tr>
<td><img src="lpf-traces/k01.png" width="320"><br>1</td>
<td><img src="lpf-traces/k02.png" width="320"><br>2</td>
<td><img src="lpf-traces/k03.png" width="320"><br>3</td>
</tr>
<tr>
<td><img src="lpf-traces/k04.png" width="320"><br>4</td>
<td><img src="lpf-traces/k05.png" width="320"><br>5</td>
<td><img src="lpf-traces/k06.png" width="320"><br>6</td>
</tr>
<tr>
<td><img src="lpf-traces/k07.png" width="320"><br>7</td>
<td><img src="lpf-traces/k08.png" width="320"><br>8</td>
<td><img src="lpf-traces/k09.png" width="320"><br>9</td>
</tr>
</table>
