//! Mixer settings for the 16 multi-out groups, plus the master fader.

/// Channel names, in the same order as the plugin's 16 stereo aux buses.
pub const CHANNEL_NAMES: [&str; 16] = [
    "Kick",
    "Snare",
    "HiHat Closed",
    "HiHat Open",
    "Tom Low",
    "Tom Mid",
    "Tom High",
    "Crash",
    "Ride",
    "Rim",
    "Clap",
    "Tambourine",
    "Cowbell",
    "Perc 1",
    "Perc 2",
    "Perc 3",
];

pub const CHANNEL_COUNT: usize = CHANNEL_NAMES.len();

/// Short labels that fit a compact mixer strip.
pub const CHANNEL_SHORT: [&str; 16] = [
    "Kick", "Snare", "HH Cl", "HH Op", "Tom L", "Tom M", "Tom H", "Crash", "Ride", "Rim", "Clap", "Tamb", "Cow", "Prc1", "Prc2", "Prc3",
];

/// Highest channel and master gain, +6 dB.
pub fn max_gain() -> f32 {
    10f32.powf(6.0 / 20.0)
}

/// One mixer strip. Volume is a linear gain, pan is -1 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerChannel {
    pub volume: f32,
    pub pan: f32,
    pub mute: bool,
}

impl Default for MixerChannel {
    fn default() -> Self {
        MixerChannel { volume: 1.0, pan: 0.0, mute: false }
    }
}

impl MixerChannel {
    pub fn clamped(self) -> Self {
        MixerChannel {
            volume: self.volume.clamp(0.0, max_gain()),
            pan: self.pan.clamp(-1.0, 1.0),
            mute: self.mute,
        }
    }
}

/// The kit mixer. Defaults leave the current sound unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mixer {
    pub channels: [MixerChannel; CHANNEL_COUNT],
    pub master: f32,
}

impl Default for Mixer {
    fn default() -> Self {
        Mixer { channels: [MixerChannel::default(); CHANNEL_COUNT], master: 1.0 }
    }
}

impl Mixer {
    pub fn clamped(mut self) -> Self {
        for ch in &mut self.channels {
            *ch = ch.clamped();
        }
        self.master = self.master.clamp(0.0, max_gain());
        self
    }

    /// One saved line per channel: `mixer0 volume pan mute`.
    pub fn write_lines(&self, line: &mut dyn FnMut(&str, &str)) {
        line("mixer_master", &self.master.to_string());
        for (i, ch) in self.channels.iter().enumerate() {
            line(
                &format!("mixer{i}"),
                &format!("{} {} {}", ch.volume, ch.pan, ch.mute as u8),
            );
        }
    }

    /// Read one mixer line. Returns true when the key belongs to the mixer.
    pub fn read_line(&mut self, key: &str, value: &str) -> bool {
        if key == "mixer_master" {
            self.master = value.parse().unwrap_or(self.master);
            *self = self.clamped();
            return true;
        }
        let Some(rest) = key.strip_prefix("mixer") else { return false };
        let Ok(i) = rest.parse::<usize>() else { return false };
        if i >= CHANNEL_COUNT {
            return true;
        }
        let mut nums = value.split_whitespace();
        let volume = nums.next().and_then(|x| x.parse().ok()).unwrap_or(self.channels[i].volume);
        let pan = nums.next().and_then(|x| x.parse().ok()).unwrap_or(self.channels[i].pan);
        let third = nums.next();
        let fourth = nums.next();
        // Older sessions stored `volume pan compress mute`. Ignore the unused compression value.
        let mute = if let Some(mute) = fourth {
            mute == "1" || mute == "true"
        } else {
            third.map(|x| x == "1" || x == "true").unwrap_or(self.channels[i].mute)
        };
        self.channels[i] = MixerChannel { volume, pan, mute }.clamped();
        true
    }
}
