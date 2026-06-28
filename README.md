# diffhub

**A local web app that clones the GitHub PR review UI — but the "Viewed" checkbox is per *hunk*, not per *file*.**

Review big PRs the way you actually read them: one logical change at a time. Mark
individual diff hunks as viewed, collapse them, and watch a real progress bar fill
up. Drive everything from real GitHub PRs via the `gh` CLI, and push your review —
inline comments, summary, and Approve / Request changes / Comment — straight back
upstream.

![diffhub screenshot](docs/screenshot.png)

## Why

GitHub, GitLab, Gerrit and Reviewable all track review progress at **file** granularity:
one "Viewed" checkbox per file that collapses the whole thing. For a 600-line file
that's a blunt instrument — you lose your place, and re-reviewing after a push means
re-scanning changes you already cleared. People have asked GitHub for per-hunk viewed
tracking [for years](https://github.com/orgs/community/discussions/70509) and it
hasn't shipped.

diffhub fills that gap. The headline trick: **viewed state is keyed by hunk *content*,
not line number**, so it survives force-pushes and rebases — when the PR author pushes
again, the hunks you already reviewed stay collapsed, and only the ones that actually
changed pop back open.

> GitHub's API has no per-hunk "viewed" concept (only file-level `markFileAsViewed`), so
> this state is necessarily local. diffhub keeps it in a small SQLite file on your machine.

## Features

- **Per-hunk Viewed checkboxes** with collapse-on-viewed and a hunk-level progress bar.
- **Force-push-stable** viewed state (two-tier `blake3` content + context hashing).
- **Full review flow pushed upstream**: stage inline comments per line, write a summary,
  submit as Approve / Request changes / Comment.
- **Existing threads** rendered inline with resolved/outdated badges; reply and
  resolve/unresolve in place.
- Split & unified diff views, syntax highlighting, rename/binary awareness.
- **Stale-diff protection**: if the PR moves between load and submit, you get a clear
  409 and a re-fetch instead of comments landing on the wrong lines.
- **Multi-user**: each visitor signs in with their own GitHub via OAuth; the server
  runs `gh` with that user's token, and viewed-state is tracked per user. Tokens live
  only in server memory (never on disk, never sent to the browser).

## Architecture

```
React + Vite (react-diff-view)  ──/api──►  axum backend  ──GH_TOKEN──► gh CLI ──► GitHub
   per-hunk Viewed UI                       OAuth + sessions
                                            diff parser + hunk keys
                                            SQLite (per-user viewed-state)
```

- **backend/** — Rust ([axum](https://github.com/tokio-rs/axum)) server. Handles the
  GitHub OAuth web flow, keeps opaque in-memory sessions, and runs `gh` per request with
  the user's token (never a shell; free text over stdin as JSON). Parses unified diffs,
  computes content-addressed hunk keys, stores per-user viewed-state in SQLite, and
  serves the built SPA.
- **frontend/** — React + TypeScript SPA built on
  [react-diff-view](https://github.com/otakustay/react-diff-view), with a per-hunk
  header bar that carries the Viewed checkbox, and a "Sign in with GitHub" gate.

## Quickstart (local dev)

Prerequisites: [`gh`](https://cli.github.com/) (authenticated — `gh auth login`), a
current Rust toolchain, and Node 20+.

Local dev uses a token bypass instead of standing up an OAuth app — `DEV_TOKEN` makes
the backend act as that single token's user:

```bash
# 1. backend
cd backend
DEV_TOKEN=$(gh auth token) DIFFHUB_DB=./viewed.db cargo run

# 2. frontend (another terminal; proxies /api to the backend)
cd frontend
npm install
npm run dev
# open http://localhost:5173, type owner/name, pick a PR
```

> `DEV_TOKEN` is a dev-only auth bypass — never set it in production.

### Configuration

| Env var                | Default            | Meaning                                            |
| ---------------------- | ------------------ | -------------------------------------------------- |
| `PORT`                 | `8787`             | Listen port (used when `BIND` is unset)            |
| `BIND`                 | `127.0.0.1:$PORT`  | Full listen address (set `0.0.0.0:8787` in Docker) |
| `DIFFHUB_DB`           | `/data/viewed.db`  | SQLite path for per-user viewed-state              |
| `STATIC_DIR`           | _(unset)_          | If set, serve the built SPA from this dir          |
| `OAUTH_CLIENT_ID`      | _(unset)_          | GitHub OAuth App client id                         |
| `OAUTH_CLIENT_SECRET`  | _(unset)_          | GitHub OAuth App client secret                     |
| `PUBLIC_URL`           | `http://localhost:8787` | Public origin; builds the OAuth redirect URI  |
| `COOKIE_SECURE`        | _(https → true)_   | Force the `Secure` flag on session cookies         |
| `DEV_TOKEN`            | _(unset)_          | Dev-only single-user auth bypass                   |
| `DIFFHUB_BACKEND`      | `http://127.0.0.1:8787` | Backend URL the Vite dev proxy points at      |

## Deploy (public, multi-user)

diffhub ships as a single container (the axum binary serves the SPA + API, with `gh`
installed inside) fronted by Caddy for automatic TLS. The app container is not published
to the host — only Caddy is — so everything is isolated in the compose network.

1. **Register a GitHub OAuth App** (github.com/settings/developers → New OAuth App).
   Set the **Authorization callback URL** to `https://<your-domain>/api/auth/callback`.
2. Point your domain's DNS at the host, then:

   ```bash
   cp .env.example .env      # fill in OAUTH_CLIENT_ID/SECRET, DOMAIN, PUBLIC_URL
   docker compose up -d --build
   ```

Caddy obtains a Let's Encrypt cert for `DOMAIN` and proxies to the app. Per-user
viewed-state persists in the `diffhub-data` volume. To run behind a Cloudflare Tunnel
instead of Caddy, drop the `caddy` service and point `cloudflared` at `diffhub:8787`.

## How hunk identity works

Each hunk gets two `blake3` keys (line numbers are **never** hashed):

- `content_hash = blake3(path ⊕ changed lines)` — survives surrounding edits.
- `context_hash = blake3(path ⊕ ±3 context ⊕ changed lines)` — disambiguates two
  identical changes in the same file.

On reload, a hunk is "viewed" if its `context_hash` matches a stored one, or its
`content_hash` matches unambiguously. If the content matches but is ambiguous, it's
flagged **re-confirm** rather than silently hidden — diffhub biases toward re-showing
over auto-hiding, because re-showing is merely annoying while auto-hiding an unreviewed
change is dangerous.

## API

The backend speaks JSON under `/api`. The `/api/prs*` and `/api/threads*` routes require
a session (401 otherwise) and take `?repo=owner/name`.

| Route                                    | What it does                                       |
| ---------------------------------------- | -------------------------------------------------- |
| `GET  /api/health`                       | liveness + whether OAuth is configured (public)    |
| `GET  /api/auth/login`                   | redirect to GitHub authorize (starts OAuth)        |
| `GET  /api/auth/callback`                | OAuth callback → opens a session                   |
| `GET  /api/auth/me`                      | current login, or `{authenticated:false}`          |
| `POST /api/auth/logout`                  | end the session                                    |
| `GET  /api/prs`                          | open PRs                                           |
| `GET  /api/prs/:n`                       | PR metadata (incl. `headRefOid`)                   |
| `GET  /api/prs/:n/diff`                  | parsed hunk model + content keys + viewed-state    |
| `GET  /api/prs/:n/comments`              | inline comments merged with thread resolved state  |
| `GET  /api/prs/:n/reviews`               | submitted review summaries                         |
| `POST /api/prs/:n/review`                | create review w/ inline comments + verdict         |
| `POST /api/prs/:n/comments/:cid/reply`   | reply within a thread                              |
| `PATCH /api/threads/:tid/resolve`        | resolve / unresolve a thread                       |
| `POST /api/prs/:n/viewed`                | toggle a hunk's local viewed state                 |

## Development

```bash
# backend
cd backend && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test

# frontend
cd frontend && npm run lint && npm run build

# UI end-to-end tests (Playwright, hermetic — mocks the API, no backend/gh needed)
cd frontend && npx playwright install chromium && npm run test:e2e
```

CI runs all three jobs — `backend (rust)`, `frontend (react)`, and `ui (playwright)` —
on every push and PR (see `.github/workflows/ci.yml`).

## License

[MIT](LICENSE)
