use crate::app::sample_player::{PcmClip, SoundId, SAMPLE_RATE_HZ};

pub static STARTUP: PcmClip = PcmClip {
    bytes: include_bytes!("../../assets/sounds/startup.pcm"),
    rate_hz: SAMPLE_RATE_HZ,
};

pub static SHUTDOWN: PcmClip = PcmClip {
    bytes: include_bytes!("../../assets/sounds/shutdown.pcm"),
    rate_hz: SAMPLE_RATE_HZ,
};

pub static DING: PcmClip = PcmClip {
    bytes: include_bytes!("../../assets/sounds/ding.pcm"),
    rate_hz: SAMPLE_RATE_HZ,
};

pub fn clip(id: SoundId) -> Option<&'static PcmClip> {
    match id {
        SoundId::Startup => Some(&STARTUP),
        SoundId::Shutdown => Some(&SHUTDOWN),
        SoundId::Ding => Some(&DING),
        SoundId::None => None,
    }
}
