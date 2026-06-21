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
- Runs entirely on your machine, using your existing `gh auth` — no tokens stored.

## Architecture

```
React + Vite (react-diff-view)  ──/api──►  axum backend  ──argv──►  gh CLI ──► GitHub
   per-hunk Viewed UI                       diff parser + hunk keys
                                            SQLite (viewed-state)
```

- **backend/** — Rust ([axum](https://github.com/tokio-rs/axum)) HTTP server that shells
  out to `gh` (never a shell; all free text goes over stdin as JSON), parses unified
  diffs into hunks/lines, computes content-addressed hunk keys, and stores viewed-state
  in SQLite.
- **frontend/** — React + TypeScript SPA built on
  [react-diff-view](https://github.com/otakustay/react-diff-view), with a per-hunk
  header bar that carries the Viewed checkbox.

## Quickstart

Prerequisites: [`gh`](https://cli.github.com/) (authenticated — run `gh auth login`),
a recent Rust toolchain, and Node 20+.

```bash
# 1. backend (defaults to http://127.0.0.1:8787)
cd backend
cargo run
# optionally point it at a repo and choose where viewed-state lives:
#   PR_REVIEWER_REPO=owner/name DIFFHUB_DB=./viewed.db cargo run

# 2. frontend (in another terminal; proxies /api to the backend)
cd frontend
npm install
npm run dev
# open http://localhost:5173, type owner/name, pick a PR
```

If you launch the backend from inside a git repo with a GitHub remote, it auto-detects
the repo. Otherwise type `owner/name` in the top bar (or set `PR_REVIEWER_REPO`).

### Configuration

| Env var             | Default                      | Meaning                                  |
| ------------------- | ---------------------------- | ---------------------------------------- |
| `PORT`              | `8787`                       | Backend listen port                      |
| `DIFFHUB_DB`        | `/mnt/ssd/diffhub/viewed.db` | SQLite path for viewed-state             |
| `PR_REVIEWER_REPO`  | _(git remote of cwd)_        | Default `owner/name`                     |
| `DIFFHUB_BACKEND`   | `http://127.0.0.1:8787`      | Backend URL the Vite dev proxy points at |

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

The backend speaks JSON under `/api`. All routes accept an optional `?repo=owner/name`.

| Route                                    | What it does                                       |
| ---------------------------------------- | -------------------------------------------------- |
| `GET  /api/health`                       | gh + auth check, current login                     |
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
