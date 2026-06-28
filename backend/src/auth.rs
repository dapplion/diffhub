//! GitHub OAuth (web flow) + in-memory sessions.
//!
//! Tokens live only in server memory, keyed by an opaque random session id stored in
//! an HttpOnly cookie — they are never written to disk or sent to the browser.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::extract::{FromRequestParts, OptionalFromRequestParts, Query, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Json, RequestPartsExt};
use axum_extra::extract::CookieJar;
use axum_extra::extract::cookie::{Cookie, SameSite};
use serde::Deserialize;
use serde_json::json;

use crate::gh;
use crate::routes::{AppError, SharedState};

const SESSION_COOKIE: &str = "diffhub_session";
const STATE_COOKIE: &str = "diffhub_oauth_state";
const SCOPE: &str = "repo";

/// OAuth app config, from env.
#[derive(Clone)]
pub struct OauthConfig {
    pub client_id: String,
    pub client_secret: String,
    /// Public origin, e.g. `https://diffhub.example.com`. Used to build the redirect URI.
    pub public_url: String,
}

impl OauthConfig {
    pub fn from_env() -> Option<Self> {
        let client_id = std::env::var("OAUTH_CLIENT_ID").ok()?;
        let client_secret = std::env::var("OAUTH_CLIENT_SECRET").ok()?;
        let public_url =
            std::env::var("PUBLIC_URL").unwrap_or_else(|_| "http://localhost:8787".into());
        if client_id.is_empty() || client_secret.is_empty() {
            return None;
        }
        Some(Self {
            client_id,
            client_secret,
            public_url: public_url.trim_end_matches('/').to_string(),
        })
    }

    fn redirect_uri(&self) -> String {
        format!("{}/api/auth/callback", self.public_url)
    }
}

#[derive(Clone)]
struct Session {
    login: String,
    token: String,
}

/// In-memory session store. Cleared on restart (tokens are intentionally not persisted).
#[derive(Default)]
pub struct Sessions {
    inner: Mutex<HashMap<String, Session>>,
}

impl Sessions {
    pub fn new() -> Self {
        Self::default()
    }

    fn create(&self, login: String, token: String) -> String {
        let sid = random_hex();
        self.inner
            .lock()
            .unwrap()
            .insert(sid.clone(), Session { login, token });
        sid
    }

    fn get(&self, sid: &str) -> Option<Session> {
        self.inner.lock().unwrap().get(sid).cloned()
    }

    fn remove(&self, sid: &str) {
        self.inner.lock().unwrap().remove(sid);
    }
}

/// 32 random bytes, hex-encoded — used for session ids and OAuth state.
fn random_hex() -> String {
    let bytes: [u8; 32] = rand::random();
    let mut s = String::with_capacity(64);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// A local-dev auth bypass (set via `DEV_TOKEN`). NEVER set this in production.
#[derive(Clone)]
pub struct DevUser {
    pub login: String,
    pub token: String,
}

/// Authenticated user, extracted from the session cookie. Rejects with 401 if absent
/// (unless a `DEV_TOKEN` bypass is configured).
pub struct AuthUser {
    pub login: String,
    pub token: String,
}

impl FromRequestParts<SharedState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &SharedState,
    ) -> Result<Self, Self::Rejection> {
        if let Ok(jar) = parts.extract::<CookieJar>().await
            && let Some(sid) = jar.get(SESSION_COOKIE).map(|c| c.value().to_string())
            && let Some(session) = state.sessions.get(&sid)
        {
            return Ok(AuthUser {
                login: session.login,
                token: session.token,
            });
        }
        // Local-dev bypass: no OAuth app needed when DEV_TOKEN is set.
        if let Some(dev) = &state.dev {
            return Ok(AuthUser {
                login: dev.login.clone(),
                token: dev.token.clone(),
            });
        }
        Err(AppError::new(StatusCode::UNAUTHORIZED, "not signed in"))
    }
}

/// Optional variant so handlers can take `Option<AuthUser>` (used by `/api/auth/me`).
impl OptionalFromRequestParts<SharedState> for AuthUser {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &SharedState,
    ) -> Result<Option<Self>, Self::Rejection> {
        Ok(
            <AuthUser as FromRequestParts<SharedState>>::from_request_parts(parts, state)
                .await
                .ok(),
        )
    }
}

fn session_cookie(value: String, secure: bool) -> Cookie<'static> {
    let mut c = Cookie::new(SESSION_COOKIE, value);
    c.set_http_only(true);
    c.set_same_site(SameSite::Lax);
    c.set_path("/");
    c.set_secure(secure);
    c
}

// ---- handlers -----------------------------------------------------------

/// `GET /api/auth/login` — redirect to GitHub's authorize page with a CSRF `state`.
pub async fn login(
    State(state): State<SharedState>,
    jar: CookieJar,
) -> Result<(CookieJar, Redirect), AppError> {
    let oauth = state.oauth.as_ref().ok_or_else(|| {
        AppError::internal("OAuth is not configured (set OAUTH_CLIENT_ID/SECRET)")
    })?;

    let csrf = random_hex();
    let mut state_cookie = Cookie::new(STATE_COOKIE, csrf.clone());
    state_cookie.set_http_only(true);
    state_cookie.set_same_site(SameSite::Lax);
    state_cookie.set_path("/");
    state_cookie.set_secure(state.cookie_secure);

    let url = format!(
        "https://github.com/login/oauth/authorize?client_id={}&redirect_uri={}&scope={}&state={}",
        urlencode(&oauth.client_id),
        urlencode(&oauth.redirect_uri()),
        urlencode(SCOPE),
        urlencode(&csrf),
    );
    Ok((jar.add(state_cookie), Redirect::to(&url)))
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// `GET /api/auth/callback` — verify state, exchange code for a token, open a session.
pub async fn callback(
    State(state): State<SharedState>,
    jar: CookieJar,
    Query(q): Query<CallbackQuery>,
) -> Result<(CookieJar, Redirect), AppError> {
    let oauth = state
        .oauth
        .as_ref()
        .ok_or_else(|| AppError::internal("OAuth is not configured"))?;

    if let Some(err) = q.error {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            format!("GitHub denied authorization: {err}"),
        ));
    }

    // CSRF: the state returned must match the one we set in the cookie.
    let expected = jar.get(STATE_COOKIE).map(|c| c.value().to_string());
    let got = q.state.clone();
    if expected.is_none() || expected != got {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "invalid OAuth state",
        ));
    }
    let code = q
        .code
        .ok_or_else(|| AppError::bad_request("missing code"))?;

    // Exchange the code for a user access token.
    let resp = state
        .http
        .post("https://github.com/login/oauth/access_token")
        .header(axum::http::header::ACCEPT, "application/json")
        .form(&[
            ("client_id", oauth.client_id.as_str()),
            ("client_secret", oauth.client_secret.as_str()),
            ("code", code.as_str()),
            ("redirect_uri", oauth.redirect_uri().as_str()),
        ])
        .send()
        .await
        .map_err(|e| {
            AppError::new(
                StatusCode::BAD_GATEWAY,
                format!("token exchange failed: {e}"),
            )
        })?;
    let token: TokenResponse = resp
        .json()
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, format!("bad token response: {e}")))?;

    let access_token = match token.access_token {
        Some(t) if !t.is_empty() => t,
        _ => {
            let msg = token
                .error_description
                .or(token.error)
                .unwrap_or_else(|| "no access_token returned".into());
            return Err(AppError::new(StatusCode::BAD_GATEWAY, msg));
        }
    };

    let login = gh::login_for_token(&access_token)
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, e.to_string()))?;

    let sid = state.sessions.create(login, access_token);
    let jar = jar
        .remove(Cookie::from(STATE_COOKIE))
        .add(session_cookie(sid, state.cookie_secure));
    Ok((jar, Redirect::to("/")))
}

/// `POST /api/auth/logout` — drop the session and clear the cookie.
pub async fn logout(
    State(state): State<SharedState>,
    jar: CookieJar,
) -> (CookieJar, Json<serde_json::Value>) {
    if let Some(sid) = jar.get(SESSION_COOKIE).map(|c| c.value().to_string()) {
        state.sessions.remove(&sid);
    }
    (
        jar.remove(Cookie::from(SESSION_COOKIE)),
        Json(json!({ "ok": true })),
    )
}

/// `GET /api/auth/me` — who is signed in (200 either way so the SPA can branch).
pub async fn me(user: Option<AuthUser>) -> Response {
    match user {
        Some(u) => Json(json!({ "authenticated": true, "login": u.login })).into_response(),
        None => Json(json!({ "authenticated": false })).into_response(),
    }
}

/// Minimal percent-encoding for query parameters.
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
