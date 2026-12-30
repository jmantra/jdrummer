//! Compressed audio files besides CAF: MPEG-4 audio (.m4a / .mp4: AAC or Apple Lossless),
//! raw AAC (.aac, ADTS), Ogg Vorbis (.ogg: Bramble Loops), MP3 and FLAC, decoded through Symphonia (pure Rust).

use std::io;
use std::path::Path;

use crate::file::AudioFile;

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.to_string())
}

/// Whether the extension is one decoded here.
pub fn handles(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "m4a" | "mp4" | "aac" | "alac" | "m4b" | "ogg" | "oga" | "mp3" | "flac"))
}

/// The file's samples (its own rate and channels).
pub fn read(path: &Path) -> io::Result<AudioFile> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    let f = std::fs::File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(f), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default()).map_err(|e| bad(&format!("{e}")))?;
    let mut fmt = probed.format;
    let track = fmt.default_track().ok_or_else(|| bad("no audio track"))?.clone();
    let mut dec = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(|e| bad(&format!("{e}")))?;
    let mut rate = track.codec_params.sample_rate.unwrap_or(44100);
    let mut ch = track.codec_params.channels.map_or(0, |c| c.count());
    let bits = track.codec_params.bits_per_coded_sample.or(track.codec_params.bits_per_sample).unwrap_or(16);
    let mut out = Vec::new();
    let mut sb: Option<SampleBuffer<f32>> = None;
    while let Ok(pkt) = fmt.next_packet() {
        if pkt.track_id() != track.id {
            continue;
        }
        let Ok(buf) = dec.decode(&pkt) else { continue };
        let spec = *buf.spec();
        rate = spec.rate;
        if ch == 0 {
            ch = spec.channels.count();
        }
        let n = buf.capacity() as u64;
        let s = sb.get_or_insert_with(|| SampleBuffer::new(n, spec));
        s.copy_interleaved_ref(buf);
        out.extend_from_slice(s.samples());
    }
    // (Ogg Vorbis: the last page's granule position gives the true length; the decoder's last
    // block runs on past it, and loops must keep their exact length)
    if let Some(n) = track.codec_params.n_frames.filter(|_| track.codec_params.codec == symphonia::core::codecs::CODEC_TYPE_VORBIS) {
        let start = track.codec_params.delay.unwrap_or(0) as usize * ch.max(1);
        let end = (start + n as usize * ch.max(1)).min(out.len());
        if start < end {
            out = out[start..end].to_vec();
        }
    }
    if out.is_empty() {
        return Err(bad("no audio decoded"));
    }
    let mut a = AudioFile::new(rate, ch.max(1), out);
    a.bits = bits as u16;
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)
    }

    #[test]
    fn ogg_vorbis_decodes() {
        // (Bramble Loops' audio format: a quarter second of 440 Hz, stereo)
        let p = data("sine.ogg");
        assert!(handles(&p));
        let a = read(&p).unwrap();
        assert_eq!((a.rate, a.channels), (44100, 2));
        assert!((a.frames() as i64 - 11025).abs() < 600, "{}", a.frames());
        assert!(a.data.iter().any(|s| s.abs() > 0.08)); // (ffmpeg's sine: amplitude 1/8)
    }

    fn loud(a: &AudioFile) -> f32 {
        a.data.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn mpeg4_aac_alac_and_adts_files_decode() {
        for f in ["aac.m4a", "alac.m4a", "aac.aac"] {
            let p = data(f);
            assert!(handles(&p));
            let a = read(&p).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert_eq!((a.rate, a.channels), (44100, 2), "{f}");
            // (a quarter second of a sine)
            assert!(a.frames() > 9000, "{f}: {}", a.frames());
            assert!(loud(&a) > 0.05, "{f}");
        }
    }

    #[test]
    fn apple_lossless_in_a_caf_decodes_in_rust() {
        let b = std::fs::read(data("alac.caf")).unwrap();
        let a = crate::caf::decode(&b).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((a.rate, a.channels), (44100, 2));
        assert!(a.frames() >= 11000 && a.frames() <= 11100, "{}", a.frames());
        assert!(loud(&a) > 0.05);
    }
}
