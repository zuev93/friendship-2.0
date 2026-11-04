# HF PA

Schematic: `hardware/pa_schem/`. Code: `hf_amp.rs`, `rf_power_manager.rs`.

Built. Driver AFT05 is burned and has to be replaced. Final BLP5LA and the rest of the board are in and not suspect. Drains have not been powered. Control logic has been run. No Idq, no Pout, no curve.

Numbers below are this board, after the new driver, into a 50 Ω ballast past the LPF. Meter on the load. Coupler written beside it. Gates and rail with a DMM. Envelope on the scope. Harmonics on the tinySA. Blank means not measured.

A gate near 3.3 V, Idq that climbs with no RF, rail under 12.5 V at the set power, or a 2nd worse than about −40 dBc means this module is not done. The −40 dBc bar is the LPF note in [lpf.md](lpf.md).

| Band | Pout W | Coupler W | Rail V | Rail mA | 2nd dBc | Scope |
| --- | --- | --- | --- | --- | --- | --- |
| 3.5 | | | | | | |
| 7.1 | | | | | | |
| 14.2 | | | | | | |
| 21.0 | | | | | | |
| 28.0 | | | | | | |
