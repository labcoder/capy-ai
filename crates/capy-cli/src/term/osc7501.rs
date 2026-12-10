//! Program Status Protocol (OSC 7501) encoder and bounded state tracker.
//!
//! Wire syntax: `ESC ] 7501 ; pair(:pair)* ESC \`

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::sanitize::sanitize_single_line;
use super::{OscPolicy, TermError};

/// Maximum number of path segments in a hierarchical OSC 7501 `id`.
pub const MAX_ID_SEGMENTS: usize = 8;

/// Maximum byte length of a hierarchical OSC 7501 `id`.
pub const MAX_ID_BYTES: usize = 128;

/// Maximum byte length of a single `id` segment or `app` identifier.
pub const MAX_SEGMENT_BYTES: usize = 32;

/// Hard cap on active OSC 7501 records per terminal (root + children).
pub const MAX_ACTIVE_RECORDS: usize = 32;

/// Program execution state reported via OSC 7501.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

impl StatusState {
    /// Wire value for the `state` key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Done => "done",
            Self::Blocked => "blocked",
            Self::Error => "error",
        }
    }
}

/// Blocker classification for `state=blocked` records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedKind {
    Permission,
    Question,
    Auth,
}

impl BlockedKind {
    /// Wire value for the `kind` key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Auth => "auth",
        }
    }
}

/// Controls which records a pane owns and publishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnershipMode {
    /// Single-thread pane (`capy attach`): publishes root + bounded child subagent records.
    Attach,
    /// Multi-thread dashboard (`capy tui`): publishes root summary only.
    Dashboard,
}

/// Validated hierarchical OSC 7501 record `id` (`segment ("/" segment)*`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StatusId(String);

impl StatusId {
    /// Parses and validates an OSC 7501 hierarchical `id`.
    ///
    /// Enforces `1..=8` segments, total length `<= 128` bytes, and each segment
    /// matching `[A-Za-z0-9_.+-]{1,32}`.
    pub fn parse(raw: &str) -> Result<Self, TermError> {
        if raw.is_empty() || raw.len() > MAX_ID_BYTES {
            return Err(TermError::InvalidStatusId(format!(
                "length must be 1..={MAX_ID_BYTES} bytes"
            )));
        }

        let mut count = 0usize;
        for segment in raw.split('/') {
            count += 1;
            if count > MAX_ID_SEGMENTS {
                return Err(TermError::InvalidStatusId(format!(
                    "exceeds maximum of {MAX_ID_SEGMENTS} segments"
                )));
            }
            if !is_valid_token(segment, MAX_SEGMENT_BYTES) {
                return Err(TermError::InvalidStatusId(format!(
                    "invalid segment {segment:?}"
                )));
            }
        }

        Ok(Self(raw.to_owned()))
    }

    /// Returns the validated `id` string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_valid_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
}

fn validate_app(app: &str) -> Result<&str, TermError> {
    if is_valid_token(app, MAX_SEGMENT_BYTES) {
        Ok(app)
    } else {
        Err(TermError::InvalidAppId(app.to_owned()))
    }
}

/// One OSC 7501 status record (either the root record or a child record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRecord {
    pub id: Option<StatusId>,
    pub state: StatusState,
    pub kind: Option<BlockedKind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

impl StatusRecord {
    /// Creates a root record (`id = None`).
    pub fn root(state: StatusState) -> Self {
        Self {
            id: None,
            state,
            kind: None,
            progress: None,
            app: None,
            title: None,
            msg: None,
        }
    }

    /// Creates a child record addressed by `id`.
    pub fn child(id: StatusId, state: StatusState) -> Self {
        Self {
            id: Some(id),
            state,
            kind: None,
            progress: None,
            app: None,
            title: None,
            msg: None,
        }
    }

    /// Sets the blocker kind (emitted when `state == StatusState::Blocked`).
    #[must_use]
    pub fn with_kind(mut self, kind: BlockedKind) -> Self {
        self.kind = Some(kind);
        self
    }

    /// Sets percentage progress (`0..=100`, emitted when `working` or `blocked`).
    #[must_use]
    pub fn with_progress(mut self, progress: u8) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Sets the stable `app` identifier (e.g. `"capy"`).
    #[must_use]
    pub fn with_app(mut self, app: impl Into<String>) -> Self {
        self.app = Some(app.into());
        self
    }

    /// Sets the human-readable `title` (sanitized and Base64-encoded on emit).
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the single-line `msg` (sanitized and Base64-encoded on emit;
    /// omitted on `Blocked` records unless explicitly enabled for privacy).
    #[must_use]
    pub fn with_msg(mut self, msg: impl Into<String>) -> Self {
        self.msg = Some(msg.into());
        self
    }
}

/// Encodes a single OSC 7501 record.
///
/// Returns `Ok(None)` when `policy` is disabled. When `state == StatusState::Blocked`
/// and `include_ask_text` is `false`, `msg` is omitted so sensitive ask bodies
/// are not exposed to terminal logs or notifications by default.
pub fn encode_record(
    record: &StatusRecord,
    include_ask_text: bool,
    policy: OscPolicy,
) -> Result<Option<String>, TermError> {
    if let Some(progress) = record.progress
        && progress > 100
    {
        return Err(TermError::InvalidProgress(progress));
    }
    if let Some(app) = &record.app {
        validate_app(app)?;
    }

    if !policy.is_enabled() {
        return Ok(None);
    }

    let mut pairs = Vec::with_capacity(7);
    pairs.push(format!("state={}", record.state.as_str()));

    if let Some(id) = &record.id {
        pairs.push(format!("id={}", id.as_str()));
    }

    if record.state == StatusState::Blocked
        && let Some(kind) = record.kind
    {
        pairs.push(format!("kind={}", kind.as_str()));
    }

    if matches!(record.state, StatusState::Working | StatusState::Blocked)
        && let Some(progress) = record.progress
    {
        pairs.push(format!("progress={progress}"));
    }

    if let Some(app) = &record.app {
        pairs.push(format!("app={app}"));
    }

    if let Some(title) = &record.title {
        let clean = sanitize_single_line(title);
        if !clean.is_empty() {
            pairs.push(format!("title={}", STANDARD.encode(clean.as_bytes())));
        }
    }

    let allow_msg = record.state != StatusState::Blocked || include_ask_text;
    if allow_msg && let Some(msg) = &record.msg {
        let clean = sanitize_single_line(msg);
        if !clean.is_empty() {
            pairs.push(format!("msg={}", STANDARD.encode(clean.as_bytes())));
        }
    }

    Ok(Some(format!("\x1b]7501;{}\x1b\\", pairs.join(":"))))
}

/// Encodes an OSC 7501 `state=clear` sequence for the root (all records) or one subtree.
pub fn encode_clear(id: Option<&StatusId>, policy: OscPolicy) -> Option<String> {
    if !policy.is_enabled() {
        return None;
    }
    match id {
        Some(id) => Some(format!("\x1b]7501;state=clear:id={}\x1b\\", id.as_str())),
        None => Some("\x1b]7501;state=clear\x1b\\".to_owned()),
    }
}

/// Stateful OSC 7501 emitter enforcing ownership mode, the 32-record cap,
/// privacy redaction, change-only diffing, and stale-child cleanup.
#[derive(Debug, Clone)]
pub struct StatusTracker {
    mode: OwnershipMode,
    policy: OscPolicy,
    include_ask_text: bool,
    active: BTreeMap<Option<String>, String>,
}

impl StatusTracker {
    /// Creates a new tracker with privacy redaction enabled (`include_ask_text = false`).
    pub fn new(mode: OwnershipMode, policy: OscPolicy) -> Self {
        Self {
            mode,
            policy,
            include_ask_text: false,
            active: BTreeMap::new(),
        }
    }

    /// Controls whether `msg` is emitted on `StatusState::Blocked` records.
    #[must_use]
    pub fn with_include_ask_text(mut self, include: bool) -> Self {
        self.include_ask_text = include;
        self
    }

    /// Returns the number of active records currently tracked on the terminal.
    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    /// Diffs `root` and `children` against previously emitted state and returns
    /// only the OSC 7501 sequences needed to update changed records and clear
    /// stale children.
    pub fn sync(
        &mut self,
        root: &StatusRecord,
        children: &[StatusRecord],
    ) -> Result<Vec<String>, TermError> {
        if root.id.is_some() {
            return Err(TermError::InvalidStatusId(
                "root record must not carry an id".to_owned(),
            ));
        }

        let root_seq = encode_record(root, self.include_ask_text, self.policy)?;
        let mut desired: BTreeMap<Option<String>, String> = BTreeMap::new();
        if let Some(seq) = root_seq {
            desired.insert(None, seq);
        }

        if self.mode == OwnershipMode::Attach {
            for child in children {
                let Some(id) = &child.id else {
                    return Err(TermError::InvalidStatusId(
                        "child record requires an id".to_owned(),
                    ));
                };
                let seq = encode_record(child, self.include_ask_text, self.policy)?;
                let key = Some(id.as_str().to_owned());
                let active_len = desired.len();
                match desired.entry(key) {
                    Entry::Occupied(mut entry) => {
                        if let Some(seq) = seq {
                            entry.insert(seq);
                        }
                    }
                    Entry::Vacant(entry) => {
                        if active_len < MAX_ACTIVE_RECORDS
                            && let Some(seq) = seq
                        {
                            entry.insert(seq);
                        }
                    }
                }
            }
        }

        if !self.policy.is_enabled() {
            self.active.clear();
            return Ok(Vec::new());
        }

        let mut emitted = Vec::new();
        let mut cleared_prefixes: BTreeSet<String> = BTreeSet::new();

        for old_key in self.active.keys() {
            let Some(old_id) = old_key.as_ref() else {
                continue;
            };
            if desired.contains_key(old_key) {
                continue;
            }
            if is_covered_by_cleared_ancestor(old_id, &cleared_prefixes) {
                continue;
            }
            if let Ok(parsed) = StatusId::parse(old_id)
                && let Some(clear_seq) = encode_clear(Some(&parsed), self.policy)
            {
                emitted.push(clear_seq);
                cleared_prefixes.insert(old_id.clone());
            }
        }

        for (key, seq) in &desired {
            if self.active.get(key) != Some(seq) {
                emitted.push(seq.clone());
            }
        }

        self.active = desired;
        Ok(emitted)
    }

    /// Clears all tracked records on the terminal.
    pub fn clear_all(&mut self) -> Option<String> {
        self.active.clear();
        encode_clear(None, self.policy)
    }
}

fn is_covered_by_cleared_ancestor(id: &str, cleared: &BTreeSet<String>) -> bool {
    cleared.iter().any(|prefix| {
        id.len() > prefix.len() && id.starts_with(prefix) && id.as_bytes()[prefix.len()] == b'/'
    })
}
