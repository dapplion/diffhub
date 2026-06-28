import type {
  CommentsResponse,
  DiffResponse,
  DraftComment,
  PrDetail,
  PrSummary,
  ReviewEvent,
} from './types'

/** Optional `?repo=owner/name` override; empty string uses the backend default. */
let repoOverride = ''
export function setRepo(repo: string) {
  repoOverride = repo.trim()
}
export function getRepo() {
  return repoOverride
}

function q(extra?: Record<string, string>): string {
  const params = new URLSearchParams(extra)
  if (repoOverride) params.set('repo', repoOverride)
  const s = params.toString()
  return s ? `?${s}` : ''
}

async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, {
    ...init,
    headers: { 'content-type': 'application/json', ...(init?.headers ?? {}) },
  })
  const text = await res.text()
  const data = text ? JSON.parse(text) : null
  if (!res.ok) {
    const msg = (data && data.error) || res.statusText
    throw new ApiError(res.status, msg)
  }
  return data as T
}

export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

export interface Health {
  ok: boolean
  oauth_configured: boolean
}

export interface Me {
  authenticated: boolean
  login?: string
}

export const api = {
  health: () => req<Health>(`/api/health`),
  me: () => req<Me>(`/api/auth/me`),
  logout: () => req<{ ok: boolean }>(`/api/auth/logout`, { method: 'POST' }),
  repo: () => req<{ owner: string; name: string; default_branch: string }>(`/api/repo${q()}`),
  listPrs: () => req<PrSummary[]>(`/api/prs${q()}`),
  getPr: (n: number) => req<PrDetail>(`/api/prs/${n}${q()}`),
  getDiff: (n: number) => req<DiffResponse>(`/api/prs/${n}/diff${q()}`),
  getComments: (n: number) => req<CommentsResponse>(`/api/prs/${n}/comments${q()}`),

  setViewed: (
    n: number,
    body: { file_path: string; content_hash: string; context_hash: string; viewed: boolean; head_sha: string },
  ) => req<{ ok: boolean }>(`/api/prs/${n}/viewed`, { method: 'POST', body: JSON.stringify(body) }),

  createReview: (
    n: number,
    body: { body: string; event: ReviewEvent; comments: DraftComment[]; head_sha: string },
  ) =>
    req<unknown>(`/api/prs/${n}/review${q()}`, {
      method: 'POST',
      body: JSON.stringify({
        body: body.body,
        event: body.event,
        head_sha: body.head_sha,
        // Strip local-only fields before sending upstream.
        comments: body.comments.map((c) => ({
          path: c.path,
          line: c.line,
          side: c.side,
          body: c.body,
        })),
      }),
    }),

  reply: (n: number, cid: number, body: string) =>
    req<unknown>(`/api/prs/${n}/comments/${cid}/reply${q()}`, {
      method: 'POST',
      body: JSON.stringify({ body }),
    }),

  resolveThread: (tid: string, resolved: boolean) =>
    req<unknown>(`/api/threads/${encodeURIComponent(tid)}/resolve`, {
      method: 'PATCH',
      body: JSON.stringify({ resolved }),
    }),
}
