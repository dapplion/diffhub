import { useCallback, useEffect, useMemo, useState } from 'react'
import './App.css'

import { api, ApiError, getRepo, setRepo, type Me } from './api'
import type {
  DiffResponse,
  DraftComment,
  PrDetail,
  PrSummary,
  ReviewComment,
  ReviewEvent,
  Side,
} from './types'
import { PrList } from './components/PrList'
import { DiffFile } from './components/DiffFile'
import { ReviewBar } from './components/ReviewBar'

interface Compose {
  path: string
  line: number
  side: Side
  hunkContentHash: string
}

export default function App() {
  const [auth, setAuth] = useState<Me | null>(null) // null = still loading
  const [oauthConfigured, setOauthConfigured] = useState(true)
  const [repoInput, setRepoInput] = useState('')
  const [prs, setPrs] = useState<PrSummary[]>([])
  const [selected, setSelected] = useState<number | null>(null)
  const [detail, setDetail] = useState<PrDetail | null>(null)
  const [diff, setDiff] = useState<DiffResponse | null>(null)
  const [comments, setComments] = useState<ReviewComment[]>([])
  const [drafts, setDrafts] = useState<DraftComment[]>([])
  const [compose, setCompose] = useState<Compose | null>(null)
  const [viewType, setViewType] = useState<'split' | 'unified'>('unified')
  const [error, setError] = useState<string | null>(null)
  const [submitting, setSubmitting] = useState(false)
  const [loading, setLoading] = useState(false)

  const fail = (e: unknown) => {
    // A 401 anywhere means the session lapsed — drop back to the sign-in screen.
    if (e instanceof ApiError && e.status === 401) {
      setAuth({ authenticated: false })
      return
    }
    setError(e instanceof ApiError ? `${e.status}: ${e.message}` : String(e))
  }

  const loadPrs = useCallback(async () => {
    setError(null)
    try {
      setPrs(await api.listPrs())
    } catch (e) {
      fail(e)
    }
  }, [])

  // On mount: learn who's signed in, and whether OAuth is even configured server-side.
  useEffect(() => {
    api.me().then(setAuth).catch(() => setAuth({ authenticated: false }))
    api
      .health()
      .then((h) => setOauthConfigured(h.oauth_configured))
      .catch(() => {})
  }, [])

  const logout = async () => {
    try {
      await api.logout()
    } catch {
      /* ignore */
    }
    setAuth({ authenticated: false })
    setSelected(null)
    setDetail(null)
    setDiff(null)
    setPrs([])
  }

  const loadComments = useCallback(async (n: number) => {
    const c = await api.getComments(n)
    setComments(c.comments)
  }, [])

  const openPr = useCallback(
    async (n: number) => {
      setSelected(n)
      setLoading(true)
      setError(null)
      setDrafts([])
      setCompose(null)
      try {
        const [d, df] = await Promise.all([api.getPr(n), api.getDiff(n)])
        setDetail(d)
        setDiff(df)
        await loadComments(n)
      } catch (e) {
        fail(e)
      } finally {
        setLoading(false)
      }
    },
    [loadComments],
  )

  const reloadDiff = useCallback(async () => {
    if (selected == null) return
    try {
      setDiff(await api.getDiff(selected))
    } catch (e) {
      fail(e)
    }
  }, [selected])

  const toggleViewed = useCallback(
    async (filePath: string, hunkIndex: number, viewed: boolean) => {
      if (selected == null || !diff) return
      const file = diff.files.find((f) => f.path === filePath)
      const hunk = file?.hunks[hunkIndex]
      if (!hunk) return
      try {
        await api.setViewed(selected, {
          file_path: filePath,
          content_hash: hunk.keys.content_hash,
          context_hash: hunk.keys.context_hash,
          viewed,
          head_sha: diff.head_sha,
        })
        // Optimistic local update.
        setDiff((prev) => {
          if (!prev) return prev
          return {
            ...prev,
            files: prev.files.map((f) =>
              f.path !== filePath
                ? f
                : {
                    ...f,
                    hunks: f.hunks.map((h, i) =>
                      i === hunkIndex ? { ...h, view_state: viewed ? 'viewed' : 'unviewed' } : h,
                    ),
                  },
            ),
          }
        })
      } catch (e) {
        fail(e)
      }
    },
    [selected, diff],
  )

  const submitReview = useCallback(
    async (body: string, event: ReviewEvent) => {
      if (selected == null || !diff) return
      setSubmitting(true)
      setError(null)
      try {
        await api.createReview(selected, { body, event, comments: drafts, head_sha: diff.head_sha })
        setDrafts([])
        await loadComments(selected)
        await reloadDiff()
      } catch (e) {
        if (e instanceof ApiError && e.status === 409) {
          setError(e.message)
          await reloadDiff()
        } else {
          fail(e)
        }
      } finally {
        setSubmitting(false)
      }
    },
    [selected, diff, drafts, loadComments, reloadDiff],
  )

  const onReply = useCallback(
    async (rootId: number, replyBody: string) => {
      if (selected == null) return
      try {
        await api.reply(selected, rootId, replyBody)
        await loadComments(selected)
      } catch (e) {
        fail(e)
      }
    },
    [selected, loadComments],
  )

  const onResolve = useCallback(
    async (threadId: string, resolved: boolean) => {
      if (selected == null) return
      try {
        await api.resolveThread(threadId, resolved)
        await loadComments(selected)
      } catch (e) {
        fail(e)
      }
    },
    [selected, loadComments],
  )

  const { viewedCount, hunkCount } = useMemo(() => {
    let viewed = 0
    let total = 0
    for (const f of diff?.files ?? []) {
      for (const h of f.hunks) {
        total++
        if (h.view_state === 'viewed') viewed++
      }
    }
    return { viewedCount: viewed, hunkCount: total }
  }, [diff])

  const applyRepo = () => {
    setRepo(repoInput)
    setSelected(null)
    setDetail(null)
    setDiff(null)
    loadPrs()
  }

  // ---- auth gate ----
  if (auth === null) {
    return (
      <div className="app">
        <div className="loading">Loading…</div>
      </div>
    )
  }
  if (!auth.authenticated) {
    return (
      <div className="login-screen">
        <div className="login-card">
          <div className="brand big">
            diff<span>hub</span>
          </div>
          <p className="tagline">Review pull requests with a per-hunk “Viewed” checkbox.</p>
          {oauthConfigured ? (
            <a className="gh-signin" href="/api/auth/login">
              Sign in with GitHub
            </a>
          ) : (
            <p className="login-warn">
              OAuth isn’t configured on the server yet (set <code>OAUTH_CLIENT_ID</code> /{' '}
              <code>OAUTH_CLIENT_SECRET</code>).
            </p>
          )}
        </div>
      </div>
    )
  }

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          diff<span>hub</span>
        </div>
        <div className="repo-input">
          <input
            value={repoInput}
            placeholder="owner/name"
            onChange={(e) => setRepoInput(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && applyRepo()}
          />
          <button onClick={applyRepo}>Load</button>
          {getRepo() && <span className="active-repo">{getRepo()}</span>}
        </div>
        <span className="spacer" />
        {auth.login && <span className="login">@{auth.login}</span>}
        <button className="secondary" onClick={logout}>
          Sign out
        </button>
      </header>

      {error && (
        <div className="error" onClick={() => setError(null)}>
          {error} <span className="dismiss">(dismiss)</span>
        </div>
      )}

      <div className="body">
        <aside className="sidebar">
          <PrList prs={prs} selected={selected} onSelect={openPr} />
        </aside>

        <main className="content">
          {loading && <div className="loading">Loading…</div>}
          {!loading && detail && diff && (
            <>
              <div className="pr-header">
                <h1>
                  {detail.title} <span className="pr-num">#{detail.number}</span>
                </h1>
                <div className="pr-sub">
                  {detail.author?.login} wants to merge {detail.headRefName} → {detail.baseRefName} ·{' '}
                  <a href={detail.url} target="_blank" rel="noreferrer">
                    open on GitHub ↗
                  </a>
                </div>
              </div>
              {diff.files.map((file) => (
                <DiffFile
                  key={file.path}
                  file={file}
                  comments={comments.filter((c) => c.path === file.path)}
                  drafts={drafts.filter((d) => d.path === file.path)}
                  compose={compose}
                  onCompose={setCompose}
                  onStageDraft={(d) => setDrafts((arr) => [...arr, d])}
                  onRemoveDraft={(d) => setDrafts((arr) => arr.filter((x) => x !== d))}
                  onToggleViewed={(hi, v) => toggleViewed(file.path, hi, v)}
                  onReply={onReply}
                  onResolve={onResolve}
                  viewType={viewType}
                />
              ))}
            </>
          )}
          {!loading && !detail && <div className="placeholder">Select a pull request.</div>}
        </main>
      </div>

      {detail && diff && (
        <ReviewBar
          draftCount={drafts.length}
          viewedCount={viewedCount}
          hunkCount={hunkCount}
          submitting={submitting}
          onSubmit={submitReview}
          viewType={viewType}
          onViewType={setViewType}
        />
      )}
    </div>
  )
}
