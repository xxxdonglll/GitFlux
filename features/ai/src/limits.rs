//! Request budgets, in bytes unless noted.
pub const TITLE_CHARS: usize = 150;
pub const BODY: usize = 4096;
pub const CHUNK: usize = 48_000;
pub const PATCH: usize = CHUNK * 8;
pub const SUMMARY_GROUPS: usize = 16;
pub const BLOCKS: usize = 1024;
pub const ANSWER: usize = 65_536;
pub const REQUESTS: usize = 192;
pub const SESSION: usize = 24 * 1024 * 1024;
