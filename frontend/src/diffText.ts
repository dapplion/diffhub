import type { DiffFile } from './types'

// Reconstruct a `git diff` text for one file so react-diff-view's parseDiff can
// produce its native hunk objects. The @@ ranges come straight from GitHub's patch,
// so hunk order matches our backend's `hunks` array 1:1.
export function buildDiffText(file: DiffFile): string {
  if (!file.patch) return ''
  const newPath = file.path
  const oldPath = file.previous_path ?? file.path

  let from: string
  let to: string
  switch (file.status) {
    case 'added':
      from = '/dev/null'
      to = `b/${newPath}`
      break
    case 'removed':
      from = `a/${oldPath}`
      to = '/dev/null'
      break
    default:
      from = `a/${oldPath}`
      to = `b/${newPath}`
  }

  const header =
    `diff --git a/${oldPath} b/${newPath}\n` +
    `--- ${from}\n` +
    `+++ ${to}\n`
  const patch = file.patch.endsWith('\n') ? file.patch : file.patch + '\n'
  return header + patch
}
