//! Independent bounds for authorization, metadata queries, and streaming.
use std::time::Duration;
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(240);
pub const CALLBACK_TIMEOUT: Duration = Duration::from_millis(500);
pub const METADATA_TIMEOUT: Duration = Duration::from_secs(20);
pub const METADATA_BYTES: usize = 2 * 1024 * 1024;
pub const GENERATION_TIMEOUT: Duration = Duration::from_secs(240);
pub const STREAM_BYTES: usize = 8 * 1024 * 1024;
