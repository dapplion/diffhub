import type { PrSummary } from '../types'

export function PrList({
  prs,
  selected,
  onSelect,
}: {
  prs: PrSummary[]
  selected: number | null
  onSelect: (n: number) => void
}) {
  return (
    <ul className="pr-list">
      {prs.map((pr) => (
        <li
          key={pr.number}
          className={pr.number === selected ? 'selected' : ''}
          onClick={() => onSelect(pr.number)}
        >
          <div className="pr-title">
            <span className="pr-num">#{pr.number}</span> {pr.title}
          </div>
          <div className="pr-meta">
            {pr.author?.login} · {pr.headRefName}
            {pr.isDraft && <span className="badge">draft</span>}
            {pr.reviewDecision === 'APPROVED' && <span className="badge resolved">approved</span>}
            {pr.reviewDecision === 'CHANGES_REQUESTED' && (
              <span className="badge outdated">changes</span>
            )}
          </div>
        </li>
      ))}
      {prs.length === 0 && <li className="empty">No open PRs.</li>}
    </ul>
  )
}
