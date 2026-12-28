//! Disk streaming for the Sampler's big samples ("virtual memory"): a WAV file larger than the
//! threshold is memory-mapped instead of being decoded into RAM. Only its attack (the first
//! frames) is decoded and kept resident; the rest is read from the file as the voice plays, the
//! operating system paging it in ahead of the playhead, so a library larger than the RAM works.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::sampler::{Pcm, SampleData};

/// Sampler ▸ Use Virtual Memory.
pub static VIRTUAL_MEMORY: AtomicBool = AtomicBool::new(true);
/// Files at least this big (bytes) stream from disk.
pub static MIN_STREAM_BYTES: AtomicU64 = AtomicU64::new(48 << 20);
/// Frames of each sample's attack kept in RAM.
pub static ATTACK_FRAMES: AtomicUsize = AtomicUsize::new(1 << 16);

/// One channel of a memory-mapped PCM WAV.
#[derive(Debug)]
pub struct MappedPcm {
    map: Arc<memmap2::Mmap>,
    data_off: usize,
    frames: usize,
    channels: usize,
    ch: usize,
    bytes: usize,
    float: bool,
    /// The attack, decoded and resident.
    head: Vec<f32>,
}

impl MappedPcm {
    pub fn len(&self) -> usize {
        self.frames
    }
    pub fn is_empty(&self) -> bool {
        self.frames == 0
    }
    /// Frames kept in RAM (the rest streams from the file).
    pub fn resident_frames(&self) -> usize {
        self.head.len()
    }
    fn decode(&self, i: usize) -> f32 {
        let o = self.data_off + (i * self.channels + self.ch) * self.bytes;
        let Some(b) = self.map.get(o..o + self.bytes) else { return 0.0 };
        match (self.float, self.bytes) {
            (true, 4) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            (_, 2) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            (_, 3) => ((((b[0] as i32) << 8) | ((b[1] as i32) << 16) | ((b[2] as i32) << 24)) >> 8) as f32 / 8_388_608.0,
            _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        }
    }
    #[inline]
    pub fn at(&self, i: usize) -> f32 {
        if let Some(&v) = self.head.get(i) {
            return v;
        }
        if i >= self.frames {
            return 0.0;
        }
        self.decode(i)
    }
}

fn u16le(b: &[u8], o: usize) -> usize {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize).unwrap_or(0)
}
fn u32le(b: &[u8], o: usize) -> usize {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize).unwrap_or(0)
}

type Entry = (Arc<SampleData>, Option<(u32, u32)>, Option<u8>);

/// Maps `path` when streaming is on and the file is big enough (PCM 16 / 24 / 32-bit or float
/// WAV, mono or stereo); None: load it into RAM the usual way.
pub fn open_streamed(path: &Path) -> Option<Entry> {
    if !VIRTUAL_MEMORY.load(Ordering::Relaxed) {
        return None;
    }
    open_mapped(path, MIN_STREAM_BYTES.load(Ordering::Relaxed), ATTACK_FRAMES.load(Ordering::Relaxed))
}

pub fn open_mapped(path: &Path, min_bytes: u64, attack: usize) -> Option<Entry> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() < min_bytes {
        return None;
    }
    // SAFETY: the file is only read; like any sampler streaming from disk, it must not be
    // truncated while an instrument uses it.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let b: &[u8] = &map;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut fmt, mut data, mut smpl) = (None, None, None);
    let mut o = 12;
    while o + 8 <= b.len() {
        let id = &b[o..o + 4];
        let sz = u32le(b, o + 4);
        let body = o + 8;
        let end = body.saturating_add(sz).min(b.len());
        match id {
            b"fmt " => fmt = Some((body, end)),
            b"data" => data = Some((body, if sz == 0 || sz == u32::MAX as usize { b.len() } else { end })),
            b"smpl" => smpl = Some((body, end)),
            _ => {}
        }
        o = end + (sz & 1);
        if data.is_some() && fmt.is_some() && smpl.is_some() {
            break;
        }
    }
    let ((fs, fe), (ds, de)) = (fmt?, data?);
    let f = &b[fs..fe];
    let mut tag = u16le(f, 0);
    if tag == 0xFFFE && f.len() >= 26 {
        tag = u16le(f, 24);
    }
    let channels = u16le(f, 2);
    let rate = u32le(f, 4);
    let bits = u16le(f, 14);
    let float = tag == 3;
    if !(tag == 1 || tag == 3) || channels == 0 || channels > 8 || rate == 0 || !(matches!(bits, 16 | 24 | 32)) || (float && bits != 32) {
        return None;
    }
    let bytes = bits / 8;
    let frames = (de - ds) / (bytes * channels);
    #[cfg(unix)]
    let _ = map.advise(memmap2::Advice::Sequential);
    let (mut lp, mut root) = (None, None);
    if let Some((s, e)) = smpl {
        let body = &b[s..e];
        if body.len() >= 36 {
            root = Some(u32le(body, 12).min(127) as u8);
            if u32le(body, 28) > 0 && body.len() >= 60 {
                lp = Some((u32le(body, 44) as u32, u32le(body, 48) as u32 + 1));
            }
        }
    }
    // the playhead reads forward: have the system read ahead
    let map = Arc::new(map);
    let keep = channels.min(2);
    let ch: Vec<Pcm> = (0..keep)
        .map(|c| {
            let mut m = MappedPcm { map: map.clone(), data_off: ds, frames, channels, ch: c, bytes, float, head: Vec::new() };
            let head: Vec<f32> = (0..attack.min(frames)).map(|i| m.decode(i)).collect();
            m.head = head;
            Pcm::Mapped(m)
        })
        .collect();
    Some((Arc::new(SampleData { rate: rate as f32, ch }), lp, root))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, bits: u16, chans: usize, frames: usize) {
        let bytes = (bits / 8) as usize;
        let mut d = Vec::new();
        for i in 0..frames {
            for c in 0..chans {
                let v = ((i as f32 * 0.01 * (c + 1) as f32).sin() * 0.5 * 8_388_607.0) as i32;
                match bits {
                    16 => d.extend_from_slice(&((v >> 8) as i16).to_le_bytes()),
                    _ => d.extend_from_slice(&v.to_le_bytes()[..bytes]),
                }
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + d.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        for x in [1u16, chans as u16] {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out.extend_from_slice(&44100u32.to_le_bytes());
        out.extend_from_slice(&(44100 * (chans * bytes) as u32).to_le_bytes());
        out.extend_from_slice(&((chans * bytes) as u16).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(d.len() as u32).to_le_bytes());
        out.extend_from_slice(&d);
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn mapped_samples_equal_decoded_ones_with_only_the_attack_resident() {
        let dir = std::env::temp_dir().join(format!("bs-stream-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (bits, ch) in [(16u16, 2usize), (24, 2), (24, 1)] {
            let p = dir.join(format!("t{bits}-{ch}.wav"));
            write(&p, bits, ch, 50_000);
            assert!(open_mapped(&p, 1 << 40, 1000).is_none(), "below the threshold: RAM");
            let (m, _, _) = open_mapped(&p, 0, 1000).unwrap();
            let a = crate::wav::read_audio(&p).unwrap();
            assert_eq!(m.ch.len(), ch);
            for c in 0..ch {
                let Pcm::Mapped(mp) = &m.ch[c] else { panic!("not mapped") };
                assert_eq!((mp.len(), mp.resident_frames()), (50_000, 1000));
                for i in [0usize, 999, 1000, 25_000, 49_999] {
                    assert!((mp.at(i) - a.channels[c][i]).abs() < 1e-6, "{bits} {c} {i}");
                }
                assert_eq!(mp.at(60_000), 0.0);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mapped_zone_plays_like_a_loaded_one() {
        use lg_dsp::Instrument;
        let dir = std::env::temp_dir().join(format!("bs-stream2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("z.wav");
        write(&p, 24, 2, 60_000);
        let render = |data: Arc<SampleData>| {
            let mut z = crate::sampler::Zone::new(data);
            z.lokey = 0;
            z.hikey = 127;
            let mut s = crate::sampler::Sampler::new(vec![z], 44100.0);
            s.note_on(60, 100);
            let (mut l, mut r) = (vec![0.0; 4096], vec![0.0; 4096]);
            s.render(&mut l, &mut r);
            l
        };
        let ram = {
            let a = crate::wav::read_audio(&p).unwrap();
            Arc::new(SampleData { rate: 44100.0, ch: a.channels.into_iter().map(Pcm::F32).collect() })
        };
        let mapped = open_mapped(&p, 0, 256).unwrap().0;
        let (x, y) = (render(ram), render(mapped));
        assert!(x.iter().any(|v| v.abs() > 0.01));
        for (a, b) in x.iter().zip(&y) {
            assert!((a - b).abs() < 1e-5);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
