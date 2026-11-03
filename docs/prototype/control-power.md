# Control / power

Assembled. Basically working.

## Open

- USB firmware update stages over CLI, then `fwactivate` copies the staged bank over the running bank from RAM and resets. `SWAP_BANK` still hangs USB (`main.rs`). Front-panel update is not done. The copy path is in the source; the running image does not have it until one ST-Link flash.
- USB audio not checked. Speakers path is PC to TX. Microphone path is RX to PC.
