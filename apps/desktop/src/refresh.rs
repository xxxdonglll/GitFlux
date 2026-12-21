//! File view scheduling. Row count and history limits are independent.
use std::time::Duration;
pub const ASYNC_ROWS: usize = 2_000;
pub const FILTER_DELAY: Duration = Duration::from_millis(32);
pub const WATCH_INTERVAL: Duration = Duration::from_millis(10);
pub const WATCH_BURST: usize = 16;
pub const WRITE_POLL: Duration = Duration::from_millis(40);
pub const RECONCILE_AFTER: Duration = Duration::from_secs(2);
pub const RAW_PREVIEW_BYTES: usize = 400;
