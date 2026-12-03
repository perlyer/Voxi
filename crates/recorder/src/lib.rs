//! Recording orchestration over capture and the crash-safe spool.

mod materialize;
mod session;

pub use materialize::{
    materialize_dual_track, MaterializeError, MaterializedArtifact, MaterializedDualTrack,
};
pub use session::{
    LivePcmTap, RecordRequest, RecorderError, RecorderService, RecordingState, SealedConversation,
};
