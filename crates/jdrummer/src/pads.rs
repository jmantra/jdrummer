//! User pad samples for the Drum Machine Designer.

use std::path::{Path, PathBuf};

use lg_audio::file::AudioFile;
use lg_synth::wav::Audio;

use crate::matcher;

pub fn pads_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    let base = if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support")
    } else if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(xdg)
    } else {
        PathBuf::from(home).join(".local/share")
    };
    Some(base.join("jdrummer/Pads"))
}

/// Copy a user file into the Pads folder so a saved project can find it later.
pub fn install(path: &Path) -> Result<PathBuf, String> {
    if let Some(dir) = pads_dir() {
        if path.starts_with(&dir) {
            return Ok(path.to_path_buf());
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("pad.wav");
        let mut dest = dir.join(name);
        if dest.exists() {
            let stem = dest.file_stem().and_then(|s| s.to_str()).unwrap_or("pad");
            let ext = dest.extension().and_then(|s| s.to_str()).unwrap_or("wav");
            for n in 2..1000 {
                let next = dir.join(format!("{stem}-{n}.{ext}"));
                if !next.exists() {
                    dest = next;
                    break;
                }
            }
        }
        std::fs::copy(path, &dest).map_err(|e| e.to_string())?;
        return Ok(dest);
    }
    Ok(path.to_path_buf())
}

/// File name for a rendered kit pad one-shot.
pub fn kit_hit_name(key: &str, note: u8) -> String {
    let stem: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    format!("kit-{stem}-{note}.wav")
}

pub fn decode(path: &Path) -> Result<Audio, String> {
    if !matcher::is_audio_path(path) {
        return Err("unsupported audio file".into());
    }
    let file = AudioFile::read(path).map_err(|e| e.to_string())?;
    if file.frames() == 0 {
        return Err("audio file is empty".into());
    }
    let channels = file.channels.max(1);
    let data: Vec<Vec<f32>> = (0..channels).map(|c| (0..file.frames()).map(|i| file.at(i, c)).collect()).collect();
    Ok(Audio { rate: file.rate, channels: data, ..Audio::default() })
}
