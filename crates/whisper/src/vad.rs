use std::{fs::File, io, path::Path};

pub const WHISPER_SAMPLE_RATE: usize = 16_000;
pub const CAPTURE_SAMPLE_RATE: usize = 48_000;
const FRAME_SAMPLES_16K: usize = 320; // 20ms @ 16kHz
const FRAME_MS: u64 = 20;

#[derive(Clone, Copy, Debug)]
pub struct VadConfig {
    pub rms_threshold: f32,
    pub min_speech_ms: u64,
    pub min_silence_ms: u64,
    pub pad_ms: u64,
    pub max_segment_ms: u64,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            rms_threshold: 0.012,
            min_speech_ms: 250,
            min_silence_ms: 550,
            pad_ms: 200,
            max_segment_ms: 25_000,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpeechSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub pcm: Vec<i16>,
}

/// Downsamples interleaved `f32` PCM from 48 kHz (any channel count) to 16 kHz mono `i16`.
pub fn downsample_48k_to_16k_mono(samples: &[f32], channels: usize) -> Vec<i16> {
    if channels == 0 || samples.is_empty() {
        return Vec::new();
    }
    let frames = samples.len() / channels;
    let out_len = frames / 3;
    let mut out = Vec::with_capacity(out_len);
    for idx in 0..out_len {
        let mut acc = 0.0_f32;
        for step in 0..3 {
            let base = (idx * 3 + step) * channels;
            let mut ch_sum = 0.0_f32;
            for ch in 0..channels {
                ch_sum += samples[base + ch];
            }
            acc += ch_sum / channels as f32;
        }
        let mono = (acc / 3.0).clamp(-1.0, 1.0);
        out.push((mono * i16::MAX as f32).round() as i16);
    }
    out
}

/// Downsamples interleaved `i16` PCM from 48 kHz to 16 kHz mono `i16`.
pub fn downsample_i16_48k_to_16k_mono(samples: &[i16], channels: usize) -> Vec<i16> {
    if channels == 0 || samples.is_empty() {
        return Vec::new();
    }
    let frames = samples.len() / channels;
    let out_len = frames / 3;
    let mut out = Vec::with_capacity(out_len);
    for idx in 0..out_len {
        let mut acc = 0_i64;
        for step in 0..3 {
            let base = (idx * 3 + step) * channels;
            let mut ch_sum = 0_i64;
            for ch in 0..channels {
                ch_sum += i64::from(samples[base + ch]);
            }
            acc += ch_sum / channels as i64;
        }
        let val = (acc / 3).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        out.push(val);
    }
    out
}

/// Decodes a FLAC file to 16 kHz mono `i16` PCM and returns `(pcm_16k, duration_ms)`.
pub fn decode_flac_to_16k_mono(path: &Path) -> Result<(Vec<i16>, u64), io::Error> {
    let file = File::open(path)?;
    let mut reader =
        claxon::FlacReader::new(file).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let info = reader.streaminfo();
    let channels = info.channels as usize;
    let sample_rate = info.sample_rate as usize;
    if channels == 0 || sample_rate == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid FLAC stream info",
        ));
    }

    let total_samples = info.samples.unwrap_or(0) as usize;
    let mut interleaved_i16 = Vec::with_capacity(total_samples * channels);
    let shift = info.bits_per_sample.saturating_sub(16);
    for sample in reader.samples() {
        let raw = sample.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let scaled = if shift > 0 { raw >> shift } else { raw };
        interleaved_i16.push(scaled.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16);
    }

    let duration_ms = ((interleaved_i16.len() / channels) as u64 * 1_000) / sample_rate as u64;
    let pcm_16k = if sample_rate == CAPTURE_SAMPLE_RATE {
        downsample_i16_48k_to_16k_mono(&interleaved_i16, channels)
    } else if sample_rate == WHISPER_SAMPLE_RATE && channels == 1 {
        interleaved_i16
    } else {
        resample_linear_i16_to_16k_mono(&interleaved_i16, channels, sample_rate)
    };
    Ok((pcm_16k, duration_ms))
}

fn resample_linear_i16_to_16k_mono(samples: &[i16], channels: usize, src_rate: usize) -> Vec<i16> {
    let frames = samples.len() / channels;
    if frames == 0 {
        return Vec::new();
    }
    let mono: Vec<f32> = samples
        .chunks_exact(channels)
        .map(|frame| {
            let sum: i64 = frame.iter().map(|&s| i64::from(s)).sum();
            sum as f32 / (channels as f32 * i16::MAX as f32)
        })
        .collect();

    let out_len = ((frames as u64 * WHISPER_SAMPLE_RATE as u64) / src_rate as u64) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) * (src_rate as f64) / (WHISPER_SAMPLE_RATE as f64);
        let lo = (src_pos.floor() as usize).min(mono.len() - 1);
        let hi = (lo + 1).min(mono.len() - 1);
        let frac = (src_pos - lo as f64) as f32;
        let v = mono[lo] * (1.0 - frac) + mono[hi] * frac;
        out.push((v.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16);
    }
    out
}

/// Encodes 16 kHz mono `i16` PCM into a standard 44-byte RIFF/WAVE payload.
pub fn encode_wav_16k_mono(pcm: &[i16]) -> Vec<u8> {
    let data_bytes = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&(WHISPER_SAMPLE_RATE as u32).to_le_bytes());
    out.extend_from_slice(&(WHISPER_SAMPLE_RATE as u32 * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in pcm {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn frame_rms_i16(frame: &[i16]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = frame
        .iter()
        .map(|&s| {
            let f = f64::from(s) / f64::from(i16::MAX);
            f * f
        })
        .sum();
    (sum_sq / frame.len() as f64).sqrt() as f32
}

/// Segments 16 kHz mono PCM into timestamped speech regions, skipping silence.
pub fn segment_speech(pcm_16k: &[i16], config: VadConfig) -> Vec<SpeechSegment> {
    if pcm_16k.is_empty() {
        return Vec::new();
    }
    let total_frames = pcm_16k.len() / FRAME_SAMPLES_16K;
    if total_frames == 0 {
        return Vec::new();
    }

    let min_speech_frames = (config.min_speech_ms / FRAME_MS).max(1) as usize;
    let min_silence_frames = (config.min_silence_ms / FRAME_MS).max(1) as usize;
    let pad_frames = (config.pad_ms / FRAME_MS) as usize;
    let max_segment_frames =
        (config.max_segment_ms / FRAME_MS).max(min_speech_frames as u64) as usize;

    let active: Vec<bool> = (0..total_frames)
        .map(|idx| {
            let start = idx * FRAME_SAMPLES_16K;
            frame_rms_i16(&pcm_16k[start..start + FRAME_SAMPLES_16K]) >= config.rms_threshold
        })
        .collect();

    let mut raw_spans: Vec<(usize, usize)> = Vec::new();
    let mut in_speech = false;
    let mut speech_start = 0_usize;
    let mut silence_run = 0_usize;

    for (idx, &is_active) in active.iter().enumerate() {
        if !in_speech {
            if is_active {
                in_speech = true;
                speech_start = idx;
                silence_run = 0;
            }
        } else if is_active {
            silence_run = 0;
            if idx - speech_start + 1 >= max_segment_frames {
                raw_spans.push((speech_start, idx + 1));
                in_speech = false;
            }
        } else {
            silence_run += 1;
            if silence_run >= min_silence_frames {
                let end = idx + 1 - silence_run;
                if end.saturating_sub(speech_start) >= min_speech_frames {
                    raw_spans.push((speech_start, end));
                }
                in_speech = false;
                silence_run = 0;
            }
        }
    }

    if in_speech {
        let end = total_frames - silence_run;
        if end.saturating_sub(speech_start) >= min_speech_frames {
            raw_spans.push((speech_start, end));
        }
    }

    let mut segments = Vec::with_capacity(raw_spans.len());
    for (start_frame, end_frame) in raw_spans {
        let padded_start = start_frame.saturating_sub(pad_frames);
        let padded_end = (end_frame + pad_frames).min(total_frames);
        let start_sample = padded_start * FRAME_SAMPLES_16K;
        let end_sample = (padded_end * FRAME_SAMPLES_16K).min(pcm_16k.len());
        segments.push(SpeechSegment {
            start_ms: padded_start as u64 * FRAME_MS,
            end_ms: padded_end as u64 * FRAME_MS,
            pcm: pcm_16k[start_sample..end_sample].to_vec(),
        });
    }
    segments
}

/// Stateful per-track VAD for live streaming transcription during calls.
pub struct LiveVadTracker {
    config: VadConfig,
    pending_pcm: Vec<i16>,
    processed_frames: usize,
    pre_roll: Vec<Vec<i16>>,
    utterance_frames: Vec<i16>,
    utterance_start_frame: usize,
    in_speech: bool,
    silence_frames: usize,
}

impl LiveVadTracker {
    pub fn new(config: VadConfig) -> Self {
        Self {
            config,
            pending_pcm: Vec::new(),
            processed_frames: 0,
            pre_roll: Vec::new(),
            utterance_frames: Vec::new(),
            utterance_start_frame: 0,
            in_speech: false,
            silence_frames: 0,
        }
    }

    pub fn push_48k_pcm(&mut self, samples: &[f32], channels: usize) -> Vec<SpeechSegment> {
        let downsampled = downsample_48k_to_16k_mono(samples, channels);
        self.push_16k_pcm(&downsampled)
    }

    pub fn push_16k_pcm(&mut self, samples_16k: &[i16]) -> Vec<SpeechSegment> {
        self.pending_pcm.extend_from_slice(samples_16k);
        let mut emitted = Vec::new();
        let pad_frames = (self.config.pad_ms / FRAME_MS).max(1) as usize;
        let min_speech_frames = (self.config.min_speech_ms / FRAME_MS).max(1) as usize;
        let min_silence_frames = (self.config.min_silence_ms / FRAME_MS).max(1) as usize;
        let max_frames =
            (self.config.max_segment_ms / FRAME_MS).max(min_speech_frames as u64) as usize;

        let mut offset = 0;
        while offset + FRAME_SAMPLES_16K <= self.pending_pcm.len() {
            let frame = &self.pending_pcm[offset..offset + FRAME_SAMPLES_16K];
            let active = frame_rms_i16(frame) >= self.config.rms_threshold;

            if !self.in_speech {
                if active {
                    self.in_speech = true;
                    self.silence_frames = 0;
                    let pre_count = self.pre_roll.len();
                    self.utterance_start_frame = self.processed_frames.saturating_sub(pre_count);
                    self.utterance_frames.clear();
                    for pre in self.pre_roll.drain(..) {
                        self.utterance_frames.extend_from_slice(&pre);
                    }
                    self.utterance_frames.extend_from_slice(frame);
                } else {
                    if self.pre_roll.len() >= pad_frames {
                        self.pre_roll.remove(0);
                    }
                    self.pre_roll.push(frame.to_vec());
                }
            } else {
                self.utterance_frames.extend_from_slice(frame);
                if active {
                    self.silence_frames = 0;
                } else {
                    self.silence_frames += 1;
                }

                let current_frames = self.utterance_frames.len() / FRAME_SAMPLES_16K;
                let reached_silence = self.silence_frames >= min_silence_frames;
                let reached_max = current_frames >= max_frames;

                if reached_silence || reached_max {
                    let speech_frames = current_frames.saturating_sub(self.silence_frames);
                    if speech_frames >= min_speech_frames {
                        let start_ms = self.utterance_start_frame as u64 * FRAME_MS;
                        let end_ms = (self.processed_frames + 1) as u64 * FRAME_MS;
                        emitted.push(SpeechSegment {
                            start_ms,
                            end_ms,
                            pcm: std::mem::take(&mut self.utterance_frames),
                        });
                    } else {
                        self.utterance_frames.clear();
                    }
                    self.in_speech = false;
                    self.silence_frames = 0;
                }
            }

            self.processed_frames += 1;
            offset += FRAME_SAMPLES_16K;
        }

        if offset > 0 {
            self.pending_pcm.drain(..offset);
        }
        emitted
    }

    pub fn flush(&mut self) -> Option<SpeechSegment> {
        let min_speech_samples =
            (self.config.min_speech_ms / FRAME_MS) as usize * FRAME_SAMPLES_16K;
        if self.in_speech && self.utterance_frames.len() >= min_speech_samples {
            let total_frames = self.utterance_frames.len() / FRAME_SAMPLES_16K;
            let start_ms = self.utterance_start_frame as u64 * FRAME_MS;
            let end_ms = start_ms + total_frames as u64 * FRAME_MS;
            self.in_speech = false;
            self.silence_frames = 0;
            return Some(SpeechSegment {
                start_ms,
                end_ms,
                pcm: std::mem::take(&mut self.utterance_frames),
            });
        }
        self.in_speech = false;
        self.utterance_frames.clear();
        self.pending_pcm.clear();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsamples_48k_stereo_to_16k_mono_exact_ratio() {
        // 3 stereo frames @ 48kHz = 6 f32 samples -> 1 mono sample @ 16kHz
        let input = vec![
            0.5, 0.5, 0.5, 0.5, 0.5, 0.5, -0.5, -0.5, -0.5, -0.5, -0.5, -0.5,
        ];
        let out = downsample_48k_to_16k_mono(&input, 2);
        assert_eq!(out.len(), 2);
        assert!(out[0] > 16000);
        assert!(out[1] < -16000);
    }

    #[test]
    fn encodes_valid_wav_header() {
        let wav = encode_wav_16k_mono(&[100, -100, 0]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 6);
    }

    #[test]
    fn vad_skips_silence_and_splits_two_utterances() {
        let mut pcm = vec![0_i16; 16_000]; // 1s silence
        pcm.extend(vec![10_000_i16; 8_000]); // 0.5s speech
        pcm.extend(vec![0_i16; 16_000]); // 1s silence
        pcm.extend(vec![12_000_i16; 8_000]); // 0.5s speech
        pcm.extend(vec![0_i16; 8_000]); // 0.5s silence

        let segments = segment_speech(&pcm, VadConfig::default());
        assert_eq!(segments.len(), 2);
        assert!(segments[0].start_ms >= 750 && segments[0].end_ms <= 1800);
        assert!(segments[1].start_ms >= 2250 && segments[1].end_ms <= 3300);

        let silence_only = vec![0_i16; 32_000];
        assert!(segment_speech(&silence_only, VadConfig::default()).is_empty());
    }

    #[test]
    fn live_vad_emits_on_silence_and_flush() {
        let mut tracker = LiveVadTracker::new(VadConfig {
            min_silence_ms: 400,
            max_segment_ms: 15_000,
            ..VadConfig::default()
        });
        assert!(tracker.push_16k_pcm(&vec![10_000_i16; 8_000]).is_empty());
        let emitted = tracker.push_16k_pcm(&vec![0_i16; 9_600]);
        assert_eq!(emitted.len(), 1);
        assert!(tracker.push_16k_pcm(&vec![9_000_i16; 6_400]).is_empty());
        assert!(tracker.flush().is_some());
    }
}
