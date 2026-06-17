import { tokenize } from 'react-diff-view'
import { refractor } from 'refractor'
import type { HunkData } from 'react-diff-view'

// Best-effort syntax highlighting. If the language isn't registered with refractor
// (or tokenizing throws), we fall back to plain text — the diff still renders.
export function tokenizeHunks(hunks: HunkData[], language: string | null) {
  if (!language) return undefined
  try {
    if (typeof refractor.registered === 'function' && !refractor.registered(language)) {
      return undefined
    }
    return tokenize(hunks, { highlight: true, refractor, language })
  } catch {
    return undefined
  }
}
