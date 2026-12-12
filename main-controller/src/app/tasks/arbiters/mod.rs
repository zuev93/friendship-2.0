pub mod anf;
mod swept;
pub use swept::Swept;
pub mod audio_agc;
pub mod clarifier_mode;
pub mod clarifier_value;
pub mod compression;
pub mod cw_keyer;
pub mod cw_peak;
pub mod cw_peak_width;
pub mod cw_pitch;
pub mod dsp_bandwidth;
pub mod dsp_filter;
pub mod dsp_shift;
pub mod filter;
pub mod frequency;
pub mod if_gain;
pub mod if_gain_mode;
pub mod microphone;
pub mod mode;
pub mod nb_level;
pub mod nr;
pub mod nr_level;
pub mod preselector_mode;
pub mod rf_gain_mode;
pub mod rf_power;
pub mod rx_eq;
pub mod squelch;
pub mod tone;
pub mod transmit_mode;
pub mod tx_eq;
pub mod volume;
pub mod scan;
pub mod vox;

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    extern crate std;
    use std::{fs, path::Path, string::String, vec::Vec};

    use crate::app::types::ClarifierValue;

    fn src(rel: &str) -> String {
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(rel)).unwrap()
    }

    /// Upper-case statics `X` used as `X.receiver()` in `text`.
    fn received_watches(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (at, _) in text.match_indices(".receiver()") {
            let name: String = text[..at]
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    /// `text` contains `send` as a whole name (`MODE.` is not in `AUDIO_AGC_MODE.`).
    fn sends(text: &str, send: &str) -> bool {
        text.match_indices(send).any(|(at, _)| {
            !text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    }

    /// Every value the panel shows that an arbiter owns is published by that
    /// arbiter before its loop. Without it the panel showed its own default
    /// until the first change: PWR read 50 and fell to 0 on the first detent,
    /// the dial read 7.1 MHz and jumped to 14.2 MHz on the first VFO detent.
    #[test]
    fn arbiters_publish_what_the_panel_shows_at_boot() {
        let panel = received_watches(&src("front_panel/tasks/radio_state.rs"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app/tasks/arbiters");
        let mut checked = 0;
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("mod.rs") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            let Some(task) = text.find("pub async fn") else { continue };
            let preamble = &text[task..task + text[task..].find("\n    loop {").unwrap()];
            for name in &panel {
                let send = std::format!("{name}.sender().send(");
                if !sends(&text, &send) {
                    continue;
                }
                checked += 1;
                assert!(
                    sends(preamble, &send) || preamble.contains("publish("),
                    "{} owns {name} but does not publish it before its loop",
                    path.display()
                );
            }
        }
        assert!(checked >= 18, "only {checked} panel values found in arbiters");
    }

    /// RIT/XIT: the hardware offset is the one the legend shows,
    /// `(raw - 500) * 5000 / 500` Hz, and the boot value is 0 Hz.
    #[test]
    fn clarifier_offset_matches_the_legend() {
        let legend = |raw: i16| (raw as i32 - 500) * 5000 / 500;
        for raw in [0, 4, 496, 500, 504, 1000] {
            assert_eq!(ClarifierValue::new(raw).offset_hz(), legend(raw));
        }
        assert_eq!(ClarifierValue::new(ClarifierValue::CENTER).offset_hz(), 0);
    }
}
