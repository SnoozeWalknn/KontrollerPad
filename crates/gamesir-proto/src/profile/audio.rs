//! `Fun_Data.audio_module`: five bytes after the motors (prettified 10709-10715).
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Audio {
    /// A flag.
    Enable,
    Volume,
    Mixer,
    MicMute,
    MicSensitivity,
}

impl Audio {
    pub const ALL: [Audio; 5] = [
        Audio::Enable,
        Audio::Volume,
        Audio::Mixer,
        Audio::MicMute,
        Audio::MicSensitivity,
    ];

    pub(super) fn js_key(self) -> &'static str {
        match self {
            Audio::Enable => "audioEnable",
            Audio::Volume => "audioVolume",
            Audio::Mixer => "audioMixer",
            Audio::MicMute => "micMute",
            Audio::MicSensitivity => "micSensitivity",
        }
    }

    pub(super) fn is_flag(self) -> bool {
        self == Audio::Enable
    }
}

pub(super) static RANGES: [Range<usize>; 5] = [36..37, 37..38, 38..39, 39..40, 40..41];
