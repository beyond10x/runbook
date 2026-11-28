//! A context a client uploads as a plain tar archive (`POST /daemon/commands/upload-context`).

/// The default of `context_upload_limit_bytes` of `runbook.toml`: the most bytes of the body of an upload.
pub const DEFAULT_LIMIT_BYTES: u64 = 64 << 20;

/// Why an upload was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The daemon could not keep the upload.
    Failed(String),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        "internal error"
    }
}
