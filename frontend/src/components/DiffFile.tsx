import { useMemo, useState } from 'react'
import {
  Diff,
  Hunk,
  Decoration,
  parseDiff,
  getChangeKey,
  computeOldLineNumber,
  computeNewLineNumber,
  isDelete,
} from 'react-diff-view'
import type { ChangeData, HunkData } from 'react-diff-view'
import 'react-diff-view/style/index.css'

import type { DiffFile as DiffFileT, DraftComment, ReviewComment, Side } from '../types'
import { buildDiffText } from '../diffText'
import { tokenizeHunks } from '../highlight'
import { Composer, ExistingThread, StagedComment } from './Comments'

interface Compose {
  path: string
  line: number
  side: Side
  hunkContentHash: string
}

interface Props {
  file: DiffFileT
  comments: ReviewComment[]
  drafts: DraftComment[]
  compose: Compose | null
  onCompose: (c: Compose | null) => void
  onStageDraft: (d: DraftComment) => void
  onRemoveDraft: (d: DraftComment) => void
  onToggleViewed: (hunkIndex: number, viewed: boolean) => void
  onReply: (rootId: number, body: string) => Promise<void>
  onResolve: (threadId: string, resolved: boolean) => Promise<void>
  viewType: 'split' | 'unified'
}

// Derive the GitHub (side, line) anchor for a change row.
function anchorOf(change: ChangeData, clickedSide?: Side): { side: Side; line: number } {
  if (clickedSide === 'LEFT' || (clickedSide === undefined && isDelete(change))) {
    return { side: 'LEFT', line: computeOldLineNumber(change) }
  }
  return { side: 'RIGHT', line: computeNewLineNumber(change) }
}

export function DiffFile(props: Props) {
  const { file, comments, drafts, compose } = props
  const [collapsedFile, setCollapsedFile] = useState(false)
  // Per-hunk manual expansion override (so "viewed" hunks can be peeked).
  const [expanded, setExpanded] = useState<Record<number, boolean>>({})

  const parsed = useMemo(() => {
    const text = buildDiffText(file)
    const files = text ? parseDiff(text) : []
    return files[0]
  }, [file])

  const tokens = useMemo(
    () => (parsed ? tokenizeHunks(parsed.hunks, file.language) : undefined),
    [parsed, file.language],
  )

  if (file.is_binary || !parsed) {
    return (
      <section className="file">
        <FileHeader file={file} collapsed={collapsedFile} onToggle={() => setCollapsedFile((v) => !v)} />
        {!collapsedFile && <div className="binary">Binary file — no textual diff.</div>}
      </section>
    )
  }

  // Comments grouped by `${side}:${line}` for fast widget lookup.
  const commentsByAnchor = new Map<string, ReviewComment[]>()
  for (const c of comments) {
    if (c.line == null || c.side == null) continue
    const k = `${c.side}:${c.line}`
    const arr = commentsByAnchor.get(k) ?? []
    arr.push(c)
    commentsByAnchor.set(k, arr)
  }
  const draftsByAnchor = new Map<string, DraftComment[]>()
  for (const d of drafts) {
    const k = `${d.side}:${d.line}`
    const arr = draftsByAnchor.get(k) ?? []
    arr.push(d)
    draftsByAnchor.set(k, arr)
  }

  const hunkHashForChange = (hunkIdx: number) => file.hunks[hunkIdx]?.keys.content_hash ?? ''
  const isHunkViewed = (hunkIdx: number) => file.hunks[hunkIdx]?.view_state === 'viewed'

  // Build the widgets map (changeKey -> ReactNode) across all visible hunks.
  const buildWidgets = (rdvHunks: HunkData[]): Record<string, React.ReactNode> => {
    const widgets: Record<string, React.ReactNode> = {}
    rdvHunks.forEach((hunk, hunkIdx) => {
      if (isHunkViewed(hunkIdx) && !expanded[hunkIdx]) return
      for (const change of hunk.changes) {
        const right = `RIGHT:${computeNewLineNumber(change)}`
        const left = `LEFT:${computeOldLineNumber(change)}`
        const existing = [
          ...(commentsByAnchor.get(right) ?? []),
          ...(commentsByAnchor.get(left) ?? []),
        ]
        const staged = [
          ...(draftsByAnchor.get(right) ?? []),
          ...(draftsByAnchor.get(left) ?? []),
        ]
        const a = anchorOf(change)
        const isComposingHere =
          compose && compose.path === file.path && compose.side === a.side && compose.line === a.line

        if (!existing.length && !staged.length && !isComposingHere) continue

        widgets[getChangeKey(change)] = (
          <div className="widget">
            {existing.length > 0 && (
              <ExistingThread comments={existing} onReply={props.onReply} onResolve={props.onResolve} />
            )}
            {staged.map((d, i) => (
              <StagedComment key={i} draft={d} onRemove={() => props.onRemoveDraft(d)} />
            ))}
            {isComposingHere && (
              <Composer
                onCancel={() => props.onCompose(null)}
                onStage={(body) => {
                  props.onStageDraft({
                    path: file.path,
                    line: a.line,
                    side: a.side,
                    body,
                    hunkContentHash: hunkHashForChange(hunkIdx),
                  })
                  props.onCompose(null)
                }}
              />
            )}
          </div>
        )
      }
    })
    return widgets
  }

  // react-diff-view's gutter `side` is 'old' | 'new'; map to GitHub LEFT/RIGHT.
  const gutterEvents = {
    onClick: (args: { side?: 'old' | 'new'; change: ChangeData | null }) => {
      const change = args.change
      if (!change) return
      const side: Side = args.side === 'old' ? 'LEFT' : 'RIGHT'
      const line = side === 'LEFT' ? computeOldLineNumber(change) : computeNewLineNumber(change)
      if (!line) return
      props.onCompose({ path: file.path, line, side, hunkContentHash: '' })
    },
  }

  // Widgets (comment threads / composers) keyed by changeKey, passed to <Diff>.
  const widgets = buildWidgets(parsed.hunks)

  return (
    <section className="file">
      <FileHeader file={file} collapsed={collapsedFile} onToggle={() => setCollapsedFile((v) => !v)} />
      {!collapsedFile && (
        <Diff
          viewType={props.viewType}
          diffType={parsed.type}
          hunks={parsed.hunks}
          tokens={tokens}
          widgets={widgets}
          gutterEvents={gutterEvents}
        >
          {(rdvHunks: HunkData[]) => {
            return rdvHunks.flatMap((hunk, i) => {
              const ours = file.hunks[i]
              const viewed = isHunkViewed(i)
              const showBody = !viewed || expanded[i]
              const header = (
                <Decoration key={`h-${i}`}>
                  <HunkHeaderBar
                    label={`@@ -${hunk.oldStart},${hunk.oldLines} +${hunk.newStart},${hunk.newLines} @@`}
                    heading={ours?.section_heading ?? ''}
                    state={ours?.view_state ?? 'unviewed'}
                    expanded={!!expanded[i]}
                    onToggleViewed={(v) => props.onToggleViewed(i, v)}
                    onToggleExpand={() => setExpanded((m) => ({ ...m, [i]: !m[i] }))}
                  />
                </Decoration>
              )
              if (!showBody) {
                return [
                  header,
                  <Decoration key={`c-${i}`}>
                    <div className="hunk-collapsed">
                      {hunk.changes.length} lines hidden — viewed
                    </div>
                  </Decoration>,
                ]
              }
              return [header, <Hunk key={`b-${i}`} hunk={hunk} />]
            })
          }}
        </Diff>
      )}
    </section>
  )
}

function FileHeader({
  file,
  collapsed,
  onToggle,
}: {
  file: DiffFileT
  collapsed: boolean
  onToggle: () => void
}) {
  return (
    <div className="file-head">
      <button className="caret" onClick={onToggle}>
        {collapsed ? '▸' : '▾'}
      </button>
      <span className={`status status-${file.status}`}>{file.status[0]?.toUpperCase()}</span>
      <span className="path">
        {file.previous_path && file.previous_path !== file.path
          ? `${file.previous_path} → ${file.path}`
          : file.path}
      </span>
      <span className="stat add">+{file.additions}</span>
      <span className="stat del">−{file.deletions}</span>
    </div>
  )
}

function HunkHeaderBar({
  label,
  heading,
  state,
  expanded,
  onToggleViewed,
  onToggleExpand,
}: {
  label: string
  heading: string
  state: string
  expanded: boolean
  onToggleViewed: (v: boolean) => void
  onToggleExpand: () => void
}) {
  const viewed = state === 'viewed'
  return (
    <div className={`hunk-bar ${viewed ? 'viewed' : ''} ${state === 'reconfirm' ? 'reconfirm' : ''}`}>
      <span className="hunk-range">{label}</span>
      {heading && <span className="hunk-heading">{heading}</span>}
      {state === 'reconfirm' && <span className="badge reconfirm-badge">re-confirm</span>}
      <span className="spacer" />
      {viewed && (
        <button className="link" onClick={onToggleExpand}>
          {expanded ? 'collapse' : 'show'}
        </button>
      )}
      <label className="viewed-toggle">
        <input type="checkbox" checked={viewed} onChange={(e) => onToggleViewed(e.target.checked)} />
        Viewed
      </label>
    </div>
  )
}
