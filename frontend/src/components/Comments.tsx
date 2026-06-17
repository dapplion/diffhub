import { useState } from 'react'
import type { DraftComment, ReviewComment } from '../types'

function timeAgo(iso: string): string {
  const d = new Date(iso)
  return isNaN(d.getTime()) ? '' : d.toLocaleString()
}

/** A resolved/outdated badge for an existing thread. */
function ThreadBadges({ c }: { c: ReviewComment }) {
  const t = c.thread
  if (!t) return null
  return (
    <span className="badges">
      {t.is_resolved && <span className="badge resolved">resolved</span>}
      {t.is_outdated && <span className="badge outdated">outdated</span>}
    </span>
  )
}

/** Existing review comments anchored to a line, with reply + resolve actions. */
export function ExistingThread({
  comments,
  onReply,
  onResolve,
}: {
  comments: ReviewComment[]
  onReply: (rootId: number, body: string) => Promise<void>
  onResolve: (threadId: string, resolved: boolean) => Promise<void>
}) {
  const [reply, setReply] = useState('')
  const [busy, setBusy] = useState(false)
  const root = comments[0]
  const thread = root.thread

  return (
    <div className="thread">
      {comments.map((c) => (
        <div className="comment" key={c.id}>
          <div className="comment-head">
            <span className="author">{c.user?.login ?? 'unknown'}</span>
            <span className="ts">{timeAgo(c.created_at)}</span>
            {c.id === root.id && <ThreadBadges c={c} />}
          </div>
          <div className="comment-body">{c.body}</div>
        </div>
      ))}
      <div className="reply-row">
        <input
          className="reply-input"
          placeholder="Reply…"
          value={reply}
          onChange={(e) => setReply(e.target.value)}
        />
        <button
          disabled={busy || !reply.trim()}
          onClick={async () => {
            setBusy(true)
            try {
              await onReply(root.id, reply)
              setReply('')
            } finally {
              setBusy(false)
            }
          }}
        >
          Reply
        </button>
        {thread && (
          <button
            className="secondary"
            disabled={busy}
            onClick={() => onResolve(thread.thread_id, !thread.is_resolved)}
          >
            {thread.is_resolved ? 'Unresolve' : 'Resolve'}
          </button>
        )}
      </div>
    </div>
  )
}

/** Composer for staging a new inline comment into the pending review. */
export function Composer({
  onStage,
  onCancel,
}: {
  onStage: (body: string) => void
  onCancel: () => void
}) {
  const [body, setBody] = useState('')
  return (
    <div className="composer">
      <textarea
        autoFocus
        placeholder="Add a review comment for this line…"
        value={body}
        onChange={(e) => setBody(e.target.value)}
      />
      <div className="composer-actions">
        <button
          disabled={!body.trim()}
          onClick={() => {
            onStage(body)
            setBody('')
          }}
        >
          Add comment
        </button>
        <button className="secondary" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  )
}

/** A staged (not-yet-submitted) draft comment chip. */
export function StagedComment({ draft, onRemove }: { draft: DraftComment; onRemove: () => void }) {
  return (
    <div className="staged">
      <div className="staged-head">
        <span className="badge staged-badge">pending</span>
        <button className="link" onClick={onRemove}>
          remove
        </button>
      </div>
      <div className="comment-body">{draft.body}</div>
    </div>
  )
}
