mod auth;
mod diff;
mod gh;
mod hunk_key;
mod models;
mod routes;
mod store;

use std::sync::Arc;

use axum::Router;
use axum::routing::{get, patch, post};
use tower_http::services::{ServeDir, ServeFile};

use auth::{OauthConfig, Sessions};
use routes::{AppState, SharedState};
use store::Store;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    // Multi-user server: no ambient gh login, just require the binary to exist.
    gh::check_installed().await?;

    let oauth = OauthConfig::from_env();
    match &oauth {
        Some(c) => tracing::info!("OAuth configured (public_url {})", c.public_url),
        None => tracing::warn!(
            "OAuth NOT configured — set OAUTH_CLIENT_ID/OAUTH_CLIENT_SECRET; /api/auth/login will 500"
        ),
    }
    // Secure cookies whenever we're served over HTTPS (override with COOKIE_SECURE).
    let cookie_secure = std::env::var("COOKIE_SECURE")
        .ok()
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or_else(|| {
            oauth
                .as_ref()
                .map(|c| c.public_url.starts_with("https://"))
                .unwrap_or(false)
        });

    // Viewed-state DB (per-user). Persisted to a path that should live on a volume.
    let db_path = std::env::var("DIFFHUB_DB").unwrap_or_else(|_| "/data/viewed.db".to_string());
    if let Some(parent) = std::path::Path::new(&db_path).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let store = Store::open(std::path::Path::new(&db_path))?;
    tracing::info!("viewed-state db: {db_path}");

    // Local-dev auth bypass: DEV_TOKEN lets you run without an OAuth app. Never in prod.
    let dev = match std::env::var("DEV_TOKEN") {
        Ok(tok) if !tok.is_empty() => {
            let login = gh::login_for_token(&tok)
                .await
                .unwrap_or_else(|_| "dev".to_string());
            tracing::warn!("DEV_TOKEN set — auth bypass ENABLED as {login} (do NOT use in prod)");
            Some(auth::DevUser { login, token: tok })
        }
        _ => None,
    };

    let state: SharedState = Arc::new(AppState {
        store,
        sessions: Sessions::new(),
        oauth,
        http: reqwest::Client::builder()
            .user_agent("diffhub")
            .build()
            .expect("reqwest client"),
        cookie_secure,
        dev,
    });

    let mut app = Router::new()
        // auth
        .route("/api/auth/login", get(auth::login))
        .route("/api/auth/callback", get(auth::callback))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        // app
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
        .route("/api/threads/{tid}/resolve", patch(routes::resolve_thread));

    // Serve the built SPA when STATIC_DIR is set (single-container deployment).
    // Unknown non-API paths fall back to index.html so client-side routing works.
    if let Ok(dir) = std::env::var("STATIC_DIR") {
        let index = std::path::Path::new(&dir).join("index.html");
        app = app.fallback_service(ServeDir::new(&dir).fallback(ServeFile::new(index)));
        tracing::info!("serving SPA from {dir}");
    }

    let app = app.with_state(state);

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8787);
    let addr = std::env::var("BIND").unwrap_or_else(|_| format!("127.0.0.1:{port}"));
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
