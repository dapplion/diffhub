// Mirror of the Rust backend's serialized shapes.

export type Side = 'LEFT' | 'RIGHT'
export type LineKind = 'context' | 'add' | 'del' | 'nonewline'
export type ViewState = 'viewed' | 'reconfirm' | 'unviewed'
export type ReviewEvent = 'APPROVE' | 'REQUEST_CHANGES' | 'COMMENT' | 'PENDING'

export interface PrSummary {
  number: number
  title: string
  author: { login: string }
  headRefName: string
  baseRefName: string
  updatedAt: string
  isDraft: boolean
  reviewDecision: string | null
  mergeable: string
}

export interface PrDetail {
  number: number
  title: string
  body: string
  author: { login: string }
  state: string
  headRefName: string
  headRefOid: string
  baseRefName: string
  baseRefOid: string
  additions: number
  deletions: number
  changedFiles: number
  reviewDecision: string | null
  url: string
  updatedAt: string
}

export interface HunkKeys {
  content_hash: string
  context_hash: string
  ambiguous_content: boolean
}

export interface DiffLine {
  kind: LineKind
  old_line: number | null
  new_line: number | null
  content: string
  position: number | null
}

export interface Hunk {
  index: number
  old_start: number
  old_lines: number
  new_start: number
  new_lines: number
  section_heading: string
  lines: DiffLine[]
  keys: HunkKeys
  view_state: ViewState
}

export interface DiffFile {
  path: string
  previous_path: string | null
  status: string
  blob_sha: string | null
  additions: number
  deletions: number
  is_binary: boolean
  language: string | null
  patch: string | null
  hunks: Hunk[]
}

export interface DiffResponse {
  head_sha: string
  files: DiffFile[]
}

export interface ThreadMeta {
  thread_id: string
  is_resolved: boolean
  is_outdated: boolean
}

export interface ReviewComment {
  id: number
  path: string
  line: number | null
  side: Side | null
  start_line: number | null
  body: string
  user: { login: string }
  created_at: string
  in_reply_to_id?: number
  diff_hunk?: string
  thread?: ThreadMeta
}

export interface CommentsResponse {
  comments: ReviewComment[]
  threads: unknown[]
}

// A comment staged locally before submitting the review.
export interface DraftComment {
  path: string
  line: number
  side: Side
  body: string
  // Local-only: which hunk it was anchored to, for placement.
  hunkContentHash: string
}
