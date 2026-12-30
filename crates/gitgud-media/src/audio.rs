use std::io::Cursor;

use ebur128::{EbuR128, Mode};
use serde::Serialize;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// How many min / max pairs the waveform keeps per channel.
const WAVE_BUCKETS: usize = 1600;
/// Frames folded into one min / max pair while decoding, before the final buckets.
const BLOCK: usize = 256;
const MAX_CHANNELS: usize = 64;
const MAX_AUDIO_FRAMES: u64 = 100_000_000;
const MAX_WAV_SAMPLES: usize = 64 * 1024 * 1024;

/// What the audio viewer shows about one version of a sound file.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AudioInfo {
    /// The container, in the decoder's words ("Waveform Audio File Format").
    pub format: String,
    pub codec: String,
    /// The file's own rate, not the webview's playback rate.
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: Option<u32>,
    pub frames: u64,
    pub duration: f64,
    /// Highest sample in dBFS; `None` for silence.
    pub peak_dbfs: Option<f64>,
    /// Integrated loudness (EBU R128) in LUFS; `None` when too short or silent.
    pub loudness_lufs: Option<f64>,
    /// Per channel, 1600 (or fewer) `[min, max]` pairs.
    pub peaks: Vec<Vec<[f32; 2]>>,
}

/// Decoded interleaved samples, for re-encoding.
struct Decoded {
    info: AudioInfo,
    samples: Option<Vec<f32>>,
}

/// Decodes a whole sound file (WAV, AIFF, MP3, Ogg Vorbis, FLAC, ALAC, AAC / M4A, CAF).
///
/// # Errors
/// A plain-words reason when the bytes can't be decoded.
pub fn read_audio(bytes: Vec<u8>, ext: &str) -> Result<AudioInfo, String> {
    decode(bytes, ext, false).map(|d| d.info)
}

/// The file decoded to 16-bit PCM WAV, for formats the webview can't play (AIFF).
///
/// # Errors
/// As [`read_audio`].
pub fn to_wav(bytes: Vec<u8>, ext: &str) -> Result<Vec<u8>, String> {
    let d = decode(bytes, ext, true)?;
    let samples = d.samples.unwrap_or_default();
    let ch = d.info.channels;
    if ch == 0 {
        return Err("this file has no audio channels".into());
    }
    let byte_len = samples
        .len()
        .checked_mul(2)
        .ok_or_else(|| "too long to convert".to_owned())?;
    let data_len = u32::try_from(byte_len).map_err(|_| "too long to convert".to_owned())?;
    let riff_len = data_len
        .checked_add(36)
        .ok_or_else(|| "too long to convert".to_owned())?;
    let block_align = ch
        .checked_mul(2)
        .ok_or_else(|| "too many audio channels".to_owned())?;
    let byte_rate = d
        .info
        .sample_rate
        .checked_mul(u32::from(block_align))
        .ok_or_else(|| format!("a sample rate of {} Hz can't be right", d.info.sample_rate))?;
    let total_len = 44usize
        .checked_add(byte_len)
        .ok_or_else(|| "too long to convert".to_owned())?;
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&ch.to_le_bytes());
    out.extend_from_slice(&d.info.sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    Ok(out)
}

fn decode(bytes: Vec<u8>, ext: &str, keep: bool) -> Result<Decoded, String> {
    let unreadable = |e: DecodeError| format!("not a sound file this viewer can read ({e})");
    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(ext);
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(unreadable)?;
    let container = format.format_info().long_name.to_owned();
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("no audio track in this file")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("no audio track in this file")?
        .clone();
    let codecs = symphonia::default::get_codecs();
    let codec = codecs.get_audio_decoder(params.codec).map_or_else(
        || "unknown".to_owned(),
        |d| d.codec.info.long_name.to_owned(),
    );
    let mut decoder = codecs
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(unreadable)?;

    let mut rate = params.sample_rate.unwrap_or(0);
    let mut channels = params.channels.as_ref().map_or(0, |c| c.count());
    let mut initialized = false;
    let mut meter: Option<EbuR128> = None;
    let mut blocks: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut in_block = 0usize;
    let mut frames = 0u64;
    let mut raw_peak = 0.0f64;
    let mut scratch: Vec<f32> = Vec::new();
    let mut kept = keep.then(Vec::new);
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(DecodeError::ResetRequired) => break,
            Err(e) => return Err(unreadable(e)),
        };
        if packet.track_id != track_id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(DecodeError::DecodeError(_)) => continue,
            Err(e) => return Err(unreadable(e)),
        };
        if !initialized {
            rate = buf.spec().rate();
            channels = buf.spec().channels().count();
            if rate == 0 || channels == 0 || channels > MAX_CHANNELS {
                return Err("this file has unsupported audio parameters".into());
            }
            blocks = vec![Vec::new(); channels];
            meter = EbuR128::new(channels as u32, rate, Mode::I | Mode::SAMPLE_PEAK).ok();
            initialized = true;
        } else if buf.spec().channels().count() != channels {
            continue;
        }
        scratch.resize(buf.samples_interleaved(), 0.0);
        buf.copy_to_slice_interleaved(&mut scratch);
        for s in &mut scratch {
            if !s.is_finite() {
                *s = 0.0;
            }
            raw_peak = raw_peak.max(f64::from(*s).abs());
        }
        if let Some(m) = meter.as_mut() {
            m.add_frames_f32(&scratch)
                .map_err(|e| format!("can't measure loudness ({e})"))?;
        }
        for frame in scratch.chunks_exact(channels) {
            if in_block == 0 {
                for b in &mut blocks {
                    b.push([f32::MAX, f32::MIN]);
                }
            }
            for (c, s) in frame.iter().enumerate() {
                let p = blocks[c].last_mut().expect("pushed above");
                p[0] = p[0].min(*s);
                p[1] = p[1].max(*s);
            }
            in_block = (in_block + 1) % BLOCK;
        }
        let packet_frames = (scratch.len() / channels) as u64;
        frames = frames
            .checked_add(packet_frames)
            .filter(|&f| f <= MAX_AUDIO_FRAMES)
            .ok_or_else(|| "this sound file is too long to decode".to_owned())?;
        if let Some(k) = kept.as_mut() {
            if k.len().saturating_add(scratch.len()) > MAX_WAV_SAMPLES {
                return Err("this sound file is too long to convert".into());
            }
            k.extend_from_slice(&scratch);
        }
    }
    if rate == 0 || channels == 0 {
        return Err("this file has no sound in it".into());
    }
    let ch_u16 = u16::try_from(channels).map_err(|_| "too many audio channels".to_owned())?;
    let meter_peak = meter.as_ref().map_or(0.0, |m| {
        (0..channels as u32)
            .filter_map(|c| m.sample_peak(c).ok())
            .fold(0.0, f64::max)
    });
    let peak = meter_peak.max(raw_peak);
    let loudness = meter
        .as_ref()
        .and_then(|m| m.loudness_global().ok())
        .filter(|l| l.is_finite());
    Ok(Decoded {
        info: AudioInfo {
            format: container,
            codec,
            sample_rate: rate,
            channels: ch_u16,
            bits_per_sample: params.bits_per_sample,
            frames,
            duration: frames as f64 / f64::from(rate),
            peak_dbfs: (peak > 0.0).then(|| 20.0 * peak.log10()),
            loudness_lufs: loudness,
            peaks: blocks.iter().map(|b| bucket(b)).collect(),
        },
        samples: kept,
    })
}

/// Folds per-block min / max pairs into at most [`WAVE_BUCKETS`].
fn bucket(blocks: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let n = blocks.len().min(WAVE_BUCKETS);
    (0..n)
        .map(|i| {
            let (a, b) = (
                i * blocks.len() / n,
                ((i + 1) * blocks.len() / n).max(i * blocks.len() / n + 1),
            );
            blocks[a..b].iter().fold([f32::MAX, f32::MIN], |acc, p| {
                [acc[0].min(p[0]), acc[1].max(p[1])]
            })
        })
        .collect()
}

/// A 16-bit PCM WAV of `channels` sine waves, for tests.
#[cfg(any(test, feature = "test-util"))]
#[must_use]
pub fn sine_wav(rate: u32, channels: u16, seconds: f32, amplitude: f32) -> Vec<u8> {
    let frames = (rate as f32 * seconds) as usize;
    let mut samples = Vec::with_capacity(frames * usize::from(channels));
    for i in 0..frames {
        let s = amplitude * (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin();
        for _ in 0..channels {
            samples.push(s);
        }
    }
    let data_len = (samples.len() * 2) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

/// The same tone as a 16-bit big-endian AIFF, for tests.
#[cfg(test)]
fn sine_aiff(rate: u32, seconds: f32) -> Vec<u8> {
    let wav = sine_wav(rate, 1, seconds, 0.5);
    let pcm: Vec<u8> = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|[lo, hi]| [*hi, *lo])
        .collect();
    let frames = (pcm.len() / 2) as u32;
    // 80-bit extended float for the rate: exponent 16383 + 15 for 44100..65535.
    let mut ext = [0u8; 10];
    let exp = 16383 + 31 - rate.leading_zeros() as u16;
    ext[0..2].copy_from_slice(&exp.to_be_bytes());
    ext[2..6].copy_from_slice(&(rate << rate.leading_zeros()).to_be_bytes());
    let mut comm = Vec::new();
    comm.extend_from_slice(&1u16.to_be_bytes());
    comm.extend_from_slice(&frames.to_be_bytes());
    comm.extend_from_slice(&16u16.to_be_bytes());
    comm.extend_from_slice(&ext);
    let mut out = b"FORM".to_vec();
    let body_len = 4 + 8 + comm.len() + 8 + 8 + pcm.len();
    out.extend_from_slice(&(body_len as u32).to_be_bytes());
    out.extend_from_slice(b"AIFF");
    out.extend_from_slice(b"COMM");
    out.extend_from_slice(&(comm.len() as u32).to_be_bytes());
    out.extend(comm);
    out.extend_from_slice(b"SSND");
    out.extend_from_slice(&((8 + pcm.len()) as u32).to_be_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend(pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rate_length_peak_loudness_and_a_waveform() {
        let info = read_audio(sine_wav(48_000, 2, 2.0, 0.5), "wav").unwrap();
        assert_eq!(
            (info.format.as_str(), info.sample_rate, info.channels),
            ("Waveform Audio File Format", 48_000, 2)
        );
        assert_eq!(info.frames, 96_000);
        assert!((info.duration - 2.0).abs() < 1e-9);
        assert!(
            (info.peak_dbfs.unwrap() - -6.02).abs() < 0.05,
            "{:?}",
            info.peak_dbfs
        );
        let lufs = info.loudness_lufs.unwrap();
        assert!((-12.0..-6.0).contains(&lufs), "{lufs}");
        assert_eq!(info.peaks.len(), 2);
        assert_eq!(info.peaks[0].len(), 96_000usize.div_ceil(BLOCK));
        assert!(info.peaks[0].iter().all(|p| p[0] >= -0.51 && p[1] <= 0.51));

        let quiet = read_audio(sine_wav(44_100, 1, 2.0, 0.25), "wav").unwrap();
        assert!(quiet.loudness_lufs.unwrap() < lufs - 5.0);
        assert!(read_audio(b"not audio at all".to_vec(), "wav").is_err());
    }

    /// `wav` as 32-bit float, its samples `odd` from the first on where given.
    fn float_wav(wav: &[u8], odd: &[f32]) -> Vec<u8> {
        let mut out = wav[..44].to_vec();
        for (i, [lo, hi]) in wav[44..].as_chunks::<2>().0.iter().enumerate() {
            let s = f32::from(i16::from_le_bytes([*lo, *hi])) / 32768.0;
            out.extend_from_slice(&odd.get(i).copied().unwrap_or(s).to_le_bytes());
        }
        let rate = u32::from_le_bytes(out[24..28].try_into().unwrap());
        let data_len = (out.len() - 44) as u32;
        out[4..8].copy_from_slice(&(36 + data_len).to_le_bytes());
        out[20..22].copy_from_slice(&3u16.to_le_bytes());
        out[28..32].copy_from_slice(&(rate * 4).to_le_bytes());
        out[32..34].copy_from_slice(&4u16.to_le_bytes());
        out[34..36].copy_from_slice(&32u16.to_le_bytes());
        out[40..44].copy_from_slice(&data_len.to_le_bytes());
        out
    }

    #[test]
    fn samples_that_are_no_number_count_as_silence() {
        let wav = sine_wav(48_000, 1, 2.0, 0.5);
        let clean = read_audio(float_wav(&wav, &[]), "wav").unwrap();
        let odd = [f32::INFINITY, f32::NAN, f32::NEG_INFINITY];
        let info = read_audio(float_wav(&wav, &odd), "wav").unwrap();
        assert_eq!(info.frames, clean.frames);
        let near = |a: Option<f64>, b: Option<f64>| (a.unwrap() - b.unwrap()).abs() < 0.1;
        assert!(near(info.peak_dbfs, clean.peak_dbfs), "{info:?}");
        assert!(near(info.loudness_lufs, clean.loudness_lufs));
        assert!(info.peaks[0].iter().flatten().all(|p| p.is_finite()));
    }

    #[test]
    fn long_files_fold_into_the_bucket_count() {
        let info = read_audio(sine_wav(8_000, 1, 60.0, 0.9), "wav").unwrap();
        assert_eq!(info.peaks[0].len(), WAVE_BUCKETS);
    }

    #[test]
    fn decodes_aiff_and_reencodes_it_as_wav() {
        let aiff = sine_aiff(44_100, 1.0);
        let info = read_audio(aiff.clone(), "aiff").unwrap();
        assert_eq!(
            (info.format.as_str(), info.sample_rate, info.channels),
            ("Audio Interchange File Format", 44_100, 1)
        );
        assert_eq!(info.frames, 44_100);
        let wav = to_wav(aiff, "aiff").unwrap();
        let back = read_audio(wav, "wav").unwrap();
        assert_eq!((back.sample_rate, back.frames), (44_100, 44_100));
        assert!((back.peak_dbfs.unwrap() - info.peak_dbfs.unwrap()).abs() < 0.01);
    }

    #[test]
    fn high_sample_rate_keeps_blocks_and_computes_peak_when_ebur128_declines() {
        // 4_000_000 Hz is valid in WAV and rejected by EbuR128's rate limit.
        let wav = sine_wav(4_000_000, 1, 0.002, 0.5);
        let info = read_audio(wav, "wav").unwrap();
        assert_eq!(info.frames, 8_000);
        assert!(!info.peaks[0].is_empty());
        assert!(info.peak_dbfs.is_some());
    }
}
