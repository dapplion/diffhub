//! axum handlers. Each maps an HTTP route to one or more `gh` invocations, run with
//! the requesting user's OAuth token.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::auth::{AuthUser, DevUser, OauthConfig, Sessions};
use crate::diff;
use crate::gh;
use crate::hunk_key::{self, HunkKeys};
use crate::models::{
    CreateReviewRequest, ReplyRequest, ResolveRequest, ReviewEvent, SubmitReviewRequest,
    ViewedRequest,
};
use crate::store::Store;

/// Shared application state.
pub struct AppState {
    pub store: Store,
    pub sessions: Sessions,
    pub oauth: Option<OauthConfig>,
    pub http: reqwest::Client,
    /// Whether session cookies should carry the `Secure` flag (true in prod / HTTPS).
    pub cookie_secure: bool,
    /// Local-dev auth bypass (from `DEV_TOKEN`); `None` in production.
    pub dev: Option<DevUser>,
}

pub type SharedState = Arc<AppState>;

/// JSON error envelope with an HTTP status.
pub struct AppError {
    pub status: StatusCode,
    pub message: String,
}

impl AppError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, msg)
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        AppError::internal(e.to_string())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

type ApiResult = Result<Json<Value>, AppError>;

/// Resolve the `owner/repo` slug from `?repo=`. Required (no per-user default repo).
fn resolve_repo(params: &HashMap<String, String>) -> Result<String, AppError> {
    let repo = params
        .get("repo")
        .ok_or_else(|| AppError::bad_request("missing ?repo=owner/name"))?;
    gh::validate_repo(repo).map_err(|e| AppError::bad_request(e.to_string()))?;
    Ok(repo.clone())
}

// ---- handlers -----------------------------------------------------------

/// `GET /api/health` — liveness + whether OAuth is configured (public, no auth).
pub async fn health(State(state): State<SharedState>) -> ApiResult {
    Ok(Json(json!({
        "ok": true,
        "oauth_configured": state.oauth.is_some(),
    })))
}

/// `GET /api/repo` — resolve a repo's owner/name/default branch.
pub async fn repo(user: AuthUser, Query(params): Query<HashMap<String, String>>) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let out = gh::run(
        &user.token,
        &[
            "repo",
            "view",
            &slug,
            "--json",
            "owner,name,defaultBranchRef",
        ],
    )
    .await?;
    Ok(Json(gh_json(out)?))
}

/// `GET /api/prs` — open PRs for the repo.
pub async fn list_prs(user: AuthUser, Query(params): Query<HashMap<String, String>>) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let out = gh::run(
        &user.token,
        &[
            "pr", "list", "--repo", &slug, "--state", "open", "--limit", "100", "--json",
            "number,title,author,headRefName,baseRefName,updatedAt,isDraft,reviewDecision,mergeable",
        ],
    )
    .await?;
    Ok(Json(gh_json(out)?))
}

/// `GET /api/prs/:n` — PR metadata. Captures `headRefOid` for stale detection.
pub async fn get_pr(
    user: AuthUser,
    Path(n): Path<u64>,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let num = n.to_string();
    let out = gh::run(
        &user.token,
        &[
            "pr",
            "view",
            &num,
            "--repo",
            &slug,
            "--json",
            "number,title,body,author,state,headRefName,headRefOid,baseRefName,baseRefOid,\
             additions,deletions,changedFiles,reviewDecision,url,updatedAt",
        ],
    )
    .await?;
    Ok(Json(gh_json(out)?))
}

/// Split an `owner/repo` slug. Caller guarantees it passed `validate_repo`.
fn split_slug(slug: &str) -> (&str, &str) {
    slug.split_once('/').unwrap_or((slug, ""))
}

/// Fetch the current head SHA of a PR (for stale detection).
async fn head_oid(token: &str, slug: &str, n: u64) -> Result<String, AppError> {
    let num = n.to_string();
    let out = gh::run(
        token,
        &["pr", "view", &num, "--repo", slug, "--json", "headRefOid"],
    )
    .await?;
    let v = out.json()?;
    v.get("headRefOid")
        .and_then(|s| s.as_str())
        .map(str::to_string)
        .ok_or_else(|| AppError::internal("could not read headRefOid"))
}

/// Map a `gh api` non-zero exit to a sensible HTTP status using GitHub's stderr message.
fn gh_error(out: &gh::GhOutput) -> AppError {
    let msg = out.stderr.trim().to_string();
    let lower = msg.to_lowercase();
    let status = if lower.contains("pending review") {
        StatusCode::CONFLICT
    } else if lower.contains("not part of the diff") || lower.contains("422") {
        StatusCode::UNPROCESSABLE_ENTITY
    } else if lower.contains("rate limit") {
        StatusCode::TOO_MANY_REQUESTS
    } else {
        StatusCode::BAD_GATEWAY
    };
    AppError::new(
        status,
        if msg.is_empty() {
            "gh call failed".into()
        } else {
            msg
        },
    )
}

fn gh_json(out: gh::GhOutput) -> Result<Value, AppError> {
    if !out.ok() {
        return Err(gh_error(&out));
    }
    serde_json::from_str(&out.stdout)
        .map_err(|e| AppError::internal(format!("bad JSON from gh: {e}")))
}

/// `GET /api/prs/:n/diff` — parsed hunk model + content keys + per-user viewed-state.
pub async fn get_diff(
    State(state): State<SharedState>,
    user: AuthUser,
    Path(n): Path<u64>,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let path = format!("repos/{slug}/pulls/{n}/files?per_page=100");
    let out = gh::run(&user.token, &["api", "--paginate", &path]).await?;
    let files_json = gh_json(out)?;
    let files = diff::parse_files(&files_json)?;
    let head_sha = head_oid(&user.token, &slug, n).await.unwrap_or_default();

    let mut files_out = Vec::with_capacity(files.len());
    for f in &files {
        let keys = hunk_key::compute_file_keys(&f.path, &f.hunks);
        let mut hunks_out = Vec::with_capacity(f.hunks.len());
        for (h, k) in f.hunks.iter().zip(keys.iter()) {
            let view_state = state.store.resolve(&user.login, n, &f.path, k)?;
            let mut hv = serde_json::to_value(h).map_err(|e| AppError::internal(e.to_string()))?;
            let obj = hv.as_object_mut().unwrap();
            obj.insert("keys".into(), serde_json::to_value(k).unwrap());
            obj.insert(
                "view_state".into(),
                serde_json::to_value(view_state).unwrap(),
            );
            hunks_out.push(hv);
        }
        let mut fv = serde_json::to_value(f).map_err(|e| AppError::internal(e.to_string()))?;
        fv.as_object_mut()
            .unwrap()
            .insert("hunks".into(), Value::Array(hunks_out));
        files_out.push(fv);
    }

    Ok(Json(json!({ "head_sha": head_sha, "files": files_out })))
}

/// `GET /api/prs/:n/comments` — inline review comments merged with thread resolved state.
pub async fn get_comments(
    user: AuthUser,
    Path(n): Path<u64>,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let (owner, repo) = split_slug(&slug);

    let comments_path = format!("repos/{slug}/pulls/{n}/comments?per_page=100");
    let comments = gh_json(gh::run(&user.token, &["api", "--paginate", &comments_path]).await?)?;

    // Thread structure + resolved/outdated state is GraphQL-only.
    let query = r#"query($owner:String!,$repo:String!,$num:Int!){
        repository(owner:$owner,name:$repo){
          pullRequest(number:$num){
            reviewThreads(first:100){ nodes{
              id isResolved isOutdated
              comments(first:1){ nodes{ databaseId } }
            } }
          }
        }
      }"#;
    let num_arg = format!("num={n}");
    let owner_arg = format!("owner={owner}");
    let repo_arg = format!("repo={repo}");
    let threads_raw = gh::run(
        &user.token,
        &[
            "api",
            "graphql",
            "-f",
            &format!("query={query}"),
            "-f",
            &owner_arg,
            "-f",
            &repo_arg,
            "-F",
            &num_arg,
        ],
    )
    .await?;

    // Map first-comment databaseId -> {threadId, isResolved, isOutdated}.
    let mut by_root: HashMap<i64, Value> = HashMap::new();
    let threads = if threads_raw.ok() {
        let v: Value = serde_json::from_str(&threads_raw.stdout).unwrap_or(Value::Null);
        let nodes = v
            .pointer("/data/repository/pullRequest/reviewThreads/nodes")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        for t in &nodes {
            if let Some(db_id) = t
                .pointer("/comments/nodes/0/databaseId")
                .and_then(|x| x.as_i64())
            {
                by_root.insert(
                    db_id,
                    json!({
                        "thread_id": t.get("id"),
                        "is_resolved": t.get("isResolved"),
                        "is_outdated": t.get("isOutdated"),
                    }),
                );
            }
        }
        Value::Array(nodes)
    } else {
        Value::Array(vec![])
    };

    // Augment each REST comment that is a thread root with resolved/outdated state.
    let mut augmented = comments.as_array().cloned().unwrap_or_default();
    for c in &mut augmented {
        if let Some(id) = c.get("id").and_then(|x| x.as_i64())
            && let Some(meta) = by_root.get(&id)
        {
            let obj = c.as_object_mut().unwrap();
            obj.insert("thread".into(), meta.clone());
        }
    }

    Ok(Json(json!({ "comments": augmented, "threads": threads })))
}

/// `GET /api/prs/:n/reviews` — submitted review summaries / verdicts.
pub async fn get_reviews(
    user: AuthUser,
    Path(n): Path<u64>,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let path = format!("repos/{slug}/pulls/{n}/reviews?per_page=100");
    Ok(Json(gh_json(
        gh::run(&user.token, &["api", "--paginate", &path]).await?,
    )?))
}

/// Translate our verdict enum into the GitHub `event` string (None = leave pending).
fn event_str(e: ReviewEvent) -> Option<&'static str> {
    match e {
        ReviewEvent::Approve => Some("APPROVE"),
        ReviewEvent::RequestChanges => Some("REQUEST_CHANGES"),
        ReviewEvent::Comment => Some("COMMENT"),
        ReviewEvent::Pending => None,
    }
}

/// `POST /api/prs/:n/review` — create a review with inline comments + verdict.
/// Rejects with 409 if HEAD moved since the front end loaded the diff.
pub async fn create_review(
    user: AuthUser,
    Path(n): Path<u64>,
    Query(params): Query<HashMap<String, String>>,
    Json(req): Json<CreateReviewRequest>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    gh::validate_sha(&req.head_sha).map_err(|e| AppError::bad_request(e.to_string()))?;

    // Stale-diff guard.
    let current = head_oid(&user.token, &slug, n).await?;
    if current != req.head_sha {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            format!(
                "PR moved since load (was {}, now {current}); reload the diff",
                req.head_sha
            ),
        ));
    }

    let mut payload = json!({
        "commit_id": req.head_sha,
        "body": req.body,
        "comments": req.comments,
    });
    if let Some(ev) = event_str(req.event) {
        payload
            .as_object_mut()
            .unwrap()
            .insert("event".into(), json!(ev));
    }

    let path = format!("repos/{slug}/pulls/{n}/reviews");
    let out = gh::api_with_body(&user.token, "POST", &path, &payload).await?;
    Ok(Json(gh_json(out)?))
}

/// `POST /api/prs/:n/review/:rid/submit` — submit an existing pending review.
pub async fn submit_review(
    user: AuthUser,
    Path((n, rid)): Path<(u64, u64)>,
    Query(params): Query<HashMap<String, String>>,
    Json(req): Json<SubmitReviewRequest>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let event = event_str(req.event).unwrap_or("COMMENT");
    let payload = json!({ "event": event, "body": req.body });
    let path = format!("repos/{slug}/pulls/{n}/reviews/{rid}/events");
    Ok(Json(gh_json(
        gh::api_with_body(&user.token, "POST", &path, &payload).await?,
    )?))
}

/// `GET /api/prs/:n/pending` — the caller's existing pending review, if any.
pub async fn get_pending(
    user: AuthUser,
    Path(n): Path<u64>,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let path = format!("repos/{slug}/pulls/{n}/reviews?per_page=100");
    let reviews = gh_json(gh::run(&user.token, &["api", "--paginate", &path]).await?)?;
    let pending = reviews.as_array().and_then(|arr| {
        arr.iter().find(|r| {
            r.get("state").and_then(|s| s.as_str()) == Some("PENDING")
                && r.pointer("/user/login").and_then(|s| s.as_str()) == Some(user.login.as_str())
        })
    });
    Ok(Json(json!({ "pending": pending })))
}

/// `POST /api/prs/:n/comments/:cid/reply` — reply within an existing thread.
pub async fn reply_comment(
    user: AuthUser,
    Path((n, cid)): Path<(u64, u64)>,
    Query(params): Query<HashMap<String, String>>,
    Json(req): Json<ReplyRequest>,
) -> ApiResult {
    let slug = resolve_repo(&params)?;
    let payload = json!({ "body": req.body, "in_reply_to": cid });
    let path = format!("repos/{slug}/pulls/{n}/comments");
    Ok(Json(gh_json(
        gh::api_with_body(&user.token, "POST", &path, &payload).await?,
    )?))
}

/// `PATCH /api/threads/:tid/resolve` — resolve or unresolve a review thread (GraphQL).
pub async fn resolve_thread(
    user: AuthUser,
    Path(tid): Path<String>,
    Json(req): Json<ResolveRequest>,
) -> ApiResult {
    let mutation = if req.resolved {
        "mutation($tid:ID!){ resolveReviewThread(input:{threadId:$tid}){ thread{ id isResolved } } }"
    } else {
        "mutation($tid:ID!){ unresolveReviewThread(input:{threadId:$tid}){ thread{ id isResolved } } }"
    };
    let tid_arg = format!("tid={tid}");
    let out = gh::run(
        &user.token,
        &[
            "api",
            "graphql",
            "-f",
            &format!("query={mutation}"),
            "-f",
            &tid_arg,
        ],
    )
    .await?;
    Ok(Json(gh_json(out)?))
}

/// `POST /api/prs/:n/viewed` — toggle a hunk's per-user viewed state (no GitHub call).
pub async fn set_viewed(
    State(state): State<SharedState>,
    user: AuthUser,
    Path(n): Path<u64>,
    Json(req): Json<ViewedRequest>,
) -> ApiResult {
    let keys = HunkKeys {
        content_hash: req.content_hash,
        context_hash: req.context_hash,
        ambiguous_content: false,
    };
    state.store.set_viewed(
        &user.login,
        n,
        &req.file_path,
        &keys,
        req.viewed,
        &req.head_sha,
    )?;
    Ok(Json(json!({ "ok": true })))
}
