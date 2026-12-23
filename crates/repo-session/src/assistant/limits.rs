//! Bound work and disk use independently for each conflict operation.
use std::time::Duration;
pub const FILE_BYTES: usize = 8 * 1024 * 1024;
pub const PREVIEW_FILE_BYTES: usize = 32 * 1024 * 1024;
pub const INPUT_BYTES: usize = 256 * 1024 * 1024;
pub const BATCH_FILES: usize = 32;
pub const MAX_ROUNDS: usize = 32;
pub const MESSAGE_BYTES: usize = 1024 * 1024;
pub const LOOKUP_FILE_BYTES: usize = 2 * 1024 * 1024;
pub const LOOKUP_TOTAL_BYTES: usize = 12 * 1024 * 1024;
pub const VALIDATION_TIMEOUT: Duration = Duration::from_secs(90);
pub const VALIDATION_FILES: usize = 30_000;
pub const VALIDATION_BYTES: usize = 256 * 1024 * 1024;
