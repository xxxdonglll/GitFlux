//! Plain requests only. The transport resolves and freezes endpoints before confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncRequest {
    Fetch {
        remote: String,
        tags: bool,
    },
    Pull {
        branch: String,
        upstream: String,
    },
    Push {
        branch: String,
        upstream: String,
        lease: bool,
    },
    Publish {
        branch: String,
        remote: String,
        destination: String,
    },
    PushTag {
        remote: String,
        tag: String,
    },
    SetUrl {
        remote: String,
        url: String,
    },
    Remove {
        remote: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integration {
    Merge,
    Rebase,
}
