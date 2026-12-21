//! Metadata is small. Package downloads have a separate deadline.
use std::time::Duration;
pub const DOWNLOAD: Duration = Duration::from_secs(600);
pub const METADATA: Duration = Duration::from_secs(20);
pub const CONNECT: Duration = Duration::from_secs(10);
pub const READ: Duration = Duration::from_secs(25);
pub const METADATA_BYTES: u64 = 32 * 1024;
pub const BUFFER_BYTES: usize = 64 * 1024;
