# Audio panel

Firmware module is enabled. Board is blocked on power.

## Now

- +5 V rail is bad. Waiting on a replacement IC.
- CS4272 does not ACK on I2C. Likely the same power fault. Do not treat it as a codec or address bug until +5 V is in spec.

## After the new IC

1. +5 V at the codec and at the rail, under load. Record the voltage.
2. CS4272 ACK at its I2C address. Then init and a loopback, not before.
