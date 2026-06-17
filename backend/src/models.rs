//! Shared API request/response types (front-end facing).

use serde::{Deserialize, Serialize};

/// Resolved repository context.
#[derive(Debug, Clone, Serialize)]
pub struct RepoInfo {
    pub owner: String,
    pub name: String,
    pub default_branch: String,
}

impl RepoInfo {
    /// `owner/name` slug used for `gh --repo`.
    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

/// One inline comment to attach to a review (front-end -> backend -> GitHub).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DraftComment {
    pub path: String,
    pub line: u64,
    pub side: Side,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_side: Option<Side>,
    pub body: String,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum Side {
    Left,
    Right,
}

/// Verdict for submitting a review.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewEvent {
    Approve,
    RequestChanges,
    Comment,
    /// Leave the review pending (draft) — no `event` sent to GitHub.
    Pending,
}

/// Body of `POST /api/prs/:n/review`.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateReviewRequest {
    #[serde(default)]
    pub body: String,
    pub event: ReviewEvent,
    #[serde(default)]
    pub comments: Vec<DraftComment>,
    /// Head SHA the front end rendered against; used for stale detection.
    pub head_sha: String,
}

/// Body of `POST /api/prs/:n/review/:rid/submit`.
#[derive(Debug, Clone, Deserialize)]
pub struct SubmitReviewRequest {
    #[serde(default)]
    pub body: String,
    pub event: ReviewEvent,
}

/// Body of `POST /api/prs/:n/viewed` — toggle a hunk's local viewed state.
#[derive(Debug, Clone, Deserialize)]
pub struct ViewedRequest {
    pub file_path: String,
    pub content_hash: String,
    pub context_hash: String,
    pub viewed: bool,
    pub head_sha: String,
}

/// Body of `POST /api/prs/:n/comments/:cid/reply`.
#[derive(Debug, Clone, Deserialize)]
pub struct ReplyRequest {
    pub body: String,
}

/// Body of `PATCH /api/threads/:tid/resolve`.
#[derive(Debug, Clone, Deserialize)]
pub struct ResolveRequest {
    pub resolved: bool,
}
