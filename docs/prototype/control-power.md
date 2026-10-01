# Control / power

Assembled. Basically working.

## Open

- USB firmware update is not finished. Main path is CLI binary frames and a dual-bank swap. Front-panel update is not done. With `SWAP=1`, full bring-up still dies before USB enumerates (`main-controller/src/main.rs`).
- USB audio not checked. Speakers path is PC to TX. Microphone path is RX to PC.
