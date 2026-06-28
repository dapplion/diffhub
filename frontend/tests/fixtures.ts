import type { Page, Route } from '@playwright/test'

// Deterministic fixture data mirroring the backend's JSON shapes, so UI tests run
// without a backend, `gh`, or network.

const HEAD_SHA = 'deadbeefdeadbeefdeadbeefdeadbeefdeadbeef'

export const health = { ok: true, oauth_configured: true }
export const me = { authenticated: true, login: 'octocat' }

export const prList = [
  {
    number: 42,
    title: 'Add greeting + readme',
    author: { login: 'octocat' },
    headRefName: 'feature',
    baseRefName: 'main',
    updatedAt: '2026-06-20T10:00:00Z',
    isDraft: false,
    reviewDecision: null,
    mergeable: 'MERGEABLE',
  },
]

export const prDetail = {
  number: 42,
  title: 'Add greeting + readme',
  body: 'A small demo PR.',
  author: { login: 'octocat' },
  state: 'OPEN',
  headRefName: 'feature',
  headRefOid: HEAD_SHA,
  baseRefName: 'main',
  baseRefOid: 'cafebabecafebabecafebabecafebabecafebabe',
  additions: 3,
  deletions: 1,
  changedFiles: 2,
  reviewDecision: null,
  url: 'https://github.com/octo/demo/pull/42',
  updatedAt: '2026-06-20T10:00:00Z',
}

const MAIN_PATCH = `@@ -1,3 +1,4 @@
 fn main() {
-    println!("hi");
+    println!("hello");
+    log("started");
 }
@@ -10,2 +11,2 @@ fn helper() {
     let a = 1;
-    let x = 1;
+    let x = 2;`

const README_PATCH = `@@ -1,1 +1,2 @@
 # diffhub
+Per-hunk PR review.`

function keys(c: string, x: string, ambiguous = false) {
  return { content_hash: c, context_hash: x, ambiguous_content: ambiguous }
}

export const diff = {
  head_sha: HEAD_SHA,
  files: [
    {
      path: 'src/main.rs',
      previous_path: null,
      status: 'modified',
      blob_sha: 'aaa111',
      additions: 3,
      deletions: 1,
      is_binary: false,
      language: 'rust',
      patch: MAIN_PATCH,
      hunks: [
        {
          index: 0,
          old_start: 1,
          old_lines: 3,
          new_start: 1,
          new_lines: 4,
          section_heading: '',
          lines: [],
          keys: keys('main-h0', 'main-c0'),
          view_state: 'unviewed',
        },
        {
          index: 1,
          old_start: 10,
          old_lines: 2,
          new_start: 11,
          new_lines: 2,
          section_heading: 'fn helper() {',
          lines: [],
          keys: keys('main-h1', 'main-c1'),
          view_state: 'unviewed',
        },
      ],
    },
    {
      path: 'README.md',
      previous_path: null,
      status: 'modified',
      blob_sha: 'bbb222',
      additions: 1,
      deletions: 0,
      is_binary: false,
      language: 'markdown',
      patch: README_PATCH,
      hunks: [
        {
          index: 0,
          old_start: 1,
          old_lines: 1,
          new_start: 1,
          new_lines: 2,
          section_heading: '',
          lines: [],
          keys: keys('rm-h0', 'rm-c0'),
          // Pre-viewed on load → should render collapsed.
          view_state: 'viewed',
        },
      ],
    },
  ],
}

export const comments = {
  comments: [
    {
      id: 1001,
      path: 'src/main.rs',
      line: 2, // the `+ println!("hello")` line on the RIGHT side
      side: 'RIGHT',
      start_line: null,
      body: 'Use a constant?',
      user: { login: 'reviewer' },
      created_at: '2026-06-20T09:00:00Z',
      thread: { thread_id: 'PRRT_x', is_resolved: false, is_outdated: false },
    },
  ],
  threads: [],
}

export interface Captured {
  url: string
  method: string
  postData: unknown
}

/**
 * Install route mocks for every `/api/**` call. Returns a `captured` array that
 * accumulates the POST/PATCH requests so tests can assert on payloads.
 */
export async function installMocks(page: Page): Promise<{ captured: Captured[] }> {
  const captured: Captured[] = []

  await page.route('**/api/**', async (route: Route) => {
    const req = route.request()
    const url = new URL(req.url())
    const path = url.pathname
    const method = req.method()

    if (method !== 'GET') {
      let body: unknown
      try {
        body = req.postDataJSON()
      } catch {
        body = req.postData()
      }
      captured.push({ url: path, method, postData: body })
    }

    const json = (data: unknown) =>
      route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(data) })

    if (path.endsWith('/api/health')) return json(health)
    if (path.endsWith('/api/auth/me')) return json(me)
    if (path.endsWith('/api/auth/logout')) return json({ ok: true })
    if (path.endsWith('/api/prs')) return json(prList)
    if (path.endsWith('/api/prs/42/diff')) return json(diff)
    if (path.endsWith('/api/prs/42/comments')) return json(comments)
    if (path.endsWith('/api/prs/42/reviews')) return json([])
    if (path.endsWith('/api/prs/42/viewed')) return json({ ok: true })
    if (path.endsWith('/api/prs/42/review')) return json({ id: 9, state: 'COMMENTED' })
    if (path.endsWith('/api/prs/42')) return json(prDetail)

    return route.fulfill({ status: 404, body: '{}' })
  })

  return { captured }
}

/** Drive the app from the landing page to the opened demo PR diff. */
export async function openDemoPr(page: Page) {
  await page.goto('/')
  await page.fill('.repo-input input', 'octo/demo')
  await page.click('.repo-input button')
  await page.waitForSelector('.pr-list li .pr-title')
  await page.locator('.pr-list li').first().click()
  await page.waitForSelector('.hunk-bar')
}
