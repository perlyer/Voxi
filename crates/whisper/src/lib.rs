pub mod assets;
pub mod pipeline;
pub mod postprocess;
pub mod server;
pub mod sherpa;
pub mod vad;

pub use assets::{
    path_size_bytes, AsrEngine, AssetError, BackendMode, DownloadProgress, ModelFileSpec, ModelId,
    ModelSpec, PreflightIssue, PreflightReport, SherpaEngineAsset, WhisperAssets,
    WindowsEngineKind,
};
pub use pipeline::{
    transcribe_dual_track_flac, LiveTranscriber, PipelineError, TranscribeEngine,
    TranscribeOptions, TranscriptionProgress,
};
pub use postprocess::{
    apply_vocabulary, assemble_dialogue, clean_segment_text, default_speaker_label,
    format_timestamp_mm_ss, is_hallucination, render_json, render_markdown, strip_non_speech_tags,
};
pub use server::{RawWhisperSegment, ServerError, WhisperServer, WhisperServerManager};
pub use sherpa::{configure_sherpa_library_env, parse_sherpa_stdout, SherpaModelKind};
pub use vad::{
    decode_flac_to_16k_mono, downsample_48k_to_16k_mono, downsample_i16_48k_to_16k_mono,
    encode_wav_16k_mono, segment_speech, LiveVadTracker, SpeechSegment, VadConfig,
};
