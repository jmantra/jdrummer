//! Minimal WAV/AIFF reading and WAV writing (no dependencies).

use std::io::{self, Write};

/// Decoded audio: interleaved-free channels as f32.
#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub rate: u32,
    pub channels: Vec<Vec<f32>>,
    /// Loop points from a 'smpl' (WAV) chunk, in frames.
    pub loop_points: Option<(u32, u32)>,
    /// Root note from a 'smpl' chunk.
    pub root: Option<u8>,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.channels.first().map(|c| c.len()).unwrap_or(0)
    }
}

/// Writes 24-bit PCM stereo WAV.
pub fn write_wav_24(path: &std::path::Path, rate: u32, l: &[f32], r: &[f32]) -> io::Result<()> {
    let n = l.len().min(r.len());
    let data_len = (n * 6) as u32;
    let mut out = Vec::with_capacity(44 + n * 6);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 6).to_le_bytes());
    out.extend_from_slice(&6u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..n {
        for s in [l[i], r[i]] {
            let v = (s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
            out.extend_from_slice(&v.to_le_bytes()[..3]);
        }
    }
    std::fs::File::create(path)?.write_all(&out)
}

/// Writes 24-bit PCM mono WAV.
pub fn write_wav_24_mono(path: &std::path::Path, rate: u32, x: &[f32]) -> io::Result<()> {
    let n = x.len();
    let data_len = (n * 3) as u32;
    let mut out = Vec::with_capacity(44 + n * 3);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 3).to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in x {
        let v = (s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
        out.extend_from_slice(&v.to_le_bytes()[..3]);
    }
    std::fs::File::create(path)?.write_all(&out)
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn u16be(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn u32be(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn decode_pcm(data: &[u8], bits: u16, float: bool, big: bool, ch: usize) -> Vec<Vec<f32>> {
    let bps = (bits as usize).div_ceil(8);
    let frames = if bps * ch == 0 {
        0
    } else {
        data.len() / (bps * ch)
    };
    let mut out = vec![Vec::with_capacity(frames); ch];
    for f in 0..frames {
        for (c, o) in out.iter_mut().enumerate() {
            let p = (f * ch + c) * bps;
            let s = &data[p..p + bps];
            let v = match (bps, float) {
                (1, _) => (s[0] as f32 - 128.0) / 128.0,
                (2, _) => {
                    let x = if big {
                        i16::from_be_bytes([s[0], s[1]])
                    } else {
                        i16::from_le_bytes([s[0], s[1]])
                    };
                    x as f32 / 32768.0
                }
                (3, _) => {
                    let (a, b, c2) = if big {
                        (s[2], s[1], s[0])
                    } else {
                        (s[0], s[1], s[2])
                    };
                    let x = ((a as i32) | ((b as i32) << 8) | ((c2 as i32) << 16)) << 8 >> 8;
                    x as f32 / 8_388_608.0
                }
                (4, true) => {
                    let a = [s[0], s[1], s[2], s[3]];
                    if big {
                        f32::from_be_bytes(a)
                    } else {
                        f32::from_le_bytes(a)
                    }
                }
                (4, false) => {
                    let a = [s[0], s[1], s[2], s[3]];
                    (if big {
                        i32::from_be_bytes(a)
                    } else {
                        i32::from_le_bytes(a)
                    }) as f32
                        / 2_147_483_648.0
                }
                (8, true) => {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(s);
                    (if big {
                        f64::from_be_bytes(a)
                    } else {
                        f64::from_le_bytes(a)
                    }) as f32
                }
                _ => 0.0,
            };
            o.push(v);
        }
    }
    out
}

/// Reads a WAV (PCM 8/16/24/32, float 32/64, WAVE_FORMAT_EXTENSIBLE) or AIFF/AIFC (PCM, 'sowt', 'fl32') file.
pub fn read_audio(path: &std::path::Path) -> io::Result<Audio> {
    let b = std::fs::read(path)?;
    decode_audio(&b).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported audio file {}", path.display()),
        )
    })
}

pub fn decode_audio(b: &[u8]) -> Option<Audio> {
    if b.len() < 12 {
        return None;
    }
    // CAF (Apple Loops: AAC-LC; linear PCM): lg-audio's reader
    if lg_audio::caf::is_caf(b) {
        let a = lg_audio::caf::decode(b).ok()?;
        let ch = a.channels.max(1);
        let channels = (0..ch).map(|c| a.data.iter().skip(c).step_by(ch).copied().collect()).collect();
        return Some(Audio { rate: a.rate, channels, loop_points: None, root: None });
    }
    if &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        let mut o = 12;
        let (mut fmt, mut ch, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
        let mut data: Option<&[u8]> = None;
        let mut a = Audio::default();
        while o + 8 <= b.len() {
            let id = &b[o..o + 4];
            let sz = u32le(b, o + 4) as usize;
            let body = &b[o + 8..(o + 8 + sz).min(b.len())];
            match id {
                b"fmt " if body.len() >= 16 => {
                    fmt = u16le(body, 0);
                    ch = u16le(body, 2);
                    rate = u32le(body, 4);
                    bits = u16le(body, 14);
                    if fmt == 0xFFFE && body.len() >= 26 {
                        fmt = u16le(body, 24);
                    }
                }
                b"data" => data = Some(body),
                b"smpl" if body.len() >= 36 => {
                    a.root = Some(u32le(body, 12).min(127) as u8);
                    if u32le(body, 28) > 0 && body.len() >= 60 {
                        a.loop_points = Some((u32le(body, 44), u32le(body, 48) + 1));
                    }
                }
                _ => {}
            }
            o += 8 + sz + (sz & 1);
        }
        let data = data?;
        if ch == 0 || !(fmt == 1 || fmt == 3) {
            return None;
        }
        a.rate = rate;
        a.channels = decode_pcm(data, bits, fmt == 3, false, ch as usize);
        return Some(a);
    }
    if &b[0..4] == b"FORM" && (&b[8..12] == b"AIFF" || &b[8..12] == b"AIFC") {
        let mut o = 12;
        let (mut ch, mut bits, mut rate) = (0u16, 0u16, 0f64);
        let mut little = false;
        let mut float = false;
        let mut data: Option<&[u8]> = None;
        while o + 8 <= b.len() {
            let id = &b[o..o + 4];
            let sz = u32be(b, o + 4) as usize;
            let body = &b[o + 8..(o + 8 + sz).min(b.len())];
            match id {
                b"COMM" if body.len() >= 18 => {
                    ch = u16be(body, 0);
                    bits = u16be(body, 6);
                    rate = ext80(&body[8..18]);
                    if body.len() >= 22 {
                        match &body[18..22] {
                            b"sowt" => little = true,
                            b"fl32" | b"FL32" => float = true,
                            _ => {}
                        }
                    }
                }
                b"SSND" if body.len() >= 8 => {
                    let off = u32be(body, 0) as usize;
                    data = Some(&body[(8 + off).min(body.len())..]);
                }
                _ => {}
            }
            o += 8 + sz + (sz & 1);
        }
        let data = data?;
        return Some(Audio {
            rate: rate as u32,
            channels: decode_pcm(
                data,
                if float { 32 } else { bits },
                float,
                !little,
                ch.max(1) as usize,
            ),
            loop_points: None,
            root: None,
        });
    }
    None
}

fn ext80(b: &[u8]) -> f64 {
    let exp = (((b[0] as i32) & 0x7f) << 8) | b[1] as i32;
    let mut mant: u64 = 0;
    for &x in &b[2..10] {
        mant = (mant << 8) | x as u64;
    }
    if exp == 0 && mant == 0 {
        return 0.0;
    }
    let v = mant as f64 * 2f64.powi(exp - 16383 - 63);
    if b[0] & 0x80 != 0 { -v } else { v }
}

/// Replaces (or adds) chunks of a WAV file in place, keeping the rest: the Sampler's Write Loop
/// and Write Mapping ('smpl' and 'inst' chunks).
pub fn write_chunks(path: &std::path::Path, chunks: &[([u8; 4], Vec<u8>)]) -> io::Result<()> {
    let b = std::fs::read(path)?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(io::Error::other("not a WAV file"));
    }
    let mut out = b[0..12].to_vec();
    let mut o = 12;
    while o + 8 <= b.len() {
        let id: [u8; 4] = b[o..o + 4].try_into().unwrap_or([0; 4]);
        let sz = u32le(&b, o + 4) as usize;
        let end = (o + 8 + sz + (sz & 1)).min(b.len());
        if !chunks.iter().any(|c| c.0 == id) {
            out.extend_from_slice(&b[o..end]);
        }
        o = end;
    }
    for (id, body) in chunks {
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() & 1 == 1 {
            out.push(0);
        }
    }
    let riff = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    std::fs::write(path, out)
}

/// A 'smpl' chunk: the root key and (optionally) one forward loop, in frames (end exclusive).
pub fn smpl_chunk(rate: u32, root: u8, lp: Option<(u32, u32)>) -> Vec<u8> {
    let mut smpl = vec![0u8; 36];
    // (manufacturer, product, sample period, MIDI unity note, pitch fraction, SMPTE, loops)
    smpl[8..12].copy_from_slice(&(1_000_000_000u32 / rate.max(1)).to_le_bytes());
    smpl[12..16].copy_from_slice(&(root as u32).to_le_bytes());
    if let Some((a, b)) = lp {
        smpl[28..32].copy_from_slice(&1u32.to_le_bytes());
        let mut l = vec![0u8; 24];
        l[8..12].copy_from_slice(&a.to_le_bytes());
        l[12..16].copy_from_slice(&b.saturating_sub(1).to_le_bytes());
        smpl.extend(l);
    }
    smpl
}

/// An 'inst' chunk: root key, key range and velocity range.
pub fn inst_chunk(root: u8, keys: (u8, u8), vels: (u8, u8)) -> Vec<u8> {
    vec![root, 0, 0, keys.0, keys.1, vels.0, vels.1]
}

/// A WAV file's mapping data: the 'inst' chunk's root, key range and velocity range.
pub fn read_inst(path: &std::path::Path) -> Option<(u8, (u8, u8), (u8, u8))> {
    let b = std::fs::read(path).ok()?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let mut o = 12;
    while o + 8 <= b.len() {
        let sz = u32le(&b, o + 4) as usize;
        if &b[o..o + 4] == b"inst" && sz >= 7 && o + 15 <= b.len() {
            let x = &b[o + 8..o + 15];
            return Some((x[0].min(127), (x[3].min(127), x[4].min(127)), (x[5].clamp(1, 127), x[6].clamp(1, 127))));
        }
        o += 8 + sz + (sz & 1);
    }
    None
}

#[cfg(test)]
mod chunk_tests {
    use super::*;

    #[test]
    fn mapping_and_loop_chunks_round_trip() {
        let p = std::env::temp_dir().join(format!("lg-wav-chunks-{}.wav", std::process::id()));
        write_wav_24(&p, 48000, &[0.1; 100], &[0.1; 100]).unwrap();
        write_chunks(&p, &[(*b"smpl", smpl_chunk(48000, 62, Some((10, 90)))), (*b"inst", inst_chunk(62, (60, 64), (1, 100)))]).unwrap();
        let a = read_audio(&p).unwrap();
        assert_eq!(a.root, Some(62));
        assert_eq!(a.loop_points, Some((10, 90)));
        assert_eq!(a.channels[0].len(), 100);
        assert_eq!(read_inst(&p), Some((62, (60, 64), (1, 100))));
        // writing again replaces, not adds
        write_chunks(&p, &[(*b"inst", inst_chunk(50, (48, 52), (20, 127)))]).unwrap();
        assert_eq!(read_inst(&p), Some((50, (48, 52), (20, 127))));
        assert_eq!(read_audio(&p).unwrap().root, Some(62));
        let _ = std::fs::remove_file(&p);
    }
}
