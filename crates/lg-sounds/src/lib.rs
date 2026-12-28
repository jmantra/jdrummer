//! Bramble Studio's bundled sampled instruments.
//!
//! This crate holds the SFZ mappings (compiled in), the licences (`LICENSES.md`) and the index:
//! which instrument covers which Logic patch-name keywords and Drum Kit Designer kits. The sample
//! audio is not in git: it ships as a release archive (`fetch.sh`) and is looked up at run time in,
//! in order:
//!
//! 1. `$BRAMBLE_SOUNDS` (set it to `off` to force the synthesized instruments),
//! 2. `<exe dir>/sounds`,
//! 3. `~/.local/share/bramble-studio/sounds` (`$XDG_DATA_HOME/bramble-studio/sounds`),
//! 4. `/usr/share/bramble-studio/sounds`.
//!
//! A directory counts when it holds the `VERSION` file the archive carries. SFZ sample paths are
//! relative to that directory (`samples/<id>/<file>.flac`).

use std::path::{Path, PathBuf};

/// The sample archive this crate's SFZs are written for.
pub const LIBRARY_VERSION: &str = "1";

/// What kind of instrument a sound is (the synthesized engine family it replaces).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Drums,
    Piano,
    Strings,
    StringsPizz,
    Brass,
    Woodwind,
    Saxophone,
    Guitar,
    Bass,
    Mallet,
    Harp,
    Timpani,
}

/// One sampled instrument.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    /// Stable id: the SFZ file name and the sample folder.
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    pub family: Family,
    /// The SFZ mapping (sample paths relative to the library root).
    pub sfz: &'static str,
    /// Words in a Logic patch name that pick this sound within its family (lower case).
    pub keywords: &'static [&'static str],
    /// Drum Kit Designer / Drummer kit names this kit plays (drums only).
    pub kits: &'static [&'static str],
    /// The source library (see LICENSES.md).
    pub source: &'static str,
    /// Voices the Sampler gets for it.
    pub polyphony: u8,
}

macro_rules! sound {
    ($id:literal, $name:literal, $fam:ident, $src:literal, $poly:literal, [$($kw:literal),* $(,)?], [$($kit:literal),* $(,)?]) => {
        Sound {
            id: $id,
            name: $name,
            family: Family::$fam,
            sfz: include_str!(concat!("../sfz/", $id, ".sfz")),
            keywords: &[$($kw),*],
            kits: &[$($kit),*],
            source: $src,
            polyphony: $poly,
        }
    };
}

/// The index. Within a family the first entry is the default.
pub static SOUNDS: &[Sound] = &[
    sound!("drums-modern", "Studio Kit (sampled)", Drums, "DRSKit 2.1", 64,
        ["rock", "pop", "studio", "punk", "indie", "garage", "funk", "heavy"],
        ["Coast", "Walnut", "Iron", "Pier", "Snap", "Canal", "Dusk", "Lab", "North", "Floor", "Bridge", "Motor", "Room"]),
    sound!("drums-vintage", "Vintage Kit (sampled)", Drums, "Virtuosity Drums 0.925", 64,
        ["vintage", "jazz", "soul", "roots"],
        ["Lark", "Cedar", "Harbor", "Jam", "Honey", "Ribbon", "Calle", "Cafe"]),
    sound!("drums-brush", "Brush Kit (sampled)", Drums, "DRSKit 2.1 (whiskers)", 64,
        ["brush", "brushes"],
        ["Ridge", "Velvet"]),
];

/// Every sampled instrument.
pub fn index() -> &'static [Sound] {
    SOUNDS
}

/// The sound with this id.
pub fn find(id: &str) -> Option<&'static Sound> {
    SOUNDS.iter().find(|s| s.id == id)
}

/// The kit that plays a Drum Kit Designer / Drummer kit name ("SoCal", "Bluebird"…), by its
/// exact name, then by words in it (brush → brush kit).
pub fn for_kit(kit_name: &str) -> Option<&'static Sound> {
    let n = kit_name.trim();
    if let Some(s) = SOUNDS
        .iter()
        .find(|s| s.kits.iter().any(|k| k.eq_ignore_ascii_case(n)))
    {
        return Some(s);
    }
    if n.to_lowercase().contains("brush") {
        return find("drums-brush");
    }
    None
}

/// The sound of a family whose keywords best match a (lower-case) patch name; the family's
/// first sound when none match.
pub fn pick(family: Family, low_name: &str) -> Option<&'static Sound> {
    let mut best: Option<(&'static Sound, usize)> = None;
    for s in SOUNDS.iter().filter(|s| s.family == family) {
        // the longest matching keyword wins (so "solo violin" beats "violin")
        let score = s
            .keywords
            .iter()
            .filter(|k| low_name.contains(*k))
            .map(|k| k.len())
            .max()
            .unwrap_or(0);
        match best {
            Some((_, b)) if score <= b => {}
            _ => best = Some((s, score)),
        }
    }
    best.map(|(s, _)| s)
}

fn valid(dir: &Path) -> bool {
    dir.join("VERSION").is_file()
}

fn search() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("BRAMBLE_SOUNDS") {
        let s = v.to_string_lossy();
        if s.is_empty() || s.eq_ignore_ascii_case("off") || s == "0" {
            return None;
        }
        let p = PathBuf::from(&v);
        if valid(&p) {
            return Some(p);
        }
    }
    // (Settings ▸ General ▸ Sound Library ▸ Locate: the place the user moved the library to)
    if let Some(d) = saved_location().filter(|d| valid(d)) {
        return Some(d);
    }
    let mut dirs = Vec::new();
    if let Some(d) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.join("sounds")))
    {
        dirs.push(d);
    }
    if let Some(d) = data_home() {
        dirs.push(d.join("bramble-studio/sounds"));
    }
    #[cfg(unix)]
    dirs.push(PathBuf::from("/usr/share/bramble-studio/sounds"));
    dirs.into_iter().find(|d| valid(d))
}

static ROOT: std::sync::Mutex<Option<Option<&'static Path>>> = std::sync::Mutex::new(None);

/// Where the sample library is installed (searched once per process, again after `locate`).
pub fn root() -> Option<&'static Path> {
    let mut r = ROOT.lock().unwrap_or_else(|e| e.into_inner());
    *r.get_or_insert_with(|| search().map(|p| &*Box::leak(p.into_boxed_path())))
}

/// The file keeping a library location the user chose (Locate…).
pub fn location_file() -> Option<PathBuf> {
    Some(config_home()?.join("bramble-studio/sound-library-location"))
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The per-user data folder: `$XDG_DATA_HOME`, else ~/Library/Application Support (macOS),
/// %LOCALAPPDATA% (Windows), ~/.local/share.
pub fn data_home() -> Option<PathBuf> {
    if let Some(d) = env_dir("XDG_DATA_HOME") {
        return Some(d);
    }
    if cfg!(windows) {
        return env_dir("LOCALAPPDATA").or_else(|| env_dir("USERPROFILE").map(|h| h.join("AppData/Local")));
    }
    let home = env_dir("HOME")?;
    Some(if cfg!(target_os = "macos") { home.join("Library/Application Support") } else { home.join(".local/share") })
}

/// The per-user settings folder: `$XDG_CONFIG_HOME`, else ~/Library/Application Support (macOS),
/// %APPDATA% (Windows), ~/.config.
pub fn config_home() -> Option<PathBuf> {
    if let Some(d) = env_dir("XDG_CONFIG_HOME") {
        return Some(d);
    }
    if cfg!(windows) {
        return env_dir("APPDATA").or_else(|| env_dir("USERPROFILE").map(|h| h.join("AppData/Roaming")));
    }
    let home = env_dir("HOME")?;
    Some(if cfg!(target_os = "macos") { home.join("Library/Application Support") } else { home.join(".config") })
}

fn saved_location() -> Option<PathBuf> {
    let t = std::fs::read_to_string(location_file()?).ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| PathBuf::from(t))
}

/// The library was moved (anywhere: another disk, a network share): use it from `dir` from now
/// on, kept across launches. Err when `dir` holds no Studio library (no VERSION file).
pub fn locate(dir: &Path) -> Result<(), String> {
    if !valid(dir) {
        return Err(format!("“{}” is not a Bramble Studio sound library (no VERSION file)", dir.display()));
    }
    if let Some(f) = location_file() {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::write(&f, dir.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    }
    *ROOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Some(Box::leak(dir.to_path_buf().into_boxed_path())));
    Ok(())
}

/// The default place for the library (~/.local/share/bramble-studio/sounds).
pub fn default_dir() -> Option<PathBuf> {
    Some(data_home()?.join("bramble-studio/sounds"))
}

/// A new, empty library at `dir` (its VERSION file), used from now on (Logic's "create a new
/// empty one in the default location" when the library can't be found).
pub fn create_empty(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if !valid(dir) {
        std::fs::write(dir.join("VERSION"), LIBRARY_VERSION).map_err(|e| e.to_string())?;
    }
    locate(dir)
}

/// Whether the sample library is installed.
pub fn installed() -> bool {
    root().is_some()
}

pub mod manifest;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_is_consistent() {
        let mut ids = std::collections::HashSet::new();
        for s in SOUNDS {
            assert!(ids.insert(s.id), "duplicate id {}", s.id);
            assert!(s.sfz.contains("<region>"), "{} has no regions", s.id);
            for line in s.sfz.lines().filter(|l| l.starts_with("sample=")) {
                assert!(line.starts_with("sample=samples/"), "{}: {line}", s.id);
            }
        }
    }

    #[test]
    fn kits_by_character() {
        assert_eq!(for_kit("Coast").unwrap().id, "drums-modern");
        assert_eq!(for_kit("Lark").unwrap().id, "drums-vintage");
        assert_eq!(for_kit("Ridge").unwrap().id, "drums-brush");
        assert_eq!(for_kit("Velvet").unwrap().id, "drums-brush");
        assert!(for_kit("Door").is_none());
    }
}

#[cfg(test)]
mod locate_tests {
    #[test]
    fn locate_needs_a_library() {
        let d = std::env::temp_dir().join("lg-sounds-not-a-library");
        let _ = std::fs::create_dir_all(&d);
        assert!(super::locate(&d).is_err());
    }
}
