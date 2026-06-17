import { useState } from 'react'
import type { ReviewEvent } from '../types'

interface Props {
  draftCount: number
  viewedCount: number
  hunkCount: number
  submitting: boolean
  onSubmit: (body: string, event: ReviewEvent) => void
  viewType: 'split' | 'unified'
  onViewType: (v: 'split' | 'unified') => void
}

export function ReviewBar(props: Props) {
  const [open, setOpen] = useState(false)
  const [body, setBody] = useState('')
  const [event, setEvent] = useState<ReviewEvent>('COMMENT')

  const pct = props.hunkCount ? Math.round((props.viewedCount / props.hunkCount) * 100) : 0

  return (
    <div className="review-bar">
      <div className="progress">
        <div className="progress-fill" style={{ width: `${pct}%` }} />
        <span className="progress-label">
          {props.viewedCount}/{props.hunkCount} hunks viewed ({pct}%)
        </span>
      </div>
      <div className="view-toggle">
        <button
          className={props.viewType === 'unified' ? 'active' : ''}
          onClick={() => props.onViewType('unified')}
        >
          Unified
        </button>
        <button
          className={props.viewType === 'split' ? 'active' : ''}
          onClick={() => props.onViewType('split')}
        >
          Split
        </button>
      </div>
      <span className="spacer" />
      <span className="draft-count">{props.draftCount} pending comment{props.draftCount === 1 ? '' : 's'}</span>
      <button className="primary" onClick={() => setOpen((v) => !v)}>
        Finish review
      </button>

      {open && (
        <div className="review-panel">
          <textarea
            placeholder="Review summary (optional)…"
            value={body}
            onChange={(e) => setBody(e.target.value)}
          />
          <div className="verdicts">
            {(['COMMENT', 'APPROVE', 'REQUEST_CHANGES'] as ReviewEvent[]).map((ev) => (
              <label key={ev}>
                <input
                  type="radio"
                  name="verdict"
                  checked={event === ev}
                  onChange={() => setEvent(ev)}
                />
                {ev === 'COMMENT' ? 'Comment' : ev === 'APPROVE' ? 'Approve' : 'Request changes'}
              </label>
            ))}
          </div>
          <button
            className="primary"
            disabled={props.submitting}
            onClick={() => props.onSubmit(body, event)}
          >
            {props.submitting ? 'Submitting…' : 'Submit review'}
          </button>
        </div>
      )}
    </div>
  )
}
