# BPF / HPF board

Schematic: `hardware/bpf_schem/`. Switch table: `main-controller/src/peripherals/modules/bpf.rs`.

In general most HPF bands are working. Issues apears on top 3 bands, likely due to parastic capacitance from multiplexers, requires adjusting filters capacitances to account for that.
U4 is missing, hence most of BPF are not tested.
Available BPF are not working, probably subject for tunning or hardware bug.

| # | HPF + BPF | Set | f−6 | fc | Shelf start | IL | Ripple | Frame |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | HPF bypass + BPF bypass | 0.50 | — | — | 0.05 | −1.7 | 0.4 | [1](bpf-traces/zoom-01-lcd.png) |
| 2 | HPF 1.0 + BPF bypass | 1.80 | 0.89 | 0.95 | 1.03 | −1.8 | 1.0 | [2](bpf-traces/zoom-02-lcd.png) |
| 3 | HPF 2.5 + BPF bypass | 3.55 | 2.02 | 2.15 | 2.29 | −2.1 | 1.1 | [3](bpf-traces/zoom-03-lcd.png) |
| 4 | HPF 4.9 + BPF bypass | 7.10 | 3.85 | 4.07 | 4.29 | −2.2 | 1.1 | [4](bpf-traces/zoom-04-lcd.png) |
| 5 | HPF 7.7 + BPF bypass | 10.0 | 6.00 | 6.38 | 6.80 | −2.6 | 1.2 | [5](bpf-traces/zoom-05-lcd.png) |
| 6 | HPF 11.5 + BPF bypass | 12.5 | 9.96 | 10.48 | 11.02 | −3.7 | 1.5 | [6](bpf-traces/zoom-06-lcd.png) |
| 7 | HPF 11.5 + BPF 14 | 14.2 | — | — | — | — | — | [7](bpf-traces/zoom-07-lcd.png) |
| 8 | HPF 11.5 + BPF bypass | 15.2 | 9.96 | 10.48 | 10.93 | −4.1 | 1.8 | [8](bpf-traces/zoom-08-lcd.png) |
| 9 | HPF 15.7 + BPF bypass | 16.5 | 13.34 | 14.05 | 14.78 | −3.8 | 1.4 | [9](bpf-traces/zoom-09-lcd.png) |
| 10 | HPF 15.7 + BPF 18 | 18.1 | — | — | — | — | — | [10](bpf-traces/zoom-10-lcd.png) |
| 11 | HPF 19.3 + BPF bypass | 19.8 | 16.46 | 18.68 | 19.18 | −8.0 | 1.8 | [11](bpf-traces/zoom-11-lcd.png) |
| 12 | HPF 19.3 + BPF 21 | 21.2 | — | — | 20.84 | −6.2 | 1.2 | [12](bpf-traces/zoom-12-lcd.png) |
| 13 | HPF 19.3 + BPF bypass | 22.3 | 16.46 | 18.68 | 20.38 | −6.7 | 1.6 | [13](bpf-traces/zoom-13-lcd.png) |
| 14 | HPF 22.7 + BPF bypass | 24.0 | 18.28 | 19.55 | 20.83 | −7.3 | 1.1 | [14](bpf-traces/zoom-14-lcd.png) |
| 15 | HPF 26 + BPF bypass | 45.0 | 21.88 | 22.73 | 23.00 | −7.6 | 9.0 | [15](bpf-traces/zoom-15-lcd.png) |
| 16 | HPF 4.9 + BPF bypass | 7.10 | 3.85 | 4.07 | 3.85–6.38 | −13 | [n](bpf-traces/zoom-07p1-normal-lcd.png) |
| 17 | HPF 4.9 + BPF bypass | 7.10 | 3.85 | 4.07 | 3.85–6.38 | −22 | [a](bpf-traces/zoom-07p1-att-lcd.png) |
| 18 | HPF 4.9 + BPF bypass | 7.10 | 3.85 | 4.07 | 3.85–6.38 | −13 | [p](bpf-traces/zoom-07p1-pre-lcd.png) |
| 19 | HPF 26 + BPF bypass | 45.0 | 21.88 | 22.73 | 21.88–50 | −15 | [n](bpf-traces/zoom-45-normal-lcd.png) |
| 20 | HPF 26 + BPF bypass | 45.0 | 21.88 | 22.73 | 21.88–50 | −24 | [a](bpf-traces/zoom-45-att-lcd.png) |
| 21 | HPF 26 + BPF bypass | 45.0 | 21.88 | 22.73 | 21.88–50 | −4 | [p](bpf-traces/zoom-45-pre-lcd.png) |

Passband S11 on the BPFs is about −10 dB.

<table>
<tr>
<td><img src="bpf-traces/zoom-01-lcd.png" width="400"><br>1</td>
<td><img src="bpf-traces/zoom-02-lcd.png" width="400"><br>2</td>
<td><img src="bpf-traces/zoom-03-lcd.png" width="400"><br>3</td>
</tr>
<tr>
<td><img src="bpf-traces/zoom-04-lcd.png" width="400"><br>4</td>
<td><img src="bpf-traces/zoom-05-lcd.png" width="400"><br>5</td>
<td><img src="bpf-traces/zoom-06-lcd.png" width="400"><br>6</td>
</tr>
<tr>
<td><img src="bpf-traces/zoom-07-lcd.png" width="400"><br>7</td>
<td><img src="bpf-traces/zoom-08-lcd.png" width="400"><br>8</td>
<td><img src="bpf-traces/zoom-09-lcd.png" width="400"><br>9</td>
</tr>
<tr>
<td><img src="bpf-traces/zoom-10-lcd.png" width="400"><br>10</td>
<td><img src="bpf-traces/zoom-11-lcd.png" width="400"><br>11</td>
<td><img src="bpf-traces/zoom-12-lcd.png" width="400"><br>12</td>
</tr>
<tr>
<td><img src="bpf-traces/zoom-13-lcd.png" width="400"><br>13</td>
<td><img src="bpf-traces/zoom-14-lcd.png" width="400"><br>14</td>
<td><img src="bpf-traces/zoom-15-lcd.png" width="400"><br>15</td>
</tr>
<tr>
<td><img src="bpf-traces/zoom-07p1-normal-lcd.png" width="400"><br>16</td>
<td><img src="bpf-traces/zoom-07p1-att-lcd.png" width="400"><br>17</td>
<td><img src="bpf-traces/zoom-07p1-pre-lcd.png" width="400"><br>18</td>
</tr>
<tr>
<td><img src="bpf-traces/zoom-45-normal-lcd.png" width="400"><br>19</td>
<td><img src="bpf-traces/zoom-45-att-lcd.png" width="400"><br>20</td>
<td><img src="bpf-traces/zoom-45-pre-lcd.png" width="400"><br>21</td>
</tr>
</table>
