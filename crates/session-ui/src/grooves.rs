//! The Grooves library: MIDI files grouped by genre, converted to the plug-in's 960-tick notes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use lg_players::kit::{family_of_note, Family, KitMap, Piece};
use lg_players::Note;

/// One embedded groove file.
pub struct GrooveFile {
    pub id: &'static str,
    pub genre: &'static str,
    pub name: &'static str,
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/groove_catalog.rs"));

/// One groove in the browser: a built-in file, or a user MIDI in `custom`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrooveEntry {
    pub id: String,
    pub genre: String,
    pub name: String,
}

/// A groove decoded into plug-in ticks.
#[derive(Clone, Debug)]
pub struct Groove {
    pub id: String,
    pub genre: String,
    pub name: String,
    pub signature: (u8, u8),
    pub bars: u32,
    pub notes: Vec<Note>,
}

static EXTRA: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CACHE: Mutex<Option<(Vec<(PathBuf, Option<SystemTime>, u64)>, HashMap<String, PathBuf>, Vec<GrooveEntry>)>> = Mutex::new(None);

#[cfg(test)]
static TEST_ROOTS: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);
#[cfg(test)]
static TEST_USER: Mutex<Option<PathBuf>> = Mutex::new(None);
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn catalog() -> &'static [GrooveFile] {
    GROOVE_FILES
}

/// Built-in grooves, then every readable MIDI in the `custom` folders.
pub fn library() -> Vec<GrooveEntry> {
    #[cfg(not(test))]
    let _ = ensure_user_dir();
    let mut out: Vec<GrooveEntry> = GROOVE_FILES
        .iter()
        .map(|g| GrooveEntry { id: g.id.to_string(), genre: g.genre.to_string(), name: g.name.to_string() })
        .collect();
    out.extend(custom_scan().1);
    out.sort_by(|a, b| a.genre.cmp(&b.genre).then(a.name.cmp(&b.name)));
    out
}

pub fn find(id: &str) -> Option<Groove> {
    if let Some(file) = GROOVE_FILES.iter().find(|g| g.id == id) {
        return decode(file);
    }
    let name = id.strip_prefix("custom/")?;
    let path = custom_scan().0.get(name)?.clone();
    let bytes = std::fs::read(path).ok()?;
    decode_bytes(id, "custom", name, &bytes)
}

pub fn matches(file: &GrooveFile, query: &str) -> bool {
    matches_entry(file.genre, file.name, file.id, query)
}

pub fn matches_entry(genre: &str, name: &str, id: &str, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    genre.to_ascii_lowercase().contains(&q) || name.to_ascii_lowercase().contains(&q) || id.to_ascii_lowercase().contains(&q)
}

fn decode(file: &GrooveFile) -> Option<Groove> {
    decode_bytes(file.id, file.genre, file.name, file.bytes)
}

fn decode_bytes(id: &str, genre: &str, name: &str, bytes: &[u8]) -> Option<Groove> {
    let parsed = parse_midi(bytes)?;
    let scale_num = 960u32;
    let scale_den = parsed.ppq.max(1) as u32;
    let mut notes = Vec::new();
    for n in parsed.notes {
        let pos = n.pos * scale_num / scale_den;
        let len = (n.len * scale_num / scale_den).max(1);
        notes.push(Note { channel: 9, pitch: n.pitch, velocity: n.vel, pos, len, muted: false });
    }
    notes.sort_by_key(|n| (n.pos, n.pitch));
    let bar = lg_players::bar_ticks(parsed.signature).max(1);
    let end = notes.iter().map(|n| n.pos + n.len).max().unwrap_or(bar);
    let bars = end.div_ceil(bar).max(1);
    Some(Groove {
        id: id.to_string(),
        genre: genre.to_string(),
        name: name.to_string(),
        signature: parsed.signature,
        bars,
        notes,
    })
}

fn invalidate_cache() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn push_near(dirs: &mut Vec<PathBuf>, dir: &Path) {
    dirs.push(dir.join("Grooves/custom"));
    dirs.push(dir.join("Contents/Resources/Grooves/custom"));
    dirs.push(dir.join("Resources/Grooves/custom"));
}

/// Remember a plug-in or app path so `Grooves/custom` beside it, or inside a bundle, can be found.
pub fn consider_near(path: &Path) {
    let mut dir = if path.is_dir() { Some(path.to_path_buf()) } else { path.parent().map(Path::to_path_buf) };
    let mut extras = EXTRA.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..6 {
        let Some(d) = dir else { break };
        push_near(&mut extras, &d);
        dir = d.parent().map(Path::to_path_buf);
    }
    extras.sort();
    extras.dedup();
    drop(extras);
    invalidate_cache();
}

fn data_home() -> Option<PathBuf> {
    if cfg!(windows) {
        if let Some(d) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(d));
        }
        return std::env::var_os("USERPROFILE")
            .filter(|v| !v.is_empty())
            .map(|h| PathBuf::from(h).join("AppData/Local"));
    }
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    Some(if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support")
    } else {
        PathBuf::from(home).join(".local/share")
    })
}

/// The folder custom grooves are copied into.
pub fn user_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_USER.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(dir);
    }
    Some(data_home()?.join("jdrummer/Grooves/custom"))
}

/// Create the user custom-groove folder if it is missing.
pub fn ensure_user_dir() -> Option<PathBuf> {
    let dir = user_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn candidate_dirs() -> Vec<PathBuf> {
    #[cfg(test)]
    if let Some(dirs) = TEST_ROOTS.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return dirs;
    }
    let mut dirs = Vec::new();
    dirs.extend(EXTRA.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
    if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        let mut d = Some(exe);
        for _ in 0..6 {
            let Some(cur) = d else { break };
            push_near(&mut dirs, &cur);
            d = cur.parent().map(Path::to_path_buf);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("Grooves/custom"));
        if let Some(parent) = cwd.parent() {
            dirs.push(parent.join("Grooves/custom"));
        }
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Grooves/custom"));
    if let Some(d) = user_dir() {
        dirs.push(d);
    }
    dirs
}

fn folder_stamp(dirs: &[PathBuf]) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
    let mut stamp = Vec::new();
    for dir in dirs {
        let meta = std::fs::metadata(dir).ok();
        let modified = meta.as_ref().and_then(|m| m.modified().ok());
        let mut count = 0u64;
        stamp.push((dir.clone(), modified, 0));
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            files.sort();
            for path in files {
                if midi_stem(&path).is_none() {
                    continue;
                }
                count += 1;
                let modified = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok());
                stamp.push((path, modified, 0));
            }
        }
        if let Some(last) = stamp.iter_mut().rev().find(|(p, _, _)| p == dir) {
            last.2 = count;
        }
    }
    stamp
}

fn midi_stem(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("mid") {
        return None;
    }
    path.file_stem()?.to_str().map(str::to_string)
}

fn custom_scan() -> (HashMap<String, PathBuf>, Vec<GrooveEntry>) {
    let mut dirs = Vec::new();
    for dir in candidate_dirs() {
        if dir.is_dir() && !dirs.iter().any(|d| d == &dir) {
            dirs.push(dir);
        }
    }
    // User files win when the same name is also in a nearby folder.
    if let Some(user) = user_dir() {
        if let Some(i) = dirs.iter().position(|d| d == &user) {
            let user = dirs.remove(i);
            dirs.push(user);
        }
    }
    let stamp = folder_stamp(&dirs);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((old, files, entries)) = cache.as_ref() {
        if old == &stamp {
            return (files.clone(), entries.clone());
        }
    }
    let mut files = HashMap::new();
    for dir in &dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = midi_stem(&path) else { continue };
            let Ok(bytes) = std::fs::read(&path) else { continue };
            if decode_bytes(&format!("custom/{name}"), "custom", &name, &bytes).is_none() {
                continue;
            }
            files.insert(name, path);
        }
    }
    let mut list: Vec<GrooveEntry> = files
        .keys()
        .map(|name| GrooveEntry { id: format!("custom/{name}"), genre: "custom".into(), name: name.clone() })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    *cache = Some((stamp, files.clone(), list.clone()));
    (files, list)
}

/// Copy a `.mid` into the user custom folder and return its groove id.
pub fn install(src: &Path) -> Option<String> {
    let name = midi_stem(src)?;
    let bytes = std::fs::read(src).ok()?;
    decode_bytes(&format!("custom/{name}"), "custom", &name, &bytes)?;
    let dir = ensure_user_dir()?;
    let dest = dir.join(format!("{name}.mid"));
    if src != dest {
        std::fs::copy(src, &dest).ok()?;
    }
    invalidate_cache();
    find(&format!("custom/{name}")).map(|g| g.id)
}

#[cfg(test)]
pub fn set_test_dirs(roots: Option<Vec<PathBuf>>, user: Option<PathBuf>) {
    *TEST_ROOTS.lock().unwrap_or_else(|e| e.into_inner()) = roots;
    *TEST_USER.lock().unwrap_or_else(|e| e.into_inner()) = user;
    invalidate_cache();
}

/// Repeat or trim `notes` so the phrase lasts `bars` bars of `signature`.
pub fn fit_bars(notes: &[Note], signature: (u8, u8), source_bars: u32, bars: u32) -> Vec<Note> {
    let bar = lg_players::bar_ticks(signature).max(1);
    let source_len = source_bars.max(1) * bar;
    let want = bars.max(1) * bar;
    let mut out = Vec::new();
    let mut offset = 0u32;
    while offset < want {
        for n in notes {
            let pos = n.pos + offset;
            if pos >= want {
                continue;
            }
            let mut note = *n;
            note.pos = pos;
            note.len = note.len.min(want - pos).max(1);
            out.push(note);
        }
        offset += source_len;
        if source_len == 0 {
            break;
        }
    }
    out
}

/// True when a percussion pitch is one the acoustic and synth kits can voice.
pub fn playable_perc_pitch(pitch: u8) -> bool {
    matches!(pitch, 39 | 54 | 56 | 60..=82)
}

/// Map a General MIDI drum note onto the kit that is playing.
pub fn map_pitch(pitch: u8, kit: KitMap) -> u8 {
    let pitch = playable_pitch(pitch);
    if kit == KitMap::DrumKitDesigner {
        return pitch;
    }
    let piece = gm_piece(pitch);
    kit.note(piece)
}

fn playable_pitch(pitch: u8) -> u8 {
    let family = if pitch == 39 { Family::Percussion } else { family_of_note(pitch) };
    if family == Family::Percussion && !playable_perc_pitch(pitch) {
        70
    } else {
        pitch
    }
}

fn gm_piece(pitch: u8) -> Piece {
    match pitch {
        35 | 36 => Piece::Kick,
        37 => Piece::SideStick,
        38 => Piece::Snare,
        39 => Piece::Clap,
        40 => Piece::SnareRim,
        41 => Piece::TomFloor,
        42 => Piece::HatClosed,
        43 => Piece::TomLow,
        44 => Piece::HatPedal,
        45 => Piece::TomMid,
        46 => Piece::HatOpen,
        47 | 48 => Piece::TomHigh,
        49 | 57 => Piece::Crash,
        51 | 59 => Piece::Ride,
        52 => Piece::China,
        53 => Piece::RideBell,
        54 => Piece::Tambourine,
        55 => Piece::Splash,
        56 => Piece::Cowbell,
        60 | 61 => Piece::Bongo,
        62 | 63 | 64 => Piece::Conga,
        65 | 66 => Piece::Timbale,
        69 => Piece::Cabasa,
        70 | 82 => Piece::Shaker,
        75 | 76 | 77 => Piece::Woodblock,
        80 | 81 => Piece::Triangle,
        other => match family_of_note(other) {
            Family::Kick => Piece::Kick,
            Family::Snare => Piece::Snare,
            Family::HiHat => Piece::HatClosed,
            Family::Tom => Piece::TomMid,
            Family::Cymbal => Piece::Crash,
            Family::Percussion => Piece::Shaker,
        },
    }
}

struct Parsed {
    ppq: u16,
    signature: (u8, u8),
    notes: Vec<RawNote>,
}

struct RawNote {
    pos: u32,
    len: u32,
    pitch: u8,
    vel: u8,
}

fn parse_midi(bytes: &[u8]) -> Option<Parsed> {
    if bytes.len() < 14 || &bytes[..4] != b"MThd" {
        return None;
    }
    let tracks = u16::from_be_bytes(bytes[10..12].try_into().ok()?);
    let ppq = u16::from_be_bytes(bytes[12..14].try_into().ok()?);
    if ppq == 0 || ppq & 0x8000 != 0 {
        return None;
    }
    let mut i = 14usize;
    let mut signature = (4u8, 4u8);
    let mut ons: Vec<(u32, u8, u8)> = Vec::new();
    let mut offs: Vec<(u32, u8)> = Vec::new();
    for _ in 0..tracks {
        if i + 8 > bytes.len() || &bytes[i..i + 4] != b"MTrk" {
            return None;
        }
        let len = u32::from_be_bytes(bytes[i + 4..i + 8].try_into().ok()?) as usize;
        i += 8;
        let end = (i + len).min(bytes.len());
        let mut tick = 0u32;
        let mut running = 0u8;
        while i < end {
            let (delta, n) = read_vlq(&bytes[i..end]);
            i += n;
            tick = tick.saturating_add(delta);
            if i >= end {
                break;
            }
            let mut status = bytes[i];
            if status < 0x80 {
                status = running;
            } else {
                i += 1;
                if status < 0xf0 {
                    running = status;
                }
            }
            if status >= 0xf0 {
                running = 0;
            }
            if status == 0xff {
                if i >= end {
                    break;
                }
                let meta = bytes[i];
                i += 1;
                let (mlen, n) = read_vlq(&bytes[i..end]);
                i += n;
                let mlen = mlen as usize;
                if meta == 0x58 && mlen >= 2 && i + 1 < end {
                    signature = (bytes[i].max(1), 1u8 << bytes[i + 1].min(7));
                }
                i += mlen;
                continue;
            }
            if status == 0xf0 || status == 0xf7 {
                let (mlen, n) = read_vlq(&bytes[i..end]);
                i += n + mlen as usize;
                continue;
            }
            let kind = status & 0xf0;
            if kind == 0x80 || kind == 0x90 || kind == 0xa0 || kind == 0xb0 || kind == 0xe0 {
                if i + 1 >= end {
                    break;
                }
                let a = bytes[i];
                let b = bytes[i + 1];
                i += 2;
                if kind == 0x90 && b > 0 {
                    ons.push((tick, a, b));
                } else if kind == 0x80 || (kind == 0x90 && b == 0) {
                    offs.push((tick, a));
                }
            } else if kind == 0xc0 || kind == 0xd0 {
                i += 1;
            } else {
                break;
            }
        }
        i = end;
    }
    offs.sort_unstable();
    let mut used = vec![false; offs.len()];
    let mut notes = Vec::new();
    for (pos, pitch, vel) in ons {
        let mut len = (ppq as u32 / 4).max(1);
        if let Some((i, (t, _))) = offs.iter().enumerate().find(|(i, (t, p))| !used[*i] && *p == pitch && *t > pos) {
            used[i] = true;
            len = (t - pos).max(1);
        }
        notes.push(RawNote { pos, len, pitch, vel });
    }
    Some(Parsed { ppq, signature, notes })
}

/// Apply the drummer controls to a loaded groove. The MIDI notes are the source; the controls
/// thin, mute, time and scale those notes. Fills use the same schedule and fill writer as a
/// generated phrase.
pub fn shape(notes: &[Note], params: &lg_players::drummer::DrummerParams, signature: (u8, u8), length: u32, kit: KitMap) -> Vec<Note> {
    use lg_players::drummer::{kit_level_keep_mask, phrase_fills, SnareMode, SwingType, TempoFeel};
    use lg_players::{beats_of, Rng};

    let bar = lg_players::bar_ticks(signature).max(1);
    let (_, beat_t) = beats_of(signature);
    let beat_t = beat_t.max(1);
    let complexity = params.complexity.clamp(0.0, 1.0);
    let intensity = params.intensity.clamp(0.0, 1.0);
    let ghost = params.ghost_notes.clamp(0.0, 1.0);
    let hihat = params.hihat.clamp(0.0, 1.0);
    let humanize = params.humanize.clamp(0.0, 1.0);
    let swing = params.swing.clamp(0.0, 1.0);
    let feel = params.feel.clamp(-1.0, 1.0);
    let dynamics = params.dynamics.max(0.0);
    let phrase_variation = params.phrase_variation.clamp(0.0, 1.0);
    let time_scale = match params.tempo {
        TempoFeel::Half => 2.0,
        TempoFeel::Double => 0.5,
        _ => 1.0,
    };
    let mut drop = Rng::derive(params.seed, 11);
    let mut hr = Rng::derive(params.seed, 2);
    let tsd = if humanize <= 0.0 { 0.0 } else { 3.0 + 28.0 * humanize };
    let vsd = 1.5 + 6.0 * humanize;
    let feel_off = -(feel * if feel < 0.0 { 42.0 } else { 32.0 });
    let bars = length.div_ceil(bar).max(1);
    let fills = phrase_fills(params, signature, bars);
    let mut out = Vec::new();
    let groove_family = |pitch: u8| {
        if pitch == 39 {
            Family::Percussion
        } else {
            family_of_note(pitch)
        }
    };
    let group_of = |pitch: u8| {
        if matches!(pitch, 49 | 52 | 55 | 57) {
            4u8
        } else {
            match groove_family(pitch) {
                Family::Kick | Family::Snare => 0,
                Family::HiHat | Family::Cymbal => 1,
                Family::Percussion => 2,
                Family::Tom => 3,
            }
        }
    };
    let level_of = |group: u8| match group {
        0 => params.kick_snare.level,
        1 => params.cymbals.level,
        2 => params.percussion.level,
        3 => params.toms_level,
        _ => params.crashes_level,
    };
    let mut survivors = Vec::new();
    for n in notes {
        let family = groove_family(n.pitch);
        if !params.kick_snare.on() && matches!(family, Family::Kick | Family::Snare) {
            continue;
        }
        if !params.cymbals.on() && matches!(family, Family::HiHat | Family::Cymbal) {
            continue;
        }
        if !params.percussion.on() && family == Family::Percussion {
            continue;
        }
        if !params.toms_level.on() && family == Family::Tom {
            continue;
        }
        if !params.crashes_level.on() && matches!(n.pitch, 49 | 52 | 55 | 57) {
            continue;
        }

        let on_beat = n.pos % beat_t < 8;
        let vel_floor = ((1.0 - complexity) * 36.0).round() as u8;
        if n.velocity < vel_floor {
            continue;
        }
        if !on_beat && drop.chance((1.0 - complexity) * 0.55) {
            continue;
        }
        if on_beat && complexity < 0.2 && n.pos % bar >= 8 && drop.chance((0.2 - complexity) * 1.6) {
            continue;
        }
        if n.velocity < 40 && ghost < 0.04 {
            continue;
        }
        survivors.push(*n);
    }

    if params.percussion.on() && !survivors.iter().any(|n| groove_family(n.pitch) == Family::Percussion) {
        survivors.extend(lg_players::drummer::groove_percussion(params, signature, length));
        survivors.sort_by_key(|n| (n.pos, n.pitch));
    }

    if phrase_variation > 0.0 {
        let mut vr = Rng::derive(params.seed, 0xE1E);
        let bars = length.div_ceil(bar).max(1);
        let mut drop_var = vec![false; survivors.len()];
        for b in 1..bars {
            if !vr.chance(phrase_variation * 0.6) {
                continue;
            }
            let t0 = b * bar;
            let mut idx: Vec<usize> = survivors
                .iter()
                .enumerate()
                .filter(|(i, n)| !drop_var[*i] && n.pos > t0 && n.pos < t0 + bar && n.pos % beat_t >= 8)
                .map(|(i, _)| i)
                .collect();
            if idx.is_empty() {
                idx = survivors
                    .iter()
                    .enumerate()
                    .filter(|(i, n)| !drop_var[*i] && n.pos >= t0 && n.pos < t0 + bar)
                    .map(|(i, _)| i)
                    .collect();
            }
            if idx.is_empty() {
                continue;
            }
            let i = idx[vr.below(idx.len() as u32) as usize];
            if vr.chance(0.5) {
                survivors[i].pos = (survivors[i].pos + 240).min(t0 + bar - 1).min(length.saturating_sub(1));
            } else {
                drop_var[i] = true;
            }
        }
        let mut kept = Vec::with_capacity(survivors.len());
        for (i, n) in survivors.into_iter().enumerate() {
            if !drop_var[i] {
                kept.push(n);
            }
        }
        survivors = kept;
    }

    let mut generated = vec![false; survivors.len()];
    let mut kept = Vec::with_capacity(survivors.len());
    let mut kept_generated = Vec::with_capacity(survivors.len());
    for (n, generated_fill) in survivors.into_iter().zip(generated) {
        let bar_i = (n.pos / bar) as usize;
        if let Some(cut) = fills.cut.get(bar_i).copied().flatten() {
            let t0 = bar_i as u32 * bar;
            let kick_downbeat = groove_family(n.pitch) == Family::Kick && n.pos < t0 + 8;
            if n.pos >= t0 + cut && !kick_downbeat {
                continue;
            }
        }
        kept.push(n);
        kept_generated.push(generated_fill);
    }
    survivors = kept;
    generated = kept_generated;
    for n in &fills.notes {
        if n.pos >= length {
            continue;
        }
        let family = groove_family(n.pitch);
        if !params.kick_snare.on() && matches!(family, Family::Kick | Family::Snare) {
            continue;
        }
        if !params.cymbals.on() && matches!(family, Family::HiHat | Family::Cymbal) {
            continue;
        }
        if !params.toms_level.on() && family == Family::Tom {
            continue;
        }
        if !params.crashes_level.on() && matches!(n.pitch, 49 | 52 | 55 | 57) {
            continue;
        }
        survivors.push(*n);
        generated.push(true);
    }

    let mut keep_level = vec![true; survivors.len()];
    for group in 0..5u8 {
        let idxs: Vec<usize> = survivors.iter().enumerate().filter(|(_, n)| group_of(n.pitch) == group).map(|(i, _)| i).collect();
        let spec: Vec<(f32, bool, u32)> = idxs.iter().map(|&i| (survivors[i].velocity as f32, survivors[i].pos % beat_t >= 8, survivors[i].pos)).collect();
        let mask = kit_level_keep_mask(level_of(group), &spec);
        for (k, &i) in idxs.iter().enumerate() {
            keep_level[i] = mask[k];
        }
    }

    for (i, n) in survivors.iter().enumerate() {
        if !keep_level[i] {
            continue;
        }
        let n = *n;
        let generated_fill = generated[i];
        let family = groove_family(n.pitch);
        let crash = matches!(n.pitch, 49 | 52 | 55 | 57);
        let level = if crash {
            params.crashes_level
        } else {
            match family {
                Family::Kick | Family::Snare => params.kick_snare.level,
                Family::HiHat | Family::Cymbal => params.cymbals.level,
                Family::Tom => params.toms_level,
                Family::Percussion => params.percussion.level,
            }
        };

        let mut pitch = n.pitch;
        if matches!(pitch, 38 | 40) {
            pitch = match params.snare {
                SnareMode::SideStick => 37,
                SnareMode::Rimshot => 40,
                SnareMode::Snare => 38,
                SnareMode::Automatic => pitch,
            };
        }
        if family == Family::HiHat {
            if hihat >= 0.7 && pitch == 42 {
                pitch = 46;
            } else if hihat <= 0.2 && pitch == 46 {
                pitch = 42;
            }
        }
        pitch = match (family, pitch) {
            (Family::Tom, t) => match params.toms {
                1 => {
                    if matches!(t, 41 | 43) {
                        47
                    } else {
                        t
                    }
                }
                2 => {
                    if matches!(t, 47 | 48) {
                        43
                    } else {
                        t
                    }
                }
                3 => 41,
                _ => t,
            },
            (_, 49 | 52 | 55 | 57) => match params.cymbal_choice {
                1 => 49,
                2 => {
                    if pitch == 57 {
                        55
                    } else {
                        49
                    }
                }
                3 => 52,
                4 => 53,
                _ => pitch,
            },
            (Family::Percussion, _) => match params.perc_choice {
                1 => 54,
                2 => 70,
                3 => 56,
                _ => pitch,
            },
            _ => pitch,
        };

        let mut vel = n.velocity as f32;
        vel *= level.gain();
        if !generated_fill {
            vel *= 0.25 + 0.75 * intensity;
            if n.velocity < 40 {
                vel *= (ghost / 0.22).clamp(0.0, 2.0);
            }
            if family == Family::HiHat {
                vel *= 0.45 + 0.55 * hihat;
            }
        }
        let mean = 80.0;
        vel = mean + (vel - mean) * dynamics + hr.normal() * vsd;
        if n.velocity < 40 {
            vel = vel.min(39.0);
        }

        let mut pos = n.pos as f32 * time_scale;
        let rel = pos as u32;
        let in_beat = (rel % bar) % beat_t;
        match params.swing_type {
            SwingType::Eighths if in_beat.abs_diff(beat_t / 2) < 12 => pos += swing * beat_t as f32 / 6.0,
            SwingType::Sixteenths if (in_beat / 240) % 2 == 1 && in_beat % 240 < 12 => pos += swing * 80.0,
            _ => {}
        }
        pos += feel_off + hr.normal() * tsd;
        let pos = (pos.round() as i64).clamp(0, length.saturating_sub(1) as i64) as u32;
        let len = ((n.len as f32 * time_scale).round() as u32).max(1).min(length.saturating_sub(pos).max(1));
        out.push(Note {
            channel: 9,
            pitch: map_pitch(pitch, kit),
            velocity: lg_players::vel(vel),
            pos,
            len,
            muted: false,
        });
    }
    out.sort_by_key(|n| (n.pos, n.pitch));
    out
}

fn read_vlq(bytes: &[u8]) -> (u32, usize) {
    let mut v = 0u32;
    for (i, b) in bytes.iter().enumerate() {
        v = (v << 7) | (b & 0x7f) as u32;
        if b & 0x80 == 0 {
            return (v, i + 1);
        }
    }
    (v, bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_embeds_every_groove() {
        assert_eq!(catalog().len(), 1005);
        assert!(catalog().iter().any(|g| g.id == "rockballad/rockballad_01"));
        assert!(catalog().iter().any(|g| g.id == "broadwaywaltz/broadwaywaltz_04"));
    }

    #[test]
    fn four_four_and_waltz_convert_to_plugin_ticks() {
        let four = find("rockballad/rockballad_01").expect("4/4 groove");
        assert_eq!(four.signature, (4, 4));
        assert_eq!(four.bars, 8);
        assert!(!four.notes.is_empty());
        assert!(four.notes.iter().all(|n| n.pos < 8 * 3840));
        assert!(four.notes.iter().any(|n| n.pos % 5 == 0));

        let waltz = find("broadwaywaltz/broadwaywaltz_04").expect("waltz groove");
        assert_eq!(waltz.signature, (3, 4));
        assert_eq!(waltz.bars, 8);
        assert!(!waltz.notes.is_empty());
        assert!(waltz.notes.iter().all(|n| n.pos < 8 * 2880));

        let six = find("68swing/68swing_02").expect("6/8 groove");
        assert_eq!(six.signature, (6, 8));
        assert_eq!(six.bars, 8);
        assert!(!six.notes.is_empty());
        assert!(six.notes.iter().all(|n| n.pos < 8 * 2880));
    }

    #[test]
    fn every_embedded_groove_decodes() {
        for file in catalog() {
            let groove = find(file.id).unwrap_or_else(|| panic!("unreadable {}", file.id));
            assert!(!groove.notes.is_empty(), "{}", file.id);
            assert!(matches!(groove.signature, (3, 4) | (4, 4) | (5, 4) | (6, 8)), "{} {:?}", file.id, groove.signature);
        }
    }

    #[test]
    fn kit_levels_shape_groove_families() {
        use lg_players::drummer::{DrummerParams, KitLevel, KitSection};
        use lg_players::kit::{family_of_note, Family, KitMap};

        let groove = find("rockballad/rockballad_01").expect("groove");
        let high = DrummerParams { fills: 0.0, ..DrummerParams::default() };
        let shaped = |p: &DrummerParams| shape(&groove.notes, p, groove.signature, groove.bars * 3840, KitMap::DrumKitDesigner);
        let count = |notes: &[Note], fam: Family| notes.iter().filter(|n| family_of_note(n.pitch) == fam).count();
        let mean = |notes: &[Note], fam: Family| {
            let hits: Vec<_> = notes.iter().filter(|n| family_of_note(n.pitch) == fam).collect();
            hits.iter().map(|n| n.velocity as u32).sum::<u32>() as f32 / hits.len().max(1) as f32
        };

        let full = shaped(&high);
        assert!(count(&full, Family::Kick) > 0);
        assert!(count(&full, Family::Tom) > 0 || count(&groove.notes, Family::Tom) == 0);

        let kick_off = DrummerParams { kick_snare: KitSection::OFF, ..high.clone() };
        let muted = shaped(&kick_off);
        assert_eq!(count(&muted, Family::Kick), 0);
        assert_eq!(count(&muted, Family::Snare), 0);

        let kick_low = DrummerParams { kick_snare: KitSection { level: KitLevel::Low, variation: 0 }, ..high.clone() };
        let low = shaped(&kick_low);
        assert!(count(&low, Family::Kick) > 0);
        assert!(
            count(&low, Family::Kick) < count(&full, Family::Kick) || mean(&low, Family::Kick) < mean(&full, Family::Kick) - 4.0,
            "Low kick {} / {:.1} vs High {} / {:.1}",
            count(&low, Family::Kick),
            mean(&low, Family::Kick),
            count(&full, Family::Kick),
            mean(&full, Family::Kick)
        );

        let perc_off = DrummerParams { percussion: KitSection::OFF, ..high.clone() };
        let no_perc = shaped(&perc_off);
        assert_eq!(count(&no_perc, Family::Percussion), 0);
        if count(&full, Family::Tom) > 0 {
            assert!(count(&no_perc, Family::Tom) > 0, "Percussion Off leaves toms");
        }

        let toms_off = DrummerParams { toms_level: KitLevel::Off, ..high };
        assert_eq!(count(&shaped(&toms_off), Family::Tom), 0);
    }

    fn groove_family(pitch: u8) -> Family {
        if pitch == 39 {
            Family::Percussion
        } else {
            family_of_note(pitch)
        }
    }

    fn crash_pitch(pitch: u8) -> bool {
        matches!(pitch, 49 | 52 | 55 | 57)
    }

    #[test]
    fn kit_level_sliders_thin_groove_groups() {
        use lg_players::drummer::{DrummerParams, KitLevel, KitSection};
        use lg_players::kit::{Family, KitMap};

        let high = DrummerParams {
            percussion: KitSection::AUTO,
            fills: 0.0,
            ..DrummerParams::default()
        };
        let count = |notes: &[Note], pred: &dyn Fn(u8) -> bool| notes.iter().filter(|n| pred(n.pitch)).count();
        let mean = |notes: &[Note], pred: &dyn Fn(u8) -> bool| {
            let hits: Vec<_> = notes.iter().filter(|n| pred(n.pitch)).collect();
            hits.iter().map(|n| n.velocity as u32).sum::<u32>() as f32 / hits.len().max(1) as f32
        };
        let groups: [(&str, &dyn Fn(u8) -> bool); 5] = [
            ("kick", &|p| matches!(groove_family(p), Family::Kick | Family::Snare)),
            ("cymbals", &|p| groove_family(p) == Family::HiHat || matches!(p, 51 | 53 | 59)),
            ("percussion", &|p| groove_family(p) == Family::Percussion),
            ("toms", &|p| groove_family(p) == Family::Tom),
            ("crashes", &|p| crash_pitch(p)),
        ];

        for (group, pred) in groups {
            let groove = catalog()
                .iter()
                .filter_map(|file| {
                    let g = find(file.id)?;
                    let n = g.notes.iter().filter(|note| pred(note.pitch)).count();
                    (n >= 3).then_some((n, g))
                })
                .max_by_key(|(n, _)| *n)
                .map(|(_, g)| g);
            let Some(groove) = groove else {
                assert_eq!(group, "toms", "groove with enough {group} hits");
                continue;
            };
            let shaped = |p: &DrummerParams| shape(&groove.notes, p, groove.signature, groove.bars * lg_players::bar_ticks(groove.signature), KitMap::DrumKitDesigner);
            let with_level = |level: KitLevel| {
                let mut p = high.clone();
                match group {
                    "kick" => p.kick_snare.level = level,
                    "cymbals" => p.cymbals.level = level,
                    "percussion" => p.percussion.level = level,
                    "toms" => p.toms_level = level,
                    _ => p.crashes_level = level,
                }
                p
            };
            let high_notes = shaped(&with_level(KitLevel::High));
            let medium_notes = shaped(&with_level(KitLevel::Medium));
            let low_notes = shaped(&with_level(KitLevel::Low));
            let off_notes = shaped(&with_level(KitLevel::Off));
            let high_n = count(&high_notes, pred);
            let medium_n = count(&medium_notes, pred);
            let low_n = count(&low_notes, pred);
            assert!(high_n > 0, "{group} High has hits in {}", groove.id);
            assert_eq!(count(&off_notes, pred), 0, "{group} Off");
            assert!(low_n > 0, "{group} Low still plays");
            assert!(low_n < medium_n, "{group} Low {low_n} < Medium {medium_n} in {}", groove.id);
            assert!(medium_n < high_n, "{group} Medium {medium_n} < High {high_n} in {}", groove.id);
            assert!(mean(&low_notes, pred) < mean(&medium_notes, pred), "{group} Low quieter than Medium");
            assert!(mean(&medium_notes, pred) < mean(&high_notes, pred), "{group} Medium quieter than High");
        }
    }

    fn shaped_groove(groove: &Groove, params: &lg_players::drummer::DrummerParams) -> Vec<Note> {
        let length = groove.bars * lg_players::bar_ticks(groove.signature);
        shape(&groove.notes, params, groove.signature, length, KitMap::DrumKitDesigner)
    }

    fn is_perc_pitch(pitch: u8) -> bool {
        groove_family(pitch) == Family::Percussion
    }

    fn high_perc() -> lg_players::drummer::DrummerParams {
        use lg_players::drummer::{DrummerParams, KitSection};
        DrummerParams { percussion: KitSection::AUTO, phrase_variation: 0.0, humanize: 0.0, fills: 0.0, ..DrummerParams::default() }
    }

    #[test]
    fn unplayable_percussion_maps_to_shaker() {
        assert_eq!(map_pitch(28, KitMap::DrumKitDesigner), 70);
        assert_eq!(map_pitch(110, KitMap::DrumKitDesigner), 70);
        assert_eq!(map_pitch(82, KitMap::DrumKitDesigner), 82);
        assert_eq!(map_pitch(39, KitMap::DrumKitDesigner), 39);
        assert_eq!(map_pitch(70, KitMap::DrumKitDesigner), 70);
        assert!(playable_perc_pitch(map_pitch(110, KitMap::DrumMachineDesigner)));
    }

    #[test]
    fn catalog_percussion_slider_plays_every_groove() {
        use lg_players::drummer::{KitLevel, KitSection};

        let mut base = high_perc();
        base.complexity = 1.0;
        for file in catalog() {
            let groove = find(file.id).unwrap_or_else(|| panic!("unreadable {}", file.id));
            let with = |level: KitLevel| {
                let mut p = base.clone();
                p.percussion = KitSection { level, variation: 0 };
                shaped_groove(&groove, &p)
            };
            let high = with(KitLevel::High);
            let medium = with(KitLevel::Medium);
            let low = with(KitLevel::Low);
            let off = with(KitLevel::Off);
            let count = |notes: &[Note]| notes.iter().filter(|n| is_perc_pitch(n.pitch)).count();
            let mean = |notes: &[Note]| {
                let hits: Vec<_> = notes.iter().filter(|n| is_perc_pitch(n.pitch)).collect();
                hits.iter().map(|n| n.velocity as u32).sum::<u32>() as f32 / hits.len().max(1) as f32
            };
            assert_eq!(count(&off), 0, "{} Percussion Off", groove.id);
            let high_n = count(&high);
            let medium_n = count(&medium);
            let low_n = count(&low);
            assert!(high_n > 0, "{} Percussion High has hits", groove.id);
            assert!(low_n > 0, "{} Percussion Low still plays", groove.id);
            assert!(
                low_n < medium_n || mean(&low) < mean(&medium) - 1.0,
                "{} Low {low_n}/{:.1} vs Medium {medium_n}/{:.1}",
                groove.id,
                mean(&low),
                mean(&medium)
            );
            assert!(
                medium_n < high_n || mean(&medium) < mean(&high) - 1.0,
                "{} Medium {medium_n}/{:.1} vs High {high_n}/{:.1}",
                groove.id,
                mean(&medium),
                mean(&high)
            );
            assert!(
                high.iter().filter(|n| is_perc_pitch(n.pitch)).all(|n| playable_perc_pitch(n.pitch)),
                "{} unplayable percussion pitch",
                groove.id
            );
            let mid = groove.bars * lg_players::bar_ticks(groove.signature) / 2;
            let high_first = high.iter().any(|n| is_perc_pitch(n.pitch) && n.pos < mid);
            let high_second = high.iter().any(|n| is_perc_pitch(n.pitch) && n.pos >= mid);
            if low_n >= 2 && high_first && high_second {
                assert!(low.iter().any(|n| is_perc_pitch(n.pitch) && n.pos < mid), "{} Low percussion first half", groove.id);
                assert!(low.iter().any(|n| is_perc_pitch(n.pitch) && n.pos >= mid), "{} Low percussion second half", groove.id);
            }
        }
    }

    #[test]
    fn catalog_kit_sliders_mute_and_thin() {
        use lg_players::drummer::{KitLevel, KitSection};

        let base = lg_players::drummer::DrummerParams { percussion: KitSection::AUTO, complexity: 1.0, phrase_variation: 0.0, humanize: 0.0, fills: 0.0, ..lg_players::drummer::DrummerParams::default() };
        let groups: [(&str, &dyn Fn(u8) -> bool, &dyn Fn(u8) -> bool); 5] = [
            ("kick", &|p| matches!(groove_family(p), Family::Kick | Family::Snare), &|p| matches!(groove_family(p), Family::Kick | Family::Snare)),
            ("cymbals", &|p| matches!(groove_family(p), Family::HiHat | Family::Cymbal), &|p| groove_family(p) == Family::HiHat || matches!(p, 51 | 53 | 59)),
            ("percussion", &|p| groove_family(p) == Family::Percussion, &|p| groove_family(p) == Family::Percussion),
            ("toms", &|p| groove_family(p) == Family::Tom, &|p| groove_family(p) == Family::Tom),
            ("crashes", &|p| crash_pitch(p), &|p| crash_pitch(p)),
        ];
        for file in catalog() {
            let groove = find(file.id).unwrap_or_else(|| panic!("unreadable {}", file.id));
            for (group, mute_pred, thin_pred) in groups {
                let source_n = groove.notes.iter().filter(|n| thin_pred(n.pitch)).count();
                let with = |level: KitLevel| {
                    let mut p = base.clone();
                    match group {
                        "kick" => p.kick_snare.level = level,
                        "cymbals" => p.cymbals.level = level,
                        "percussion" => p.percussion.level = level,
                        "toms" => p.toms_level = level,
                        _ => p.crashes_level = level,
                    }
                    shaped_groove(&groove, &p)
                };
                let high = with(KitLevel::High);
                let off = with(KitLevel::Off);
                let high_n = high.iter().filter(|n| thin_pred(n.pitch)).count();
                assert_eq!(off.iter().filter(|n| mute_pred(n.pitch)).count(), 0, "{} {group} Off", groove.id);
                if group == "toms" {
                    continue;
                }
                if group == "percussion" {
                    assert!(high_n > 0, "{} percussion High", groove.id);
                } else if groove.notes.iter().any(|n| mute_pred(n.pitch)) {
                    assert!(high.iter().any(|n| mute_pred(n.pitch)), "{} {group} High keeps hits", groove.id);
                }
                if source_n >= 3 || (group == "percussion" && high_n >= 3) {
                    let medium_n = with(KitLevel::Medium).iter().filter(|n| thin_pred(n.pitch)).count();
                    let low_n = with(KitLevel::Low).iter().filter(|n| thin_pred(n.pitch)).count();
                    assert!(low_n > 0, "{} {group} Low still plays", groove.id);
                    assert!(low_n <= medium_n, "{} {group} Low {low_n} <= Medium {medium_n}", groove.id);
                    assert!(medium_n <= high_n, "{} {group} Medium {medium_n} <= High {high_n}", groove.id);
                    assert!(low_n < high_n, "{} {group} Low {low_n} < High {high_n}", groove.id);
                }
            }
        }
    }

    fn notes_differ(a: &[Note], b: &[Note]) -> bool {
        a.len() != b.len()
            || a.iter().zip(b.iter()).any(|(x, y)| x.pos != y.pos || x.pitch != y.pitch || x.velocity != y.velocity)
    }

    #[test]
    fn groove_fills_follow_the_generated_schedule() {
        use lg_players::drummer::{phrase_fills, DrummerParams};
        use lg_players::kit::{family_of_note, Family};

        let groove = find("rockballad/rockballad_01").expect("groove");
        let bar = lg_players::bar_ticks(groove.signature);
        let length = groove.bars * bar;
        let base = DrummerParams { phrase_variation: 0.0, humanize: 0.0, swing: 0.0, feel: 0.0, ..DrummerParams::default() };
        let none = shape(&groove.notes, &DrummerParams { fills: 0.0, ..base.clone() }, groove.signature, length, KitMap::DrumKitDesigner);
        let many = shape(&groove.notes, &DrummerParams { fills: 1.0, ..base.clone() }, groove.signature, length, KitMap::DrumKitDesigner);
        assert!(notes_differ(&none, &many));

        let plan = phrase_fills(&DrummerParams { fills: 1.0, ..base.clone() }, groove.signature, groove.bars);
        assert!(plan.cut.iter().filter(|c| c.is_some()).count() >= 2, "fills every 2 bars");
        assert!(plan.cut.last().copied().flatten().is_some(), "last bar fills");
        let fill_bar = plan.cut.iter().position(|c| c.is_some()).expect("a fill bar") as u32;
        let cut = plan.cut[fill_bar as usize].unwrap();
        let t0 = fill_bar * bar;
        assert!(many.iter().any(|n| n.pos >= t0 + cut && n.pos < t0 + bar && matches!(family_of_note(n.pitch), Family::Snare | Family::Tom)));
        if fill_bar + 1 < groove.bars {
            let crash_at = (fill_bar + 1) * bar;
            assert!(many.iter().any(|n| n.pos.abs_diff(crash_at) < 40 && matches!(n.pitch, 49 | 57)));
        }
        assert!(none.iter().any(|n| n.pos >= length.saturating_sub(bar)), "fills off keeps the last bar");
    }

    #[test]
    fn catalog_knobs_and_details_sliders_change_every_groove() {
        use lg_players::drummer::{DrummerParams, KitSection, SwingType};

        for file in catalog() {
            let groove = find(file.id).unwrap_or_else(|| panic!("unreadable {}", file.id));
            let bar = lg_players::bar_ticks(groove.signature);
            let base = DrummerParams {
                percussion: KitSection::AUTO,
                swing_type: SwingType::Sixteenths,
                phrase_variation: 0.0,
                fills: 0.0,
                ..DrummerParams::default()
            };
            let shaped = |p: &DrummerParams| shaped_groove(&groove, p);

            let simple = shaped(&DrummerParams { complexity: 0.05, ..base.clone() });
            let busy = shaped(&DrummerParams { complexity: 0.95, ..base.clone() });
            assert!(notes_differ(&simple, &busy), "{} Complexity", groove.id);

            let soft = shaped(&DrummerParams { intensity: 0.15, ..base.clone() });
            let loud = shaped(&DrummerParams { intensity: 0.95, ..base.clone() });
            assert!(notes_differ(&soft, &loud), "{} Intensity", groove.id);

            let compressed = shaped(&DrummerParams { dynamics: 0.4, ..base.clone() });
            let expanded = shaped(&DrummerParams { dynamics: 1.8, ..base.clone() });
            assert!(notes_differ(&compressed, &expanded), "{} Dynamics", groove.id);

            let pull = shaped(&DrummerParams { feel: -1.0, humanize: 0.0, ..base.clone() });
            let push = shaped(&DrummerParams { feel: 1.0, humanize: 0.0, ..base.clone() });
            assert!(notes_differ(&pull, &push), "{} Feel", groove.id);

            let tight = shaped(&DrummerParams { humanize: 0.0, ..base.clone() });
            let loose = shaped(&DrummerParams { humanize: 1.0, ..base.clone() });
            assert!(notes_differ(&tight, &loose), "{} Humanize", groove.id);

            let few = shaped(&DrummerParams { fills: 0.0, ..base.clone() });
            let many = shaped(&DrummerParams { fills: 1.0, ..base.clone() });
            assert!(notes_differ(&few, &many), "{} Fills", groove.id);

            let plain = shaped(&DrummerParams { fills: 0.9, fill_complexity: 0.0, ..base.clone() });
            let rich = shaped(&DrummerParams { fills: 0.9, fill_complexity: 1.0, ..base.clone() });
            assert!(notes_differ(&plain, &rich), "{} Fill Complexity", groove.id);

            let straight = shaped(&DrummerParams { swing: 0.0, humanize: 0.0, ..base.clone() });
            let swung = straight.iter().any(|n| {
                let in_beat = (n.pos % bar) % lg_players::beats_of(groove.signature).1.max(1);
                (in_beat / 240) % 2 == 1 && in_beat % 240 < 12
            });
            if swung {
                let shuffle = shaped(&DrummerParams { swing: 1.0, humanize: 0.0, ..base.clone() });
                assert!(notes_differ(&straight, &shuffle), "{} Swing", groove.id);
            }

            if groove.notes.iter().any(|n| n.velocity < 40) {
                let mute = shaped(&DrummerParams { complexity: 1.0, ghost_notes: 0.0, ..base.clone() });
                let keep = shaped(&DrummerParams { complexity: 1.0, ghost_notes: 0.4, ..base.clone() });
                assert!(notes_differ(&mute, &keep), "{} Ghost", groove.id);
            }

            if groove.notes.iter().any(|n| groove_family(n.pitch) == Family::HiHat) {
                let closed = shaped(&DrummerParams { hihat: 0.0, ..base.clone() });
                let open = shaped(&DrummerParams { hihat: 1.0, ..base.clone() });
                assert!(notes_differ(&closed, &open), "{} Hi-Hat", groove.id);
            }

            let steady = shaped(&DrummerParams { phrase_variation: 0.0, humanize: 0.0, ..base.clone() });
            let varied = shaped(&DrummerParams { phrase_variation: 1.0, humanize: 0.0, ..base.clone() });
            assert!(notes_differ(&steady, &varied), "{} Phrase Variation", groove.id);
        }
    }

    fn with_custom_dir(f: impl FnOnce(&std::path::Path, &std::path::Path)) {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("jdrummer-custom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let user = tmp.join("user");
        let other = tmp.join("drop");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        set_test_dirs(Some(vec![user.clone()]), Some(user.clone()));
        f(&user, &other);
        set_test_dirs(None, None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn custom_folder_midi_appears_and_loads() {
        with_custom_dir(|user, _| {
            let src = catalog().iter().find(|g| g.id == "rockballad/rockballad_01").unwrap();
            std::fs::write(user.join("mybeat.mid"), src.bytes).unwrap();
            invalidate_cache();
            assert!(library().iter().any(|g| g.id == "custom/mybeat" && g.genre == "custom"));
            let groove = find("custom/mybeat").expect("custom groove");
            assert_eq!(groove.genre, "custom");
            assert!(!groove.notes.is_empty());
        });
    }

    #[test]
    fn install_copies_a_midi_into_the_custom_folder() {
        with_custom_dir(|user, drop| {
            let src = catalog().iter().find(|g| g.id == "rockballad/rockballad_01").unwrap();
            let path = drop.join("picked.mid");
            std::fs::write(&path, src.bytes).unwrap();
            let id = install(&path).expect("installed");
            assert_eq!(id, "custom/picked");
            assert!(user.join("picked.mid").is_file());
            assert!(find(&id).is_some());
        });
    }

    #[test]
    fn custom_groove_follows_complexity_and_intensity() {
        use lg_players::drummer::DrummerParams;

        with_custom_dir(|user, _| {
            let src = catalog().iter().find(|g| g.id == "rockballad/rockballad_01").unwrap();
            std::fs::write(user.join("shaped.mid"), src.bytes).unwrap();
            invalidate_cache();
            let groove = find("custom/shaped").unwrap();
            let simple = shaped_groove(&groove, &DrummerParams { complexity: 0.05, ..DrummerParams::default() });
            let busy = shaped_groove(&groove, &DrummerParams { complexity: 0.95, ..DrummerParams::default() });
            assert!(notes_differ(&simple, &busy), "custom Complexity");
            let soft = shaped_groove(&groove, &DrummerParams { intensity: 0.15, ..DrummerParams::default() });
            let loud = shaped_groove(&groove, &DrummerParams { intensity: 0.95, ..DrummerParams::default() });
            assert!(notes_differ(&soft, &loud), "custom Intensity");
        });
    }
}
