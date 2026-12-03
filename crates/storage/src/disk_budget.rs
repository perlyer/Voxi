use std::io;

pub const GIB: u64 = 1024 * 1024 * 1024;
pub const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiskBudgetState {
    Healthy,
    Warning,
    Stop,
}

/// Policy intentionally uses strict lower-than comparisons at both thresholds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskBudget {
    pub free_bytes: u64,
}

pub trait FreeSpaceProvider {
    fn free_bytes(&self) -> io::Result<u64>;
}

impl DiskBudget {
    pub const WARNING_BYTES: u64 = 5 * GIB;
    pub const STOP_BYTES: u64 = 512 * MIB;
    pub fn new(free_bytes: u64) -> Self {
        Self { free_bytes }
    }
    pub fn state(self) -> DiskBudgetState {
        if self.free_bytes < Self::STOP_BYTES {
            DiskBudgetState::Stop
        } else if self.free_bytes < Self::WARNING_BYTES {
            DiskBudgetState::Warning
        } else {
            DiskBudgetState::Healthy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_budget_boundaries_are_stable() {
        assert_eq!(
            DiskBudget::new(5 * GIB - 1).state(),
            DiskBudgetState::Warning
        );
        assert_eq!(DiskBudget::new(5 * GIB).state(), DiskBudgetState::Healthy);
        assert_eq!(
            DiskBudget::new(512 * MIB - 1).state(),
            DiskBudgetState::Stop
        );
        assert_eq!(DiskBudget::new(512 * MIB).state(), DiskBudgetState::Warning);
    }
}
