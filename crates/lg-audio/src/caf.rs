//! Core Audio Format (.caf) files: the chunks, and the samples decoded.
//!
//! CAF is Apple's container (Apple's public "Core Audio Format Specification"): a `caff` header,
//! then chunks with 64-bit sizes: `desc` (the stream: rate, format id, flags, bytes and frames per
//! packet, channels, bits), `data` (an edit count, then the packets), `pakt` (the packet table
//! for variable-size packets: packets, valid frames, priming and remainder frames, then each
//! packet's size as a variable-length integer), `kuki` (the codec's "magic cookie"), `info`
//! (string pairs), `uuid` (vendor chunks: Apple Loops keep their metadata there, see
//! [`crate::apple_loop`]), `midi` (a Standard MIDI File), `free`, `ovvw` (Logic's overview).
//!
//! Decoded here: linear PCM (integer 8/16/24/32 and float 32/64, either byte order), µ-law and
//! A-law in pure Rust, and AAC-LC (what Apple Loops are stored as) through Symphonia's pure Rust
//! AAC decoder (MPL-2.0); anything else (Apple Lossless…) through ffmpeg when it's installed.
//! The packet table's priming and remainder frames are trimmed, as Core Audio does.

use crate::file::AudioFile;
use std::io;
use std::path::Path;

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn be32(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_be_bytes(s.try_into().unwrap()))
}

fn be64(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 8).map_or(0, |s| u64::from_be_bytes(s.try_into().unwrap()))
}

/// The stream description (`desc`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Desc {
    pub rate: f64,
    pub format: [u8; 4],
    pub flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub channels: u32,
    pub bits: u32,
}

/// The packet table (`pakt`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pakt {
    pub packets: i64,
    pub valid_frames: i64,
    pub priming: i32,
    pub remainder: i32,
    /// Each packet's (bytes, frames) when the stream's are variable (else empty).
    pub sizes: Vec<(u32, u32)>,
}

/// A CAF file's chunks (the audio left in the file: `data` is the byte range of the packets).
#[derive(Clone, Debug)]
pub struct Caf {
    pub desc: Desc,
    pub pakt: Option<Pakt>,
    /// The packets' bytes in the file (after the data chunk's edit count).
    pub data: std::ops::Range<usize>,
    /// The packets' size as the data chunk declares it (also when the bytes weren't read).
    pub data_bytes: u64,
    /// Every chunk but `desc`, `data`, `pakt` and `free`, in file order.
    pub chunks: Vec<([u8; 4], Vec<u8>)>,
}

pub fn is_caf(b: &[u8]) -> bool {
    b.len() >= 8 && &b[0..4] == b"caff"
}

/// A CAF variable-length integer (7 bits a byte, high bit: more follow) at `*o`.
fn varint(b: &[u8], o: &mut usize) -> Option<u64> {
    let mut v: u64 = 0;
    for _ in 0..10 {
        let x = *b.get(*o)?;
        *o += 1;
        v = (v << 7) | (x & 0x7f) as u64;
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

impl Caf {
    /// The chunks of a CAF file (the samples aren't decoded).
    pub fn parse(b: &[u8]) -> io::Result<Caf> {
        if !is_caf(b) {
            return Err(bad("not a CAF file"));
        }
        let mut o = 8;
        let mut desc = None;
        let mut pakt_raw: Option<&[u8]> = None;
        let mut data = 0..0;
        let mut data_bytes = 0u64;
        let mut chunks = Vec::new();
        while o + 12 <= b.len() {
            let id: [u8; 4] = b[o..o + 4].try_into().unwrap();
            let size = be64(b, o + 4) as i64;
            let body_at = o + 12;
            // (-1: the data chunk runs to the end of the file)
            let end = if size < 0 { b.len() } else { body_at.saturating_add(size as usize).min(b.len()) };
            let body = &b[body_at..end];
            match &id {
                b"desc" if body.len() >= 32 => {
                    desc = Some(Desc {
                        rate: f64::from_bits(be64(body, 0)),
                        format: body[8..12].try_into().unwrap(),
                        flags: be32(body, 12),
                        bytes_per_packet: be32(body, 16),
                        frames_per_packet: be32(body, 20),
                        channels: be32(body, 24),
                        bits: be32(body, 28),
                    })
                }
                b"data" => {
                    data = (body_at + 4).min(end)..end;
                    data_bytes = if size < 0 { data.len() as u64 } else { (size as u64).saturating_sub(4) };
                }
                b"pakt" => pakt_raw = Some(body),
                b"free" => {}
                _ => chunks.push((id, body.to_vec())),
            }
            if size < 0 {
                break;
            }
            o = end;
        }
        let desc = desc.ok_or_else(|| bad("CAF without a desc chunk"))?;
        let pakt = pakt_raw.map(|p| {
            let mut t = Pakt { packets: be64(p, 0) as i64, valid_frames: be64(p, 8) as i64, priming: be32(p, 16) as i32, remainder: be32(p, 20) as i32, sizes: Vec::new() };
            if desc.bytes_per_packet == 0 || desc.frames_per_packet == 0 {
                let mut o = 24;
                for _ in 0..t.packets.max(0) {
                    let bytes = if desc.bytes_per_packet == 0 { varint(p, &mut o) } else { Some(desc.bytes_per_packet as u64) };
                    let frames = if desc.frames_per_packet == 0 { varint(p, &mut o) } else { Some(desc.frames_per_packet as u64) };
                    match (bytes, frames) {
                        (Some(b), Some(f)) => t.sizes.push((b as u32, f as u32)),
                        _ => break,
                    }
                }
            }
            t
        });
        Ok(Caf { desc, pakt, data, data_bytes, chunks })
    }

    /// The first chunk `id`'s bytes.
    pub fn chunk(&self, id: &[u8; 4]) -> Option<&[u8]> {
        self.chunks.iter().find(|c| &c.0 == id).map(|c| c.1.as_slice())
    }

    /// Every `uuid` chunk: (its 16-byte UUID, the bytes after it).
    pub fn uuids(&self) -> impl Iterator<Item = ([u8; 16], &[u8])> {
        self.chunks.iter().filter(|c| &c.0 == b"uuid" && c.1.len() >= 16).map(|c| (c.1[..16].try_into().unwrap(), &c.1[16..]))
    }

    /// The `info` chunk's string pairs.
    pub fn info(&self) -> Vec<(String, String)> {
        self.chunk(b"info").map(|b| string_pairs(b.get(4..).unwrap_or_default(), be32(b, 0) as usize)).unwrap_or_default()
    }

    /// The file's frames as Core Audio counts them (the packet table's valid frames, else the
    /// packets times their frames).
    pub fn frames(&self) -> u64 {
        if let Some(p) = &self.pakt
            && p.valid_frames > 0
        {
            return p.valid_frames as u64;
        }
        let d = &self.desc;
        if d.bytes_per_packet > 0 && d.frames_per_packet > 0 {
            (self.data_bytes / d.bytes_per_packet as u64) * d.frames_per_packet as u64
        } else {
            self.pakt.as_ref().map_or(0, |p| p.sizes.iter().map(|s| s.1 as u64).sum())
        }
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.desc.rate.max(1.0)
    }
}

/// `n` NUL-terminated key/value string pairs.
pub fn string_pairs(b: &[u8], n: usize) -> Vec<(String, String)> {
    let mut parts = b.split(|&c| c == 0).map(|s| String::from_utf8_lossy(s).to_string());
    let mut out = Vec::new();
    for _ in 0..n {
        let (Some(k), Some(v)) = (parts.next(), parts.next()) else { break };
        out.push((k, v));
    }
    out
}

/// A CAF file's samples.
pub fn read(path: &Path) -> io::Result<AudioFile> {
    let b = std::fs::read(path)?;
    decode(&b).or_else(|e| ffmpeg(path).ok_or(e))
}

/// The samples of CAF bytes (linear PCM, µ-law, A-law, AAC-LC, Apple Lossless).
pub fn decode(b: &[u8]) -> io::Result<AudioFile> {
    let c = Caf::parse(b)?;
    let d = c.desc;
    let ch = d.channels.max(1) as usize;
    let rate = d.rate.round().max(1.0) as u32;
    let data = &b[c.data.clone()];
    let mut out = match &d.format {
        b"lpcm" => {
            let float = d.flags & 1 != 0;
            let le = d.flags & 2 != 0;
            let bps = (d.bits as usize).div_ceil(8);
            if bps == 0 || (float && bps != 4 && bps != 8) || bps > 8 {
                return Err(bad("unsupported linear PCM"));
            }
            let mut v = Vec::with_capacity(data.len() / bps);
            for s in data.chunks_exact(bps) {
                let mut x = [0u8; 8];
                // (big-endian order in x's low bytes)
                for (i, byte) in s.iter().enumerate() {
                    x[8 - bps + i] = if le { s[bps - 1 - i] } else { *byte };
                }
                let raw = u64::from_be_bytes(x);
                v.push(if float {
                    if bps == 4 { f32::from_bits(raw as u32) } else { f64::from_bits(raw) as f32 }
                } else {
                    let bits = bps * 8;
                    let signed = ((raw << (64 - bits)) as i64) >> (64 - bits);
                    signed as f32 / (1u64 << (bits - 1)) as f32
                });
            }
            let mut a = AudioFile::new(rate, ch, v);
            a.bits = d.bits as u16;
            a.float = float;
            a
        }
        b"ulaw" => AudioFile::new(rate, ch, data.iter().map(|&x| ulaw(x)).collect()),
        b"alaw" => AudioFile::new(rate, ch, data.iter().map(|&x| alaw(x)).collect()),
        b"aac " => aac(&c, data)?,
        b"alac" => alac(&c, data)?,
        _ => return Err(bad("CAF codec not decoded in Rust")),
    };
    // (Core Audio's packet table: the encoder's priming frames and the last packet's padding go)
    if let Some(p) = &c.pakt
        && p.valid_frames > 0
    {
        let start = (p.priming.max(0) as usize).min(out.frames());
        let end = (start + p.valid_frames as usize).min(out.frames());
        out.data = out.data[start * ch..end * ch].to_vec();
    }
    out.extra = c.chunks.clone();
    Ok(out)
}

fn ulaw(x: u8) -> f32 {
    let x = !x;
    let sign = x & 0x80;
    let exp = (x >> 4) & 7;
    let man = x & 0x0f;
    let mag = ((((man as i32) << 3) + 0x84) << exp) - 0x84;
    (if sign != 0 { -mag } else { mag }) as f32 / 32768.0
}

fn alaw(x: u8) -> f32 {
    let x = x ^ 0x55;
    let sign = x & 0x80;
    let exp = (x >> 4) & 7;
    let man = (x & 0x0f) as i32;
    let mag = if exp == 0 { (man << 4) + 8 } else { ((man << 4) + 0x108) << (exp - 1) };
    (if sign != 0 { mag } else { -mag }) as f32 / 32768.0
}

/// The AudioSpecificConfig inside the `kuki` chunk's MPEG-4 ES descriptor (tag 5).
pub fn audio_specific_config(kuki: &[u8]) -> Option<Vec<u8>> {
    // descriptors: tag, length (1-4 bytes, 7 bits each), body; ES (3) and DecoderConfig (4)
    // nest the others
    fn walk(b: &[u8]) -> Option<Vec<u8>> {
        let mut o = 0;
        while o < b.len() {
            let tag = b[o];
            o += 1;
            let mut len = 0usize;
            for _ in 0..4 {
                let x = *b.get(o)?;
                o += 1;
                len = (len << 7) | (x & 0x7f) as usize;
                if x & 0x80 == 0 {
                    break;
                }
            }
            let body = b.get(o..(o + len).min(b.len()))?;
            match tag {
                5 => return Some(body.to_vec()),
                // ES_ID (2) + flags (1): the rest nests
                3 if body.len() > 3 => {
                    let flags = body[2];
                    let mut skip = 3;
                    if flags & 0x80 != 0 {
                        skip += 2;
                    }
                    if flags & 0x40 != 0 {
                        skip += 1 + *body.get(skip)? as usize;
                    }
                    if flags & 0x20 != 0 {
                        skip += 2;
                    }
                    if let Some(r) = walk(body.get(skip..)?) {
                        return Some(r);
                    }
                }
                // object type, stream type, buffer size, bit rates: 13 bytes, then nested
                4 if body.len() > 13 => {
                    if let Some(r) = walk(&body[13..]) {
                        return Some(r);
                    }
                }
                _ => {}
            }
            o += len;
        }
        None
    }
    walk(kuki)
}

/// Apple Lossless in a CAF: the `kuki` chunk is the ALAC magic cookie (Symphonia's decoder).
fn alac(c: &Caf, data: &[u8]) -> io::Result<AudioFile> {
    use symphonia::core::codecs::{CODEC_TYPE_ALAC, CodecParameters, Decoder, DecoderOptions};
    let d = c.desc;
    let cookie = c.chunk(b"kuki").ok_or_else(|| bad("alac: no magic cookie"))?;
    let mut params = CodecParameters::new();
    params.for_codec(CODEC_TYPE_ALAC).with_sample_rate(d.rate.round() as u32).with_extra_data(alac_config(cookie).to_vec().into_boxed_slice());
    let mut dec = symphonia::default::codecs::AlacDecoder::try_new(&params, &DecoderOptions::default()).map_err(|e| bad(&format!("alac: {e}")))?;
    let fpp = d.frames_per_packet.max(1);
    let sizes: Vec<(u32, u32)> = match &c.pakt {
        Some(p) if !p.sizes.is_empty() => p.sizes.clone(),
        _ if d.bytes_per_packet > 0 => vec![(d.bytes_per_packet, fpp); data.len() / d.bytes_per_packet as usize],
        _ => return Err(bad("alac: no packet table")),
    };
    let mut a = packets(&mut dec, data, &sizes, d.channels.max(1) as usize, fpp, d.rate.round() as u32)?;
    a.bits = match d.flags {
        1 => 16,
        2 => 20,
        3 => 24,
        4 => 32,
        _ => 16,
    };
    Ok(a)
}

/// The ALACSpecificConfig (24 bytes, version 0) inside a CAF's ALAC magic cookie: Core Audio
/// wraps it in a `frma` atom and an `alac` atom (with its version and flags), which go.
pub fn alac_config(cookie: &[u8]) -> &[u8] {
    let mut c = cookie;
    if c.len() >= 12 && &c[4..8] == b"frma" {
        let n = u32::from_be_bytes([c[0], c[1], c[2], c[3]]) as usize;
        c = c.get(n.max(8)..).unwrap_or(&[]);
    }
    if c.len() >= 12 && &c[4..8] == b"alac" {
        c = &c[12..];
    }
    if c.len() >= 24 { &c[..24] } else { cookie }
}

/// Decodes packets of `sizes` (bytes, frames) from `data` into `ch` interleaved channels.
fn packets(dec: &mut dyn symphonia::core::codecs::Decoder, data: &[u8], sizes: &[(u32, u32)], ch: usize, default_frames: u32, rate: u32) -> io::Result<AudioFile> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::formats::Packet;
    let mut out: Vec<f32> = Vec::with_capacity(sizes.len() * default_frames as usize * ch);
    let (mut o, mut ts) = (0usize, 0u64);
    let mut sb: Option<SampleBuffer<f32>> = None;
    for &(bytes, frames) in sizes {
        let Some(pkt) = data.get(o..o + bytes as usize) else { break };
        o += bytes as usize;
        let frames = if frames == 0 { default_frames } else { frames };
        match dec.decode(&Packet::new_from_slice(0, ts, frames as u64, pkt)) {
            Ok(buf) => {
                let spec = *buf.spec();
                let n = buf.capacity() as u64;
                let s = sb.get_or_insert_with(|| SampleBuffer::new(n, spec));
                s.copy_interleaved_ref(buf);
                let dch = spec.channels.count().max(1);
                for f in s.samples().chunks(dch) {
                    for k in 0..ch {
                        out.push(f[k.min(dch - 1)]);
                    }
                }
            }
            Err(_) => out.extend(std::iter::repeat_n(0.0, frames as usize * ch)),
        }
        ts += frames as u64;
    }
    Ok(AudioFile::new(rate, ch, out))
}

fn aac(c: &Caf, data: &[u8]) -> io::Result<AudioFile> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters, Decoder, DecoderOptions};
    use symphonia::core::formats::Packet;
    let d = c.desc;
    let asc = c.chunk(b"kuki").and_then(audio_specific_config);
    let mut params = CodecParameters::new();
    params.for_codec(CODEC_TYPE_AAC).with_sample_rate(d.rate.round() as u32);
    if let Some(a) = asc {
        params.with_extra_data(a.into_boxed_slice());
    } else {
        params.with_channels(if d.channels >= 2 { symphonia::core::audio::Channels::FRONT_LEFT | symphonia::core::audio::Channels::FRONT_RIGHT } else { symphonia::core::audio::Channels::FRONT_LEFT });
    }
    let mut dec = symphonia::default::codecs::AacDecoder::try_new(&params, &DecoderOptions::default()).map_err(|e| bad(&format!("aac: {e}")))?;
    let ch = d.channels.max(1) as usize;
    let sizes: Vec<(u32, u32)> = match &c.pakt {
        Some(p) if !p.sizes.is_empty() => p.sizes.clone(),
        _ if d.bytes_per_packet > 0 => vec![(d.bytes_per_packet, d.frames_per_packet.max(1024)); data.len() / d.bytes_per_packet as usize],
        _ => return Err(bad("aac: no packet table")),
    };
    let mut out: Vec<f32> = Vec::with_capacity(sizes.len() * 1024 * ch);
    let (mut o, mut ts) = (0usize, 0u64);
    let mut sb: Option<SampleBuffer<f32>> = None;
    for (bytes, frames) in sizes {
        let Some(pkt) = data.get(o..o + bytes as usize) else { break };
        o += bytes as usize;
        let frames = if frames == 0 { d.frames_per_packet.max(1024) } else { frames };
        match dec.decode(&Packet::new_from_slice(0, ts, frames as u64, pkt)) {
            Ok(buf) => {
                let spec = *buf.spec();
                let n = buf.capacity() as u64;
                let s = sb.get_or_insert_with(|| SampleBuffer::new(n, spec));
                s.copy_interleaved_ref(buf);
                let got = s.samples();
                // (the stream's channels, whatever the decoder made: mono doubled, extra dropped)
                let dch = spec.channels.count().max(1);
                for f in got.chunks(dch) {
                    for k in 0..ch {
                        out.push(f[k.min(dch - 1)]);
                    }
                }
            }
            // (a bad packet: silence in its place, as players do)
            Err(_) => out.extend(std::iter::repeat_n(0.0, frames as usize * ch)),
        }
        ts += frames as u64;
    }
    let mut a = AudioFile::new(d.rate.round() as u32, ch, out);
    a.bits = 16;
    Ok(a)
}

/// Any audio file ffmpeg reads, as 32-bit float samples (None without ffmpeg).
pub fn ffmpeg(path: &Path) -> Option<AudioFile> {
    let probe = std::process::Command::new("ffprobe").args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=sample_rate,channels", "-of", "csv=p=0"]).arg(path).output().ok()?;
    let text = String::from_utf8_lossy(&probe.stdout);
    let mut it = text.trim().split(',');
    let rate: u32 = it.next()?.trim().parse().ok()?;
    let ch: usize = it.next()?.trim().parse().ok()?;
    let out = std::process::Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(path).args(["-f", "f32le", "-"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let data: Vec<f32> = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let mut a = AudioFile::new(rate, ch, data);
    a.float = true;
    a.bits = 32;
    Some(a)
}

// ---- writing (16-bit linear PCM: test fixtures and Studio's own CAF files)

/// A CAF file of 16-bit big-endian linear PCM with `chunks` (written before the data).
pub fn write_lpcm16(rate: u32, channels: usize, data: &[f32], chunks: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"caff");
    b.extend_from_slice(&1u16.to_be_bytes());
    b.extend_from_slice(&0u16.to_be_bytes());
    let chunk = |b: &mut Vec<u8>, id: &[u8; 4], body: &[u8]| {
        b.extend_from_slice(id);
        b.extend_from_slice(&(body.len() as u64).to_be_bytes());
        b.extend_from_slice(body);
    };
    let ch = channels.max(1) as u32;
    let mut desc = Vec::new();
    desc.extend_from_slice(&(rate as f64).to_bits().to_be_bytes());
    desc.extend_from_slice(b"lpcm");
    for v in [0u32, 2 * ch, 1, ch, 16] {
        desc.extend_from_slice(&v.to_be_bytes());
    }
    chunk(&mut b, b"desc", &desc);
    for (id, body) in chunks {
        chunk(&mut b, id, body);
    }
    let mut d = vec![0u8; 4];
    for s in data {
        d.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_be_bytes());
    }
    chunk(&mut b, b"data", &d);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, ch: usize) -> Vec<f32> {
        (0..frames * ch).map(|i| ((i / ch) as f32 * 0.05).sin() * 0.5).collect()
    }

    #[test]
    fn lpcm_round_trip_and_chunks() {
        let data = tone(1000, 2);
        let b = write_lpcm16(44_100, 2, &data, &[(*b"info", vec![0, 0, 0, 1, b'a', 0, b'b', 0])]);
        let c = Caf::parse(&b).unwrap();
        assert_eq!(c.desc.format, *b"lpcm");
        assert_eq!(c.frames(), 1000);
        assert_eq!(c.info(), vec![("a".to_string(), "b".to_string())]);
        let a = decode(&b).unwrap();
        assert_eq!((a.rate, a.channels, a.frames()), (44_100, 2, 1000));
        assert!(a.data.iter().zip(&data).all(|(x, y)| (x - y).abs() < 1e-3));
    }

    #[test]
    fn varints_and_packet_table() {
        let b = [0x81, 0x00, 0x05];
        let mut o = 0;
        assert_eq!(varint(&b, &mut o), Some(128));
        assert_eq!(varint(&b, &mut o), Some(5));
    }

    #[test]
    fn asc_from_an_es_descriptor() {
        // ES_Descriptor > DecoderConfig (0x40 audio) > DecoderSpecificInfo 0x12 0x10 (AAC-LC,
        // 44.1 kHz, stereo), as Apple Loops' kuki chunks hold it
        let kuki = [0x03, 0x80, 0x80, 0x80, 0x22, 0, 0, 0, 0x04, 0x80, 0x80, 0x80, 0x14, 0x40, 0x15, 0, 0x18, 0, 0, 0x03, 0xb2, 0x78, 0, 0x03, 0xe8, 0, 0x05, 0x80, 0x80, 0x80, 0x02, 0x12, 0x10, 0x06, 0x80, 0x80, 0x80, 0x01, 0x02];
        assert_eq!(audio_specific_config(&kuki), Some(vec![0x12, 0x10]));
    }

    #[test]
    fn companded() {
        assert!(ulaw(0xff).abs() < 1e-3);
        assert!(alaw(0xd5).abs() < 1e-2);
        assert!(ulaw(0x80) > 0.9);
    }
}
