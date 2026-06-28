//! Safe wrapper around the `gh` CLI.
//!
//! Hard rules (see plan): never use a shell, never interpolate free text into argv,
//! all user-supplied bodies travel over stdin as JSON. Scalars are validated before use.

use std::process::Stdio;
use std::sync::OnceLock;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const GH_TIMEOUT_SECS: u64 = 30;

/// Result of a `gh` invocation.
pub struct GhOutput {
    pub stdout: String,
    pub stderr: String,
    pub status: i32,
}

impl GhOutput {
    pub fn ok(&self) -> bool {
        self.status == 0
    }

    /// Parse stdout as JSON, erroring with stderr context on failure.
    pub fn json(&self) -> Result<serde_json::Value> {
        if !self.ok() {
            bail!("gh exited {}: {}", self.status, self.stderr.trim());
        }
        serde_json::from_str(&self.stdout).with_context(|| {
            format!(
                "gh stdout was not valid JSON: {}",
                truncate(&self.stdout, 200)
            )
        })
    }
}

/// Run `gh <args>` authenticated as `token`, with no stdin.
pub async fn run(token: &str, args: &[&str]) -> Result<GhOutput> {
    run_with_stdin(token, args, None).await
}

/// Run `gh <args>` authenticated as `token`, optionally piping `stdin_data` to stdin.
///
/// The token is passed via the `GH_TOKEN` env var (never argv), so each request acts
/// as its own user — there is no ambient `gh auth` login in the multi-user server.
pub async fn run_with_stdin(
    token: &str,
    args: &[&str],
    stdin_data: Option<&[u8]>,
) -> Result<GhOutput> {
    let mut cmd = Command::new("gh");
    cmd.args(args)
        .env("GH_TOKEN", token)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_PAGER", "")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(if stdin_data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .context("failed to spawn `gh` (is it installed?)")?;

    if let Some(data) = stdin_data {
        let mut stdin = child.stdin.take().expect("stdin was piped");
        stdin.write_all(data).await.context("writing gh stdin")?;
        drop(stdin); // close so gh sees EOF
    }

    let output = tokio::time::timeout(
        std::time::Duration::from_secs(GH_TIMEOUT_SECS),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| anyhow!("`gh {}` timed out after {GH_TIMEOUT_SECS}s", args.join(" ")))?
    .context("waiting on gh")?;

    Ok(GhOutput {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        status: output.status.code().unwrap_or(-1),
    })
}

/// POST/PATCH-style `gh api` call whose JSON body is fed over stdin via `--input -`.
pub async fn api_with_body(
    token: &str,
    method: &str,
    path: &str,
    body: &serde_json::Value,
) -> Result<GhOutput> {
    let bytes = serde_json::to_vec(body)?;
    run_with_stdin(
        token,
        &["api", "--method", method, path, "--input", "-"],
        Some(&bytes),
    )
    .await
}

// ---- validation helpers -------------------------------------------------

fn owner_repo_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$").unwrap())
}

/// Validate an `owner/repo` slug. Rejects anything that could escape into argv tricks.
pub fn validate_repo(repo: &str) -> Result<()> {
    if owner_repo_re().is_match(repo) {
        Ok(())
    } else {
        bail!("invalid owner/repo: {repo:?}")
    }
}

/// Validate a 40-char (or abbreviated) hex SHA.
pub fn validate_sha(sha: &str) -> Result<()> {
    if !sha.is_empty() && sha.len() <= 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        bail!("invalid sha: {sha:?}")
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        format!("{}…", &s[..n])
    }
}

// ---- startup checks -----------------------------------------------------

/// Verify the `gh` binary is present (no ambient auth needed in the multi-user server).
pub async fn check_installed() -> Result<()> {
    let mut cmd = Command::new("gh");
    cmd.arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = cmd
        .output()
        .await
        .context("failed to spawn `gh` (is it installed?)")?;
    if !out.status.success() {
        bail!(
            "`gh` is not working: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Resolve the GitHub login for a token (used right after the OAuth exchange).
pub async fn login_for_token(token: &str) -> Result<String> {
    let me = run(token, &["api", "user", "--jq", ".login"]).await?;
    if !me.ok() {
        bail!("could not resolve user from token: {}", me.stderr.trim());
    }
    Ok(me.stdout.trim().to_string())
}
