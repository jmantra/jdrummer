//! Groove matcher: load a clip, estimate tempo with MiniBPM, and rank library grooves.

use std::path::Path;
use std::sync::Arc;

use lg_audio::file::AudioFile;
use lg_players::Note;
use session_ui::grooves;
use session_ui::matcher::{GrooveMatch, MatchAnalysis};

const WINDOW: usize = 1024;
const HOP: usize = 512;
const MIN_GAP: f64 = 0.08;

#[repr(C)]
struct MiniBpmHandle {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn minibpm_new(sample_rate: f32) -> *mut MiniBpmHandle;
    fn minibpm_free(handle: *mut MiniBpmHandle);
    fn minibpm_set_range(handle: *mut MiniBpmHandle, min_bpm: f64, max_bpm: f64);
    fn minibpm_estimate(handle: *mut MiniBpmHandle, samples: *const f32, nsamples: i32) -> f64;
    fn minibpm_candidates(handle: *mut MiniBpmHandle, out: *mut f64, max_out: i32) -> i32;
}

/// A decoded clip kept for analysis and playback.
#[derive(Clone)]
pub struct LoadedClip {
    pub path: String,
    pub file_name: String,
    pub sample_rate: f32,
    pub left: Arc<Vec<f32>>,
}

impl LoadedClip {
    pub fn seconds(&self) -> f32 {
        if self.sample_rate <= 0.0 {
            0.0
        } else {
            self.left.len() as f32 / self.sample_rate
        }
    }
}

pub fn audio_extensions() -> &'static [&'static str] {
    &["wav", "aif", "aiff", "aifc", "mp3", "flac", "ogg", "oga"]
}

pub fn is_audio_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| audio_extensions().iter().any(|ok| e.eq_ignore_ascii_case(ok)))
}

/// Decode a file and keep the left channel at its native rate.
pub fn load_audio(path: &Path) -> Result<LoadedClip, String> {
    if !is_audio_path(path) {
        return Err("unsupported audio file".into());
    }
    let file = AudioFile::read(path).map_err(|e| e.to_string())?;
    if file.frames() == 0 {
        return Err("audio file is empty".into());
    }
    let left: Vec<f32> = (0..file.frames()).map(|i| file.at(i, 0)).collect();
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("audio").to_string();
    Ok(LoadedClip {
        path: path.display().to_string(),
        file_name,
        sample_rate: file.rate.max(1) as f32,
        left: Arc::new(left),
    })
}

/// Analyze a loaded clip and rank grooves at the chosen tempo.
pub fn analyze(clip: &LoadedClip, bpm_override: Option<f32>) -> Result<MatchAnalysis, String> {
    if clip.left.len() < WINDOW + HOP {
        return Err("clip is too short to analyze".into());
    }
    let filename_bpm = extract_bpm_from_filename(&clip.file_name);
    let (detected, candidates) = if filename_bpm > 0.0 {
        (filename_bpm, Vec::new())
    } else {
        detect_bpm(clip)?
    };
    let bpm = bpm_override.filter(|b| *b >= 30.0 && *b <= 300.0).unwrap_or(detected);
    if bpm <= 0.0 {
        return Err("could not detect a tempo".into());
    }
    let onsets = detect_onsets(&clip.left, clip.sample_rate);
    let onset_beats: Vec<f64> = onsets.iter().map(|t| t * (bpm as f64) / 60.0).collect();
    let matches = rank_grooves(&onset_beats, 15);
    Ok(MatchAnalysis {
        bpm: detected,
        candidates,
        selected_bpm: bpm,
        onset_seconds: onsets,
        onset_count: onset_beats.len(),
        matches,
    })
}

/// Re-rank grooves after the user picks another BPM candidate.
pub fn rematch(onset_seconds: &[f64], bpm: f32) -> Vec<GrooveMatch> {
    let beats: Vec<f64> = onset_seconds.iter().map(|t| t * (bpm as f64) / 60.0).collect();
    rank_grooves(&beats, 15)
}

pub fn extract_bpm_from_filename(filename: &str) -> f32 {
    let stem = Path::new(filename).file_stem().and_then(|s| s.to_str()).unwrap_or(filename);
    let lower = stem.to_ascii_lowercase().replace(['_', '-'], " ");
    if let Some(i) = lower.find("bpm") {
        if i > 0 {
            let before = lower[..i].trim_end();
            if let Some(n) = trailing_number(before) {
                if (40.0..=250.0).contains(&n) {
                    return n;
                }
            }
        }
        let after = lower[i + 3..].trim_start();
        if let Some(n) = leading_number(after) {
            if (40.0..=250.0).contains(&n) {
                return n;
            }
        }
    }
    for token in lower.split_whitespace() {
        if token.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(v) = token.parse::<f32>() {
                if (60.0..=200.0).contains(&v) {
                    return v;
                }
            }
        }
    }
    0.0
}

fn trailing_number(s: &str) -> Option<f32> {
    let digits: String = s.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().chars().rev().collect();
    digits.parse().ok()
}

fn leading_number(s: &str) -> Option<f32> {
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse().ok()
}

fn detect_bpm(clip: &LoadedClip) -> Result<(f32, Vec<f32>), String> {
    unsafe {
        let handle = minibpm_new(clip.sample_rate);
        if handle.is_null() {
            return Err("MiniBPM failed to start".into());
        }
        minibpm_set_range(handle, 55.0, 190.0);
        let bpm = minibpm_estimate(handle, clip.left.as_ptr(), clip.left.len() as i32) as f32;
        let mut raw = [0.0f64; 8];
        let n = minibpm_candidates(handle, raw.as_mut_ptr(), raw.len() as i32).max(0) as usize;
        minibpm_free(handle);
        if bpm <= 0.0 {
            return Err("MiniBPM could not estimate a tempo".into());
        }
        let candidates = raw[..n.min(3)].iter().map(|v| *v as f32).filter(|v| *v > 0.0).collect();
        Ok((bpm, candidates))
    }
}

pub fn detect_onsets(samples: &[f32], sample_rate: f32) -> Vec<f64> {
    let mut energy = Vec::new();
    let mut i = 0;
    while i + WINDOW <= samples.len() {
        let mut sum = 0.0f32;
        for s in &samples[i..i + WINDOW] {
            sum += s * s;
        }
        energy.push((sum / WINDOW as f32).sqrt());
        i += HOP;
    }
    if energy.len() < 3 {
        return Vec::new();
    }
    let mut diff = Vec::with_capacity(energy.len() - 1);
    for w in energy.windows(2) {
        diff.push((w[1] - w[0]).max(0.0));
    }
    let max = diff.iter().copied().fold(0.0f32, f32::max);
    let mean = diff.iter().sum::<f32>() / diff.len() as f32;
    let threshold = (mean * 1.5).max(max * 0.1);
    let mut onsets = Vec::new();
    for i in 1..diff.len() - 1 {
        if diff[i] > threshold && diff[i] >= diff[i - 1] && diff[i] >= diff[i + 1] {
            let time = ((i + 1) * HOP) as f64 / sample_rate.max(1.0) as f64;
            if onsets.last().is_none_or(|prev| time - prev > MIN_GAP) {
                onsets.push(time);
            }
        }
    }
    onsets
}

fn rank_grooves(onset_beats: &[f64], max_results: usize) -> Vec<GrooveMatch> {
    let mut matches = Vec::new();
    for file in grooves::library() {
        let Some(groove) = grooves::find(&file.id) else { continue };
        let score = pattern_similarity(onset_beats, &groove.notes, groove.signature);
        matches.push(GrooveMatch {
            id: groove.id,
            genre: groove.genre,
            name: groove.name.replace('_', " "),
            score,
        });
    }
    matches.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    matches.truncate(max_results);
    matches
}

pub fn pattern_similarity(onset_beats: &[f64], notes: &[Note], signature: (u8, u8)) -> f32 {
    if onset_beats.is_empty() || notes.is_empty() {
        return 0.0;
    }
    let bar_beats = lg_players::bar_ticks(signature).max(1) as f64 / lg_players::PPQ as f64;
    let slots = ((bar_beats * 4.0).round() as usize).max(1);
    let mut audio = vec![0i32; slots];
    let mut groove = vec![0i32; slots];
    for beat in onset_beats {
        let slot = slot_of(*beat, bar_beats, slots);
        audio[slot] += 1;
    }
    for n in notes {
        let beat = n.pos as f64 / lg_players::PPQ as f64;
        let slot = slot_of(beat, bar_beats, slots);
        groove[slot] += 1;
    }
    let max_a = audio.iter().copied().max().unwrap_or(1).max(1) as f64;
    let max_g = groove.iter().copied().max().unwrap_or(1).max(1) as f64;
    let mut dot = 0.0;
    let mut na = 0.0;
    let mut ng = 0.0;
    for i in 0..slots {
        let a = audio[i] as f64 / max_a;
        let g = groove[i] as f64 / max_g;
        dot += a * g;
        na += a * a;
        ng += g * g;
    }
    if na < 0.0001 || ng < 0.0001 {
        return 0.0;
    }
    let cosine = dot / (na.sqrt() * ng.sqrt());
    let mut position_matches = 0;
    let mut total = 0;
    for i in 0..slots {
        let audio_hit = audio[i] > 0;
        let groove_hit = groove[i] > 0;
        let groove_near = groove_hit || (i > 0 && groove[i - 1] > 0) || (i + 1 < slots && groove[i + 1] > 0);
        let audio_near = audio_hit || (i > 0 && audio[i - 1] > 0) || (i + 1 < slots && audio[i + 1] > 0);
        if audio_hit || groove_hit {
            total += 1;
            if (audio_hit && groove_near) || (groove_hit && audio_near) {
                position_matches += 1;
            }
        }
    }
    let position = if total > 0 { position_matches as f64 / total as f64 } else { 0.0 };
    ((cosine * 0.6 + position * 0.4) * 100.0) as f32
}

fn slot_of(beat: f64, bar_beats: f64, slots: usize) -> usize {
    let wrapped = beat.rem_euclid(bar_beats.max(1e-9));
    ((wrapped / bar_beats) * slots as f64).floor() as usize % slots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_bpm_reads_common_names() {
        assert_eq!(extract_bpm_from_filename("drum_loop_120bpm.wav"), 120.0);
        assert_eq!(extract_bpm_from_filename("beat 85 bpm.aiff"), 85.0);
        assert_eq!(extract_bpm_from_filename("bpm95_groove.mp3"), 95.0);
        assert_eq!(extract_bpm_from_filename("loop_128.flac"), 128.0);
        assert_eq!(extract_bpm_from_filename("no-tempo.wav"), 0.0);
    }

    #[test]
    fn onset_detector_finds_spaced_clicks() {
        let rate = 44100.0;
        let mut samples = vec![0.0f32; rate as usize * 2];
        for t in [0.20, 0.70, 1.20, 1.70] {
            let i = (t * rate as f64) as usize;
            for k in 0..64 {
                if i + k < samples.len() {
                    samples[i + k] = 0.9;
                }
            }
        }
        let onsets = detect_onsets(&samples, rate);
        assert!(onsets.len() >= 3, "onsets {onsets:?}");
        assert!(onsets.windows(2).all(|w| w[1] - w[0] > 0.08));
    }

    #[test]
    fn identical_patterns_score_near_the_top() {
        let notes = vec![
            Note { channel: 9, pitch: 36, velocity: 100, pos: 0, len: 5, muted: false },
            Note { channel: 9, pitch: 38, velocity: 100, pos: 960, len: 5, muted: false },
            Note { channel: 9, pitch: 42, velocity: 80, pos: 480, len: 5, muted: false },
            Note { channel: 9, pitch: 42, velocity: 80, pos: 1440, len: 5, muted: false },
        ];
        let beats = [0.0, 0.5, 1.0, 1.5];
        let score = pattern_similarity(&beats, &notes, (4, 4));
        assert!(score > 95.0, "score {score}");
        let shifted = [0.25, 0.75, 1.25, 1.75];
        let other = pattern_similarity(&shifted, &notes, (4, 4));
        assert!(other < score, "shifted {other} vs {score}");
    }

    #[test]
    fn minibpm_finds_a_120_bpm_pulse() {
        let rate = 44100.0f32;
        let mut samples = vec![0.0f32; (rate as usize) * 8];
        let step = (rate * 60.0 / 120.0) as usize;
        let mut i = 0;
        while i < samples.len() {
            for k in 0..80 {
                if i + k < samples.len() {
                    samples[i + k] = if k < 8 { 0.9 } else { 0.2 };
                }
            }
            i += step;
        }
        let clip = LoadedClip {
            path: "pulse.wav".into(),
            file_name: "pulse.wav".into(),
            sample_rate: rate,
            left: Arc::new(samples),
        };
        let (bpm, candidates) = detect_bpm(&clip).expect("tempo");
        assert!((bpm - 120.0).abs() < 4.0 || (bpm - 60.0).abs() < 4.0, "bpm {bpm} candidates {candidates:?}");
        assert!(!candidates.is_empty());
    }
}
