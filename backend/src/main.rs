mod diff;
mod gh;
mod hunk_key;
mod models;
mod routes;
mod store;

use std::sync::Arc;

use axum::Router;
use axum::routing::{get, patch, post};
use tower_http::cors::CorsLayer;

use models::RepoInfo;
use routes::{AppState, SharedState};
use store::Store;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    // Fail fast if gh is missing / unauthenticated.
    let login = gh::check_auth().await?;
    tracing::info!("authenticated as {login}");

    let default_repo = resolve_default_repo().await;
    if let Some(r) = &default_repo {
        tracing::info!("default repo: {} (branch {})", r.slug(), r.default_branch);
    } else {
        tracing::info!("no default repo resolved; clients must pass ?repo=owner/name");
    }

    // Viewed-state DB. Per machine policy, large/persistent data lives on /mnt/ssd.
    let db_path =
        std::env::var("DIFFHUB_DB").unwrap_or_else(|_| "/mnt/ssd/diffhub/viewed.db".to_string());
    if let Some(parent) = std::path::Path::new(&db_path).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let store = Store::open(std::path::Path::new(&db_path))?;
    tracing::info!("viewed-state db: {db_path}");

    let state: SharedState = Arc::new(AppState {
        default_repo,
        login,
        store,
    });

    let app = Router::new()
        .route("/api/health", get(routes::health))
        .route("/api/repo", get(routes::repo))
        .route("/api/prs", get(routes::list_prs))
        .route("/api/prs/{n}", get(routes::get_pr))
        .route("/api/prs/{n}/diff", get(routes::get_diff))
        .route("/api/prs/{n}/comments", get(routes::get_comments))
        .route("/api/prs/{n}/reviews", get(routes::get_reviews))
        .route("/api/prs/{n}/pending", get(routes::get_pending))
        .route("/api/prs/{n}/review", post(routes::create_review))
        .route(
            "/api/prs/{n}/review/{rid}/submit",
            post(routes::submit_review),
        )
        .route(
            "/api/prs/{n}/comments/{cid}/reply",
            post(routes::reply_comment),
        )
        .route("/api/prs/{n}/viewed", post(routes::set_viewed))
        .route("/api/threads/{tid}/resolve", patch(routes::resolve_thread))
        .layer(CorsLayer::permissive()) // local dev: Vite on a different port
        .with_state(state);

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8787);
    let addr = format!("127.0.0.1:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

/// Resolve the default repo from `PR_REVIEWER_REPO` (slug) or the launch-cwd's git remote.
async fn resolve_default_repo() -> Option<RepoInfo> {
    if let Ok(slug) = std::env::var("PR_REVIEWER_REPO")
        && gh::validate_repo(&slug).is_ok()
        && let Ok(out) = gh::run(&[
            "repo",
            "view",
            &slug,
            "--json",
            "owner,name,defaultBranchRef",
        ])
        .await
        && let Ok(v) = out.json()
    {
        return repo_info_from_json(&v);
    }
    // Fall back to the git remote of the current working directory.
    let out = gh::run(&["repo", "view", "--json", "owner,name,defaultBranchRef"])
        .await
        .ok()?;
    let v = out.json().ok()?;
    repo_info_from_json(&v)
}

fn repo_info_from_json(v: &serde_json::Value) -> Option<RepoInfo> {
    Some(RepoInfo {
        owner: v.get("owner")?.get("login")?.as_str()?.to_string(),
        name: v.get("name")?.as_str()?.to_string(),
        default_branch: v
            .get("defaultBranchRef")
            .and_then(|d| d.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("main")
            .to_string(),
    })
}
