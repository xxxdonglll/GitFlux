//! Limits common to provider transports. Each adapter owns its model budgets.
pub const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
pub const RESPONSE_BYTES: usize = 1024 * 1024;
