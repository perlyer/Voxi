use std::{
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, SyncSender},
        Arc,
    },
    thread::{self, JoinHandle},
};

use voxi_domain::{TrackRole, TranscriptTurn};

use crate::{
    assets::BackendMode,
    postprocess::{assemble_dialogue, clean_segment_text, default_speaker_label},
    server::{ServerError, WhisperServerManager},
    sherpa::{self, SherpaModelKind},
    vad::{
        decode_flac_to_16k_mono, encode_wav_16k_mono, segment_speech, LiveVadTracker,
        SpeechSegment, VadConfig,
    },
};

const SHERPA_BATCH_SIZE: usize = 12;

#[derive(Clone, Debug)]
pub enum TranscribeEngine {
    Whisper {
        server_path: PathBuf,
        model_path: PathBuf,
        backend: BackendMode,
        language: String,
    },
    Sherpa {
        binary_path: PathBuf,
        model: SherpaModelKind,
        threads: usize,
    },
}

#[derive(Clone, Debug)]
pub struct TranscribeOptions {
    pub engine: TranscribeEngine,
    pub vocabulary: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TranscriptionProgress {
    pub stage_label: String,
    pub completed_segments: u32,
    pub total_segments: u32,
}

#[derive(Debug)]
pub enum PipelineError {
    Io(std::io::Error),
    Server(ServerError),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "audio decode failed: {err}"),
            Self::Server(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<std::io::Error> for PipelineError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<ServerError> for PipelineError {
    fn from(value: ServerError) -> Self {
        Self::Server(value)
    }
}

/// Runs post-call VAD + local ASR transcription (`whisper-server` or `sherpa-onnx`) on `microphone.flac` and `system.flac`.
pub fn transcribe_dual_track_flac<F>(
    manager: &WhisperServerManager,
    mic_flac: &Path,
    sys_flac: &Path,
    options: &TranscribeOptions,
    mut on_progress: F,
) -> Result<Vec<TranscriptTurn>, PipelineError>
where
    F: FnMut(TranscriptionProgress),
{
    on_progress(TranscriptionProgress {
        stage_label: "Preparing audio...".to_owned(),
        completed_segments: 0,
        total_segments: 1,
    });

    let (mic_pcm, _) = decode_flac_to_16k_mono(mic_flac)?;
    let (sys_pcm, _) = decode_flac_to_16k_mono(sys_flac)?;

    let vad = VadConfig::default();
    let mic_segments = segment_speech(&mic_pcm, vad);
    let sys_segments = segment_speech(&sys_pcm, vad);

    let total_segments = (mic_segments.len() + sys_segments.len()) as u32;
    if total_segments == 0 {
        return Ok(Vec::new());
    }

    let mut raw_turns = Vec::new();
    let mut completed = 0_u32;

    let mut work: Vec<(TrackRole, SpeechSegment)> = mic_segments
        .into_iter()
        .map(|s| (TrackRole::Microphone, s))
        .chain(sys_segments.into_iter().map(|s| (TrackRole::System, s)))
        .collect();
    work.sort_by_key(|(_, seg)| seg.start_ms);

    match &options.engine {
        TranscribeEngine::Whisper {
            server_path,
            model_path,
            backend,
            language,
        } => {
            for (track, segment) in work {
                on_progress(TranscriptionProgress {
                    stage_label: "Transcribing speech...".to_owned(),
                    completed_segments: completed,
                    total_segments,
                });
                let wav = encode_wav_16k_mono(&segment.pcm);
                let decoded =
                    manager.transcribe_wav(server_path, model_path, *backend, wav, language)?;
                for item in decoded {
                    if item.no_speech_prob > 0.8 {
                        continue;
                    }
                    if let Some(text) = clean_segment_text(&item.text, &options.vocabulary) {
                        let start_ms = segment.start_ms + item.start_ms;
                        let end_ms = (segment.start_ms + item.end_ms).max(start_ms + 100);
                        raw_turns.push(TranscriptTurn {
                            start_ms,
                            end_ms,
                            speaker: default_speaker_label(track).to_owned(),
                            track,
                            text,
                        });
                    }
                }
                completed += 1;
            }
        }
        TranscribeEngine::Sherpa {
            binary_path,
            model,
            threads,
        } => {
            for batch in work.chunks(SHERPA_BATCH_SIZE) {
                on_progress(TranscriptionProgress {
                    stage_label: "Transcribing speech (GigaAM)...".to_owned(),
                    completed_segments: completed,
                    total_segments,
                });
                let wavs: Vec<Vec<u8>> = batch
                    .iter()
                    .map(|(_, seg)| encode_wav_16k_mono(&seg.pcm))
                    .collect();
                let texts = sherpa::transcribe_wav_batch(binary_path, model, &wavs, *threads)?;
                for ((track, segment), raw_text) in batch.iter().zip(texts) {
                    if let Some(text) = clean_segment_text(&raw_text, &options.vocabulary) {
                        raw_turns.push(TranscriptTurn {
                            start_ms: segment.start_ms,
                            end_ms: segment.end_ms.max(segment.start_ms + 100),
                            speaker: default_speaker_label(*track).to_owned(),
                            track: *track,
                            text,
                        });
                    }
                }
                completed += batch.len() as u32;
            }
        }
    }

    on_progress(TranscriptionProgress {
        stage_label: "Finalizing transcript...".to_owned(),
        completed_segments: total_segments,
        total_segments,
    });

    Ok(assemble_dialogue(raw_turns))
}

enum LiveMsg {
    Audio { track: TrackRole, samples: Vec<f32> },
    Finish,
}

/// Real-time background transcriber fed by non-blocking PCM frames during a call.
pub struct LiveTranscriber {
    tx: SyncSender<LiveMsg>,
    handle: Option<JoinHandle<Result<Vec<TranscriptTurn>, PipelineError>>>,
}

impl LiveTranscriber {
    pub fn start<F>(
        manager: WhisperServerManager,
        options: TranscribeOptions,
        mut on_turn: F,
    ) -> Self
    where
        F: FnMut(TranscriptTurn) + Send + 'static,
    {
        let (tx, rx) = mpsc::sync_channel::<LiveMsg>(512);
        let handle = thread::Builder::new()
            .name("voxi-live-asr".to_owned())
            .spawn(move || -> Result<Vec<TranscriptTurn>, PipelineError> {
                let vad = VadConfig {
                    min_silence_ms: 600,
                    max_segment_ms: 15_000,
                    ..VadConfig::default()
                };
                let mut mic_vad = LiveVadTracker::new(vad);
                let mut sys_vad = LiveVadTracker::new(vad);
                let mut collected = Vec::new();

                let mut process_segment = |track: TrackRole,
                                           seg: SpeechSegment|
                 -> Result<(), PipelineError> {
                    let wav = encode_wav_16k_mono(&seg.pcm);
                    match &options.engine {
                        TranscribeEngine::Whisper {
                            server_path,
                            model_path,
                            backend,
                            language,
                        } => {
                            let segments = manager.transcribe_wav(
                                server_path,
                                model_path,
                                *backend,
                                wav,
                                language,
                            )?;
                            for item in segments {
                                if item.no_speech_prob > 0.8 {
                                    continue;
                                }
                                if let Some(text) =
                                    clean_segment_text(&item.text, &options.vocabulary)
                                {
                                    let turn = TranscriptTurn {
                                        start_ms: seg.start_ms + item.start_ms,
                                        end_ms: (seg.start_ms + item.end_ms)
                                            .max(seg.start_ms + 100),
                                        speaker: default_speaker_label(track).to_owned(),
                                        track,
                                        text,
                                    };
                                    on_turn(turn.clone());
                                    collected.push(turn);
                                }
                            }
                        }
                        TranscribeEngine::Sherpa {
                            binary_path,
                            model,
                            threads,
                        } => {
                            let texts =
                                sherpa::transcribe_wav_batch(binary_path, model, &[wav], *threads)?;
                            if let Some(raw_text) = texts.into_iter().next() {
                                if let Some(text) =
                                    clean_segment_text(&raw_text, &options.vocabulary)
                                {
                                    let turn = TranscriptTurn {
                                        start_ms: seg.start_ms,
                                        end_ms: seg.end_ms.max(seg.start_ms + 100),
                                        speaker: default_speaker_label(track).to_owned(),
                                        track,
                                        text,
                                    };
                                    on_turn(turn.clone());
                                    collected.push(turn);
                                }
                            }
                        }
                    }
                    Ok(())
                };

                while let Ok(msg) = rx.recv() {
                    match msg {
                        LiveMsg::Audio { track, samples } => {
                            let segments = match track {
                                TrackRole::Microphone => mic_vad.push_48k_pcm(&samples, 1),
                                TrackRole::System => sys_vad.push_48k_pcm(&samples, 2),
                            };
                            for seg in segments {
                                process_segment(track, seg)?;
                            }
                        }
                        LiveMsg::Finish => break,
                    }
                }

                for (track, opt) in [
                    (TrackRole::Microphone, mic_vad.flush()),
                    (TrackRole::System, sys_vad.flush()),
                ] {
                    if let Some(seg) = opt {
                        process_segment(track, seg)?;
                    }
                }

                Ok(assemble_dialogue(collected))
            })
            .expect("spawn live asr thread");

        Self {
            tx,
            handle: Some(handle),
        }
    }

    pub fn try_push_audio(&self, track: TrackRole, samples: &[f32]) {
        let _ = self.tx.try_send(LiveMsg::Audio {
            track,
            samples: samples.to_vec(),
        });
    }

    pub fn finish(mut self) -> Result<Vec<TranscriptTurn>, PipelineError> {
        let _ = self.tx.send(LiveMsg::Finish);
        if let Some(handle) = self.handle.take() {
            return handle
                .join()
                .map_err(|_| ServerError::Http("live worker panicked".to_owned()))?;
        }
        Ok(Vec::new())
    }
}

/// Helper to create a shared `SyncSender`-backed audio tap closure.
pub fn live_tap_sender(
    transcriber: &Arc<std::sync::Mutex<Option<LiveTranscriber>>>,
) -> impl Fn(TrackRole, &[f32]) + Send + Sync + '_ {
    move |track, samples| {
        if let Ok(guard) = transcriber.lock() {
            if let Some(live) = guard.as_ref() {
                live.try_push_audio(track, samples);
            }
        }
    }
}
