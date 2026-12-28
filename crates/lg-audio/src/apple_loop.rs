//! Apple Loops: the loop metadata Apple's loop files carry, read from the files' bytes, and the
//! maths that makes a loop follow a project's tempo and key as Logic does.
//!
//! What the files hold (worked out from loops the user owns; Bramble's own notes are in the
//! private research, format-analysis/APPLE-LOOPS.md):
//!
//! - **CAF** (every loop Apple ships today, AAC-LC inside):
//!   - a `uuid` chunk 29819273-B5BF-4AEF-B78D-62D1EF90BB2C: a count, then NUL-terminated
//!     key/value strings: `beat count`, `key signature` ("E", "Bb"…), `key type` (major, minor,
//!     both, neither), `time signature` ("4/4"), `category`, `subcategory`, `genre`,
//!     `descriptors` (comma-separated: Single, Part, Acoustic, Dry, Clean, Grooving…). One-shots
//!     have no beat count and no key.
//!   - a `uuid` chunk 0352811B-9D5D-42E1-882D-6AF61A6B330C: the transient (slice) markers: five
//!     big-endian 32-bit words (0, 1 << 16, sensitivity << 16 | note division, 0, count), then
//!     `count` entries of (u16 1, u16 0, u64 frame), not always in order; they include frame 0
//!     and the loop's end.
//!   - `midi` (a Standard MIDI File) plus a `uuid` A7BD1B9D-DC29-4B64-BE7E-513F684BDD79 (the
//!     instrument's channel strip) on MIDI ("green") Apple Loops, which also carry audio.
//!   - the tempo isn't stored: beats × 60 × rate / the packet table's valid frames, beats in
//!     quarter notes (6/8 loops too).
//! - **AIFF** (older loops): `basc` (version, beats, root note, scale type 1 minor / 2 major /
//!   3 neither / 4 both, time signature, loop type 0 loop / 1 one-shot), `trns` (transients),
//!   `cate` (category strings). The `basc` layout follows public documentation (libsndfile's
//!   AIFF notes); `trns` and `cate` have no public layout: `trns` is read when it has the CAF
//!   marker layout, `cate` as its strings. None of the three was checked against an Apple file
//!   (Apple's current content has no AIFF loops).

use std::path::Path;

/// The marker list's UUID in CAF Apple Loops.
pub const UUID_MARKERS: [u8; 16] = [0x03, 0x52, 0x81, 0x1b, 0x9d, 0x5d, 0x42, 0xe1, 0x88, 0x2d, 0x6a, 0xf6, 0x1a, 0x6b, 0x33, 0x0c];
/// The key/value metadata's UUID in CAF Apple Loops.
pub const UUID_INFO: [u8; 16] = [0x29, 0x81, 0x92, 0x73, 0xb5, 0xbf, 0x4a, 0xef, 0xb7, 0x8d, 0x62, 0xd1, 0xef, 0x90, 0xbb, 0x2c];
/// The instrument channel strip's UUID in MIDI Apple Loops.
pub const UUID_STRIP: [u8; 16] = [0xa7, 0xbd, 0x1b, 0x9d, 0xdc, 0x29, 0x4b, 0x64, 0xbe, 0x7e, 0x51, 0x3f, 0x68, 0x4b, 0xdd, 0x79];

/// A loop's scale type ("key type").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scale {
    Major,
    Minor,
    Both,
    #[default]
    Neither,
}

impl Scale {
    pub fn name(self) -> &'static str {
        match self {
            Scale::Major => "major",
            Scale::Minor => "minor",
            Scale::Both => "both",
            Scale::Neither => "neither",
        }
    }
    fn parse(s: &str) -> Scale {
        match s.trim().to_ascii_lowercase().as_str() {
            "major" => Scale::Major,
            "minor" => Scale::Minor,
            "both" => Scale::Both,
            _ => Scale::Neither,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Container {
    #[default]
    Caf,
    Aiff,
}

/// An Apple Loop's metadata.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoopInfo {
    pub container: Container,
    /// Looped (follows tempo and key); false: a one-shot (plays as it is).
    pub looped: bool,
    pub beats: Option<u32>,
    /// Time signature (numerator, denominator).
    pub signature: (u8, u8),
    /// The key as the file names it ("Bb") and its pitch class (0 = C).
    pub key: Option<String>,
    pub root: Option<u8>,
    pub scale: Scale,
    /// Slice markers (frames of the file), the first 0, the last the loop's end when stored so.
    pub markers: Vec<u64>,
    /// The markers' detection settings as stored: sensitivity (0..100) and note division (16 =
    /// sixteenths; 0 = none).
    pub sensitivity: u16,
    pub division: u16,
    pub category: String,
    pub subcategory: String,
    pub genre: String,
    pub descriptors: Vec<String>,
    /// A MIDI Apple Loop's notes (a Standard MIDI File).
    pub midi: Option<Vec<u8>>,
    /// The loop carries an instrument channel strip (MIDI loops; not decoded).
    pub channel_strip: bool,
    /// Every key/value pair as stored (CAF), for the Info window.
    pub pairs: Vec<(String, String)>,
    pub frames: u64,
    pub rate: f64,
    pub channels: u32,
    /// The audio's format id ("aac ", "lpcm"…).
    pub codec: [u8; 4],
}

/// The pitch class of a key name ("C", "F#", "Bb", "E♭"); None for anything else.
pub fn pitch_class(name: &str) -> Option<u8> {
    let mut c = name.trim().chars();
    let base: i32 = match c.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let acc = match c.next() {
        Some('#' | '♯') => 1,
        Some('b' | '♭') => -1,
        _ => 0,
    };
    Some((base + acc).rem_euclid(12) as u8)
}

/// The semitones a loop in `from` moves to sound in `to`: the nearer way (−6…+5), Logic's rule
/// for Apple Loops (the same as Studio's Pitch Source: lg-core timeline::shift_between).
pub fn transpose_between(from: u8, to: u8) -> i8 {
    let d = (to as i32 - from as i32).rem_euclid(12);
    (if d > 5 { d - 12 } else { d }) as i8
}

impl LoopInfo {
    /// The loop's own tempo: its beats over its length.
    pub fn tempo(&self) -> Option<f64> {
        let b = self.beats.filter(|&b| b > 0 && self.looped)?;
        (self.frames > 0 && self.rate > 0.0).then(|| b as f64 * 60.0 * self.rate / self.frames as f64)
    }

    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.rate.max(1.0)
    }

    /// Whole bars (rounded up) in the loop's time signature. The beat count is in quarter
    /// notes whatever the signature (a 6/8 loop of 12 beats is four bars: Apple's 6/8 loops are
    /// 12 beats over 9 s at a stated 80 bpm).
    pub fn bars(&self) -> Option<u32> {
        let b = self.beats? as f64;
        let per_bar = self.signature.0.max(1) as f64 * 4.0 / self.signature.1.max(1) as f64;
        Some(((b / per_bar) - 1e-6).ceil().max(1.0) as u32)
    }

    /// Whether the loop follows the project key: a looped loop with a key that isn't drums or
    /// percussion ("neither" major nor minor still has a root and follows).
    pub fn follows_key(&self) -> bool {
        self.looped && self.root.is_some() && !self.unpitched()
    }

    /// Drums, percussion and sound effects: never transposed.
    pub fn unpitched(&self) -> bool {
        let c = self.category.to_ascii_lowercase();
        c.contains("drum") || c.contains("percussion") || c.contains("beats") || self.subcategory.to_ascii_lowercase().contains("beats") || (self.root.is_none() && self.scale == Scale::Neither)
    }

    /// The semitones that put the loop in a key with root `project_root` (0 when it doesn't
    /// follow keys).
    pub fn transpose_to(&self, project_root: u8) -> i8 {
        match self.root {
            Some(r) if self.follows_key() => transpose_between(r, project_root),
            _ => 0,
        }
    }

    /// Markers in frames of a copy of the file at `rate` (the file's own markers, scaled).
    pub fn markers_at(&self, rate: f64) -> Vec<usize> {
        let k = if self.rate > 0.0 { rate / self.rate } else { 1.0 };
        self.markers.iter().map(|&m| (m as f64 * k).round() as usize).collect()
    }
}

/// An Apple Loop's metadata (None: not an Apple Loop, or not a file read here).
pub fn read(path: &Path) -> Option<LoopInfo> {
    parse(&head_chunks(path)?)
}

/// The file with every chunk but the audio (and Logic's overview): CAF keeps its metadata after
/// the audio, so the reader seeks past the audio instead of reading it. The data chunk's header
/// comes last (its declared size kept, no bytes).
pub fn head_chunks(path: &Path) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    let caf = &head[0..4] == b"caff";
    let aiff = &head[0..4] == b"FORM" && (&head[8..12] == b"AIFF" || &head[8..12] == b"AIFC");
    if !caf && !aiff {
        return None;
    }
    let (mut out, mut pos, hdr) = if caf { (head[..8].to_vec(), 8u64, 12usize) } else { (head.to_vec(), 12u64, 8usize) };
    let mut data_hdr: Option<Vec<u8>> = None;
    for _ in 0..4096 {
        if pos + hdr as u64 > len {
            break;
        }
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = vec![0u8; hdr];
        f.read_exact(&mut h).ok()?;
        let id: [u8; 4] = h[0..4].try_into().unwrap();
        let size: i64 = if caf { i64::from_be_bytes(h[4..12].try_into().unwrap()) } else { u32::from_be_bytes(h[4..8].try_into().unwrap()) as i64 };
        let skip = matches!(&id, b"data" | b"SSND" | b"free" | b"ovvw" | b"LGWV");
        if caf && &id == b"data" {
            let mut d = h.clone();
            d.extend_from_slice(&[0, 0, 0, 0]);
            data_hdr = Some(d);
        }
        if size < 0 {
            break;
        }
        if !skip && size <= 16 << 20 {
            let mut body = vec![0u8; size as usize];
            f.read_exact(&mut body).ok()?;
            out.extend_from_slice(&h);
            out.extend_from_slice(&body);
            if !caf && size & 1 == 1 {
                out.push(0);
            }
        }
        pos += hdr as u64 + size as u64 + if !caf { (size & 1) as u64 } else { 0 };
    }
    out.extend(data_hdr.unwrap_or_default());
    Some(out)
}

pub fn parse(b: &[u8]) -> Option<LoopInfo> {
    if crate::caf::is_caf(b) {
        parse_caf(b)
    } else if b.len() >= 12 && &b[0..4] == b"FORM" && (&b[8..12] == b"AIFF" || &b[8..12] == b"AIFC") {
        parse_aiff(b)
    } else {
        None
    }
}

fn parse_sig(s: &str) -> (u8, u8) {
    let mut it = s.split('/').map(|x| x.trim().parse::<u8>().ok());
    match (it.next().flatten(), it.next().flatten()) {
        (Some(n), Some(d)) if n > 0 && d > 0 => (n, d),
        _ => (4, 4),
    }
}

/// The CAF marker list (also tried on AIFF `trns`).
fn parse_markers(m: &[u8], frames: u64) -> Option<(Vec<u64>, u16, u16)> {
    if m.len() < 20 {
        return None;
    }
    let w = |o: usize| u32::from_be_bytes(m[o..o + 4].try_into().unwrap());
    let n = w(16) as usize;
    if 20 + n * 12 > m.len() {
        return None;
    }
    let mut v = Vec::with_capacity(n);
    for i in 0..n {
        let o = 20 + i * 12;
        v.push(u64::from_be_bytes(m[o + 4..o + 12].try_into().unwrap()));
    }
    // (markers stay inside the file, else it isn't this layout; they're stored in any order:
    // Apple's files sometimes put the end second)
    if frames > 0 && v.iter().any(|&l| l > frames + 4096) {
        return None;
    }
    v.sort_unstable();
    v.dedup();
    Some((v, (w(8) >> 16) as u16, (w(8) & 0xffff) as u16))
}

fn parse_caf(b: &[u8]) -> Option<LoopInfo> {
    let c = crate::caf::Caf::parse(b).ok()?;
    let mut info = LoopInfo { container: Container::Caf, frames: c.frames(), rate: c.desc.rate, channels: c.desc.channels, codec: c.desc.format, signature: (4, 4), ..Default::default() };
    let mut found = false;
    for (id, body) in c.uuids() {
        if id == UUID_INFO && body.len() >= 4 {
            found = true;
            let n = u32::from_be_bytes(body[0..4].try_into().unwrap()) as usize;
            info.pairs = crate::caf::string_pairs(&body[4..], n);
        } else if id == UUID_MARKERS {
            if let Some((m, s, d)) = parse_markers(body, info.frames) {
                info.markers = m;
                info.sensitivity = s;
                info.division = d;
            }
        } else if id == UUID_STRIP {
            info.channel_strip = true;
        }
    }
    if !found {
        return None;
    }
    for (k, v) in info.pairs.clone() {
        match k.as_str() {
            "beat count" => info.beats = v.trim().parse().ok().filter(|&b: &u32| b > 0),
            "key signature" => {
                info.root = pitch_class(&v);
                info.key = info.root.map(|_| v.trim().chars().take(2).filter(|c| c.is_ascii_alphabetic() && (c.is_ascii_uppercase() || *c == 'b') || *c == '#').collect());
            }
            "key type" => info.scale = Scale::parse(&v),
            "time signature" => info.signature = parse_sig(&v),
            "category" => info.category = v,
            "subcategory" => info.subcategory = v,
            "genre" => info.genre = v,
            "descriptors" => info.descriptors = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            _ => {}
        }
    }
    info.midi = c.chunk(b"midi").map(|m| m.to_vec()).filter(|m| m.starts_with(b"MThd"));
    info.looped = info.beats.is_some();
    Some(info)
}

/// The AIFF loop chunks.
fn parse_aiff(b: &[u8]) -> Option<LoopInfo> {
    let mut o = 12;
    let (mut basc, mut trns, mut cate) = (None, None, None);
    let (mut frames, mut rate, mut channels) = (0u64, 0.0, 0u32);
    while o + 8 <= b.len() {
        let id = &b[o..o + 4];
        let n = u32::from_be_bytes(b[o + 4..o + 8].try_into().unwrap()) as usize;
        let body = &b[o + 8..(o + 8 + n).min(b.len())];
        match id {
            b"COMM" if body.len() >= 18 => {
                channels = u16::from_be_bytes([body[0], body[1]]) as u32;
                frames = u32::from_be_bytes(body[2..6].try_into().unwrap()) as u64;
                let e = &body[8..18];
                let exp = (((e[0] as i32) & 0x7f) << 8 | e[1] as i32) - 16383;
                let mant = u64::from_be_bytes(e[2..10].try_into().unwrap());
                rate = mant as f64 * 2f64.powi(exp - 63);
            }
            b"basc" => basc = Some(body),
            b"trns" => trns = Some(body),
            b"cate" => cate = Some(body),
            _ => {}
        }
        o += 8 + n + (n & 1);
    }
    let basc = basc.filter(|b| b.len() >= 18)?;
    let u16at = |o: usize| u16::from_be_bytes([basc[o], basc[o + 1]]);
    let beats = u32::from_be_bytes(basc[4..8].try_into().unwrap());
    let root_note = u16at(8);
    let scale = match u16at(10) {
        1 => Scale::Minor,
        2 => Scale::Major,
        4 => Scale::Both,
        _ => Scale::Neither,
    };
    let names = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
    let root = (root_note > 0 && root_note < 128).then_some((root_note % 12) as u8);
    let mut info = LoopInfo {
        container: Container::Aiff,
        looped: u16at(16) == 0 && beats > 0,
        beats: (beats > 0).then_some(beats),
        signature: (u16at(12).clamp(1, 32) as u8, u16at(14).clamp(1, 64) as u8),
        key: root.map(|r| names[r as usize].to_string()),
        root,
        scale,
        frames,
        rate,
        channels,
        codec: *b"lpcm",
        ..Default::default()
    };
    if let Some((m, s, d)) = trns.and_then(|t| parse_markers(t, frames)) {
        info.markers = m;
        info.sensitivity = s;
        info.division = d;
    }
    if let Some(c) = cate {
        // (the printable strings, in order: category, subcategory, genre, then descriptors)
        let strings: Vec<String> = c.split(|&x| x == 0 || x < 0x20).map(|s| String::from_utf8_lossy(s).trim().to_string()).filter(|s| s.len() >= 2 && s.chars().all(|ch| !ch.is_control())).collect();
        let mut it = strings.into_iter();
        info.category = it.next().unwrap_or_default();
        info.subcategory = it.next().unwrap_or_default();
        info.genre = it.next().unwrap_or_default();
        info.descriptors = it.flat_map(|s| s.split(',').map(|x| x.trim().to_string()).collect::<Vec<_>>()).filter(|s| !s.is_empty()).collect();
    }
    Some(info)
}

// ---- playing a loop at another tempo and key

/// Apple Loops playback quality (Project Settings ▸ Audio ▸ General ▸ Apple Loops: High
/// quality).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Quality {
    /// High quality: percussive loops slice at their markers with each slice's decay filling
    /// the gap (Rhythmic), tonal loops through the phase vocoder with its phase reset at the
    /// markers (Polyphonic).
    #[default]
    High,
    /// The older playback (projects from before Logic 10.4): every loop slices at its markers
    /// and plays its slices unstretched, gaps left when slower (Slicing).
    Legacy,
}

/// The Flex Time algorithm a loop plays through.
pub fn mode_for(info: &LoopInfo, q: Quality) -> crate::flex::Mode {
    match q {
        Quality::Legacy => crate::flex::Mode::Slicing,
        Quality::High if info.unpitched() || info.root.is_none() => crate::flex::Mode::Rhythmic,
        Quality::High => crate::flex::Mode::Polyphonic,
    }
}

/// Flex anchors (source frame, destination frame) that put each of the loop's beats on a
/// project beat: `beat_dst(k)` is where beat `k` (0 = the loop's start) plays, in output frames.
/// `src_rate` is the rate of the samples rendered; beats run on past the loop's end for regions
/// longer than the file.
pub fn beat_anchors(info: &LoopInfo, src_rate: f64, src_frames: usize, beat_dst: impl Fn(u32) -> f64) -> Vec<(usize, usize)> {
    let Some(beats) = info.beats.filter(|&b| b > 0) else { return Vec::new() };
    let per_beat = info.frames as f64 * src_rate / info.rate.max(1.0) / beats as f64;
    let mut out = Vec::new();
    let mut k = 1u32;
    loop {
        let s = (k as f64 * per_beat).round() as usize;
        if s > src_frames || k > 4096 {
            break;
        }
        out.push((s, beat_dst(k).round().max(1.0) as usize));
        k += 1;
    }
    out
}

/// The loop's samples conformed: stretched through `anchors` to `out_frames` in `mode`, its
/// markers (else detected transients) as slice points, then moved `cents`.
#[allow(clippy::too_many_arguments)]
pub fn conform(data: &[f32], channels: usize, rate: u32, markers: &[usize], anchors: &[(usize, usize)], out_frames: usize, mode: crate::flex::Mode, cents: f64) -> Vec<f32> {
    let c = channels.max(1);
    let marks: Vec<usize> = if markers.len() > 2 { markers.iter().copied().filter(|&m| m > 0 && m < data.len() / c).collect() } else { crate::transients::detect(data, c, rate, 0.5) };
    let mut out = if anchors.is_empty() {
        let mut v: Vec<f32> = data.iter().copied().take(out_frames * c).collect();
        v.resize(out_frames * c, 0.0);
        v
    } else {
        crate::flex::render_with(data, c, rate, anchors, out_frames, mode, &marks, &crate::flex::Params::default())
    };
    if cents.abs() > 0.5 {
        out = crate::stretch::pitch_shift(&out, c, rate, cents);
        out.resize(out_frames * c, 0.0);
    }
    out
}

// ---- writing loop chunks (Studio's test fixtures; the layouts above)

/// The CAF chunks of a loop: its key/value metadata and markers.
pub fn caf_chunks(pairs: &[(&str, &str)], markers: &[u64], sensitivity: u16, division: u16) -> Vec<([u8; 4], Vec<u8>)> {
    let mut info = UUID_INFO.to_vec();
    info.extend_from_slice(&(pairs.len() as u32).to_be_bytes());
    for (k, v) in pairs {
        info.extend_from_slice(k.as_bytes());
        info.push(0);
        info.extend_from_slice(v.as_bytes());
        info.push(0);
    }
    let mut out = vec![(*b"info", vec![0, 0, 0, 0]), (*b"uuid", info)];
    if !markers.is_empty() {
        let mut m = UUID_MARKERS.to_vec();
        for w in [0u32, 1 << 16, (sensitivity as u32) << 16 | division as u32, 0, markers.len() as u32] {
            m.extend_from_slice(&w.to_be_bytes());
        }
        for &f in markers {
            m.extend_from_slice(&1u16.to_be_bytes());
            m.extend_from_slice(&0u16.to_be_bytes());
            m.extend_from_slice(&f.to_be_bytes());
        }
        out.push((*b"uuid", m));
    }
    out
}

/// An AIFF `basc` chunk body.
pub fn basc(beats: u32, root_note: u16, scale: Scale, sig: (u16, u16), one_shot: bool) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&1u32.to_be_bytes());
    v.extend_from_slice(&beats.to_be_bytes());
    let st = match scale {
        Scale::Minor => 1u16,
        Scale::Major => 2,
        Scale::Neither => 3,
        Scale::Both => 4,
    };
    for x in [root_note, st, sig.0, sig.1, one_shot as u16] {
        v.extend_from_slice(&x.to_be_bytes());
    }
    v.resize(84, 0);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::AudioFile;

    /// A two-bar 4/4 loop at 100 bpm (44.1 kHz): eight clicks, one a beat.
    fn clicks(rate: u32, beats: u32, bpm: f64) -> (Vec<f32>, Vec<u64>) {
        let per = (rate as f64 * 60.0 / bpm) as usize;
        let frames = per * beats as usize;
        let mut d = vec![0f32; frames * 2];
        let mut marks = vec![0u64];
        for b in 0..beats as usize {
            for i in 0..400 {
                let v = (1.0 - i as f32 / 400.0) * ((i as f32) * 0.3).sin() * 0.8;
                d[(b * per + i) * 2] = v;
                d[(b * per + i) * 2 + 1] = v;
            }
            if b > 0 {
                marks.push((b * per) as u64);
            }
        }
        marks.push(frames as u64);
        (d, marks)
    }

    fn fixture_caf(pairs: &[(&str, &str)], with_markers: bool) -> (Vec<u8>, Vec<u64>) {
        let (d, marks) = clicks(44_100, 8, 100.0);
        let chunks = caf_chunks(pairs, if with_markers { &marks } else { &[] }, 50, 16);
        (crate::caf::write_lpcm16(44_100, 2, &d, &chunks), marks)
    }

    #[test]
    fn caf_loop_metadata() {
        let (b, marks) = fixture_caf(&[("beat count", "8"), ("key signature", "Bb"), ("key type", "minor"), ("time signature", "4/4"), ("category", "Keyboards"), ("subcategory", "Electric Piano"), ("genre", "Jazz"), ("descriptors", "Single,Part,Electric,Dry")], true);
        let i = parse(&b).unwrap();
        assert!(i.looped);
        assert_eq!(i.beats, Some(8));
        assert_eq!(i.key.as_deref(), Some("Bb"));
        assert_eq!(i.root, Some(10));
        assert_eq!(i.scale, Scale::Minor);
        assert_eq!(i.signature, (4, 4));
        assert_eq!(i.bars(), Some(2));
        assert!((i.tempo().unwrap() - 100.0).abs() < 0.01);
        assert_eq!(i.markers, marks);
        assert_eq!((i.sensitivity, i.division), (50, 16));
        assert_eq!(i.category, "Keyboards");
        assert_eq!(i.descriptors, vec!["Single", "Part", "Electric", "Dry"]);
        assert!(i.follows_key());
        assert_eq!(i.transpose_to(0), 2); // Bb -> C: up 2
        assert_eq!(i.transpose_to(4), -6); // Bb -> E: the tritone goes down
        assert_eq!(i.transpose_to(7), -3); // Bb -> G: down 3
    }

    #[test]
    fn one_shots_and_plain_files() {
        let (b, _) = fixture_caf(&[("category", "Sound Effect"), ("descriptors", "Single,Arrhythmic")], false);
        let i = parse(&b).unwrap();
        assert!(!i.looped);
        assert_eq!(i.tempo(), None);
        assert_eq!(i.transpose_to(5), 0);
        // a CAF with no loop chunks isn't an Apple Loop
        let plain = crate::caf::write_lpcm16(44_100, 1, &[0.0; 100], &[]);
        assert!(parse(&plain).is_none());
    }

    #[test]
    fn drums_dont_transpose() {
        let (b, _) = fixture_caf(&[("beat count", "8"), ("key signature", "C"), ("key type", "neither"), ("category", "Drums")], true);
        let i = parse(&b).unwrap();
        assert!(i.unpitched());
        assert_eq!(i.transpose_to(7), 0);
        assert_eq!(mode_for(&i, Quality::High), crate::flex::Mode::Rhythmic);
        assert_eq!(mode_for(&i, Quality::Legacy), crate::flex::Mode::Slicing);
    }

    #[test]
    fn aiff_loop_chunks() {
        let (d, marks) = clicks(44_100, 8, 100.0);
        let mut a = AudioFile::new(44_100, 2, d);
        a.format = crate::file::Format::Aiff;
        a.bits = 16;
        let mut trns = Vec::new();
        for w in [0u32, 1 << 16, 50 << 16 | 16, 0, marks.len() as u32] {
            trns.extend_from_slice(&w.to_be_bytes());
        }
        for &m in &marks {
            trns.extend_from_slice(&1u16.to_be_bytes());
            trns.extend_from_slice(&0u16.to_be_bytes());
            trns.extend_from_slice(&m.to_be_bytes());
        }
        a.extra = vec![(*b"basc", basc(8, 64, Scale::Major, (4, 4), false)), (*b"trns", trns), (*b"cate", b"\0\0\0\x01Guitars\0Acoustic Guitar\0Country/Folk\0Single,Clean\0".to_vec())];
        let i = parse(&a.aiff_bytes()).unwrap();
        assert_eq!(i.container, Container::Aiff);
        assert!(i.looped);
        assert_eq!(i.root, Some(4));
        assert_eq!(i.key.as_deref(), Some("E"));
        assert_eq!(i.scale, Scale::Major);
        assert!((i.tempo().unwrap() - 100.0).abs() < 0.01);
        assert_eq!(i.markers, marks);
        assert_eq!(i.category, "Guitars");
        assert_eq!(i.genre, "Country/Folk");
        assert_eq!(i.descriptors, vec!["Single", "Clean"]);
        a.extra[0] = (*b"basc", basc(0, 0, Scale::Neither, (4, 4), true));
        assert!(!parse(&a.aiff_bytes()).unwrap().looped);
    }

    #[test]
    fn reading_skips_the_audio() {
        let (b, marks) = fixture_caf(&[("beat count", "8"), ("key signature", "D"), ("key type", "major")], true);
        // (the metadata after the audio, as Apple's files have it)
        let c = crate::caf::Caf::parse(&b).unwrap();
        let desc_end = 8 + 12 + 32;
        let mut moved = b[..desc_end].to_vec();
        let mut put = |id: &[u8; 4], body: &[u8]| {
            moved.extend_from_slice(id);
            moved.extend_from_slice(&(body.len() as u64).to_be_bytes());
            moved.extend_from_slice(body);
        };
        let mut data = vec![0u8; 4];
        data.extend_from_slice(&b[c.data.clone()]);
        put(b"data", &data);
        for (id, body) in &c.chunks {
            put(id, body);
        }
        let dir = std::env::temp_dir().join(format!("lg-aloop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.caf");
        std::fs::write(&p, &moved).unwrap();
        let head = head_chunks(&p).unwrap();
        assert!(head.len() < 2000, "{}", head.len());
        let i = read(&p).unwrap();
        assert_eq!((i.root, i.frames, i.markers.clone()), (Some(2), 8 * 26_460, marks));
        assert!((i.tempo().unwrap() - 100.0).abs() < 0.01);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transposition_is_the_nearer_way() {
        assert_eq!(transpose_between(0, 5), 5);
        assert_eq!(transpose_between(0, 6), -6);
        assert_eq!(transpose_between(0, 7), -5);
        assert_eq!(transpose_between(9, 0), 3);
        assert_eq!(transpose_between(4, 4), 0);
        assert_eq!(pitch_class("F#"), Some(6));
        assert_eq!(pitch_class("E♭"), Some(3));
        assert_eq!(pitch_class("x"), None);
    }

    #[test]
    fn a_loop_at_another_tempo_keeps_its_beats() {
        let (b, marks) = fixture_caf(&[("beat count", "8"), ("category", "Drums"), ("key type", "neither")], true);
        let i = parse(&b).unwrap();
        let a = crate::caf::decode(&b).unwrap();
        // to 120 bpm: each beat 0.5 s
        let rate = a.rate as f64;
        let anchors = beat_anchors(&i, rate, a.frames(), |k| k as f64 * 0.5 * rate);
        assert_eq!(anchors.len(), 8);
        let out_frames = (4.0 * rate) as usize;
        for q in [Quality::High, Quality::Legacy] {
            let out = conform(&a.data, 2, a.rate, &i.markers_at(rate).iter().map(|&m| m).collect::<Vec<_>>(), &anchors, out_frames, mode_for(&i, q), 0.0);
            assert_eq!(out.len(), out_frames * 2);
            // every click lands on its 120 bpm beat
            let mono: Vec<f32> = out.chunks(2).map(|f| f[0].abs()).collect();
            for k in 0..8 {
                let at = (k as f64 * 0.5 * rate) as usize;
                let near = mono[at.saturating_sub(64)..(at + 400).min(mono.len())].iter().cloned().fold(0.0, f32::max);
                assert!(near > 0.3, "{q:?} beat {k}: {near}");
            }
        }
        assert_eq!(marks.len(), 9);
    }

    #[test]
    fn tempo_from_frames() {
        let i = LoopInfo { looped: true, beats: Some(8), frames: 211_680, rate: 44_100.0, ..Default::default() };
        assert!((i.tempo().unwrap() - 100.0).abs() < 1e-9);
        let i = LoopInfo { looped: true, beats: Some(12), signature: (6, 8), frames: 264_600, rate: 44_100.0, ..Default::default() };
        assert_eq!(i.bars(), Some(4));
        assert!((i.tempo().unwrap() - 120.0).abs() < 1e-9);
    }
}

/// Tests on real Apple Loops from the private research folder (skipped when it isn't there).
#[cfg(test)]
mod real_files {
    use super::*;
    use std::path::PathBuf;

    fn private() -> Option<PathBuf> {
        let p = PathBuf::from(std::env::var_os("HOME")?).join("research-private");
        p.is_dir().then_some(p)
    }

    #[test]
    fn basic_vintage_break() {
        let Some(root) = private() else { return };
        let p = root.join("sample-files/E11-apple-loop.logicx/Media/Audio Files/Basic Vintage Break.caf");
        let Some(i) = read(&p) else { return };
        assert!(i.looped);
        assert_eq!(i.beats, Some(8));
        assert_eq!(i.category, "Drums");
        assert_eq!(i.codec, *b"aac ");
        assert_eq!(i.frames, 211_680);
        assert!((i.tempo().unwrap() - 100.0).abs() < 1e-6);
        assert_eq!(i.markers.len(), 19);
        assert_eq!((i.sensitivity, i.division), (50, 16));
        assert!(i.unpitched());
        // the AAC decodes to the packet table's frames
        let a = crate::caf::read(&p).unwrap();
        assert_eq!(a.frames(), 211_680);
        assert_eq!(a.channels, 2);
        let peak = a.data.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.1 && peak <= 1.05, "{peak}");
    }

    #[test]
    fn downloaded_content() {
        let Some(root) = private() else { return };
        let dir = root.join("apple-content-test/x");
        let mut files = Vec::new();
        fn walk(d: &std::path::Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "caf") {
                    out.push(p);
                }
            }
        }
        walk(&dir, &mut files);
        let (mut loops, mut one_shots, mut midi, mut keyed) = (0, 0, 0, 0);
        for f in &files {
            let i = read(f).unwrap_or_else(|| panic!("{} isn't read as an Apple Loop", f.display()));
            if i.looped {
                loops += 1;
                let t = i.tempo().unwrap();
                assert!((15.0..=300.0).contains(&t), "{}: {t}", f.display());
                assert!(i.markers.len() >= 2, "{}", f.display());
            } else {
                one_shots += 1;
            }
            midi += i.midi.is_some() as usize;
            keyed += i.root.is_some() as usize;
        }
        if files.is_empty() {
            return;
        }
        assert!(loops > 0 && keyed > 0);
        // a tonal loop decodes to its length
        if let Some(f) = files.iter().find(|f| read(f).is_some_and(|i| i.follows_key())) {
            let i = read(f).unwrap();
            let a = crate::caf::read(f).unwrap();
            assert_eq!(a.frames() as u64, i.frames);
        }
        eprintln!("{} files: {loops} loops, {one_shots} one-shots, {midi} MIDI loops, {keyed} with a key", files.len());
    }
}
