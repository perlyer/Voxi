//! Crash-safe, append-only on-disk recording spool.

mod disk_budget;
mod journal;
mod recovery;
mod seal;
mod segment;

pub use disk_budget::{DiskBudget, DiskBudgetState, FreeSpaceProvider, GIB, MIB};
pub use recovery::{recover_all, RecoveredConversation, RecoveryState};
pub use seal::SealedConversation;
pub use segment::{
    AudioGap, CanonicalPcmBuffer, DurableFs, SegmentBoundary, SpoolStore, StdDurableFs,
    StorageError,
};
