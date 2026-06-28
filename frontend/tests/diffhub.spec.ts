import { test, expect } from '@playwright/test'
import { installMocks, openDemoPr } from './fixtures'

test.beforeEach(async ({ page }) => {
  await installMocks(page)
})

test('loads the PR list and opens a PR with per-hunk structure', async ({ page }) => {
  await openDemoPr(page)

  // two files, three hunks total, three per-hunk Viewed checkboxes
  await expect(page.locator('.file')).toHaveCount(2)
  await expect(page.locator('.hunk-bar')).toHaveCount(3)
  await expect(page.locator('.viewed-toggle input')).toHaveCount(3)

  // the README hunk arrives pre-viewed → rendered collapsed
  await expect(page.locator('.hunk-collapsed')).toHaveCount(1)

  // PR header reflects the opened PR
  await expect(page.locator('.pr-header h1')).toContainText('Add greeting + readme')
})

test('renders an existing review comment anchored to its line', async ({ page }) => {
  await openDemoPr(page)
  const thread = page.locator('.thread')
  await expect(thread).toHaveCount(1)
  await expect(thread.locator('.comment-body')).toContainText('Use a constant?')
  await expect(thread.locator('.author')).toContainText('reviewer')
})

test('marking a hunk Viewed collapses it and posts viewed-state', async ({ page }) => {
  const { captured } = await installMocks(page)
  await openDemoPr(page)

  await expect(page.locator('.hunk-collapsed')).toHaveCount(1)
  // first toggle is src/main.rs hunk 0 (unviewed)
  await page.locator('.viewed-toggle input').first().click()
  await expect(page.locator('.hunk-collapsed')).toHaveCount(2)

  const post = captured.find((c) => c.url.endsWith('/api/prs/42/viewed'))
  expect(post, 'a viewed POST should have fired').toBeTruthy()
  expect(post!.method).toBe('POST')
  expect(post!.postData).toMatchObject({
    file_path: 'src/main.rs',
    content_hash: 'main-h0',
    context_hash: 'main-c0',
    viewed: true,
    head_sha: 'deadbeefdeadbeefdeadbeefdeadbeefdeadbeef',
  })
})

test('progress bar reflects viewed hunks', async ({ page }) => {
  await openDemoPr(page)
  // 1 of 3 pre-viewed
  await expect(page.locator('.progress-label')).toContainText('1/3')
  await page.locator('.viewed-toggle input').first().click()
  await expect(page.locator('.progress-label')).toContainText('2/3')
})

test('staging an inline comment via gutter click', async ({ page }) => {
  await openDemoPr(page)

  await page.locator('.diff-gutter').first().click()
  await expect(page.locator('.composer')).toBeVisible()

  await page.locator('.composer textarea').fill('nit: rename this')
  await page.getByRole('button', { name: 'Add comment' }).click()

  await expect(page.locator('.staged')).toHaveCount(1)
  await expect(page.locator('.staged .comment-body')).toContainText('nit: rename this')
  await expect(page.locator('.draft-count')).toContainText('1 pending comment')
})

test('submitting a review sends verdict + staged comments upstream', async ({ page }) => {
  const { captured } = await installMocks(page)
  await openDemoPr(page)

  // stage one comment
  await page.locator('.diff-gutter').first().click()
  await page.locator('.composer textarea').fill('please fix')
  await page.getByRole('button', { name: 'Add comment' }).click()
  await expect(page.locator('.staged')).toHaveCount(1)

  // open the review panel, pick Approve, submit
  await page.getByRole('button', { name: 'Finish review' }).click()
  await page.getByText('Approve', { exact: true }).click()
  await page.getByRole('button', { name: 'Submit review' }).click()

  await expect
    .poll(() => captured.find((c) => c.url.endsWith('/api/prs/42/review')))
    .toBeTruthy()
  const review = captured.find((c) => c.url.endsWith('/api/prs/42/review'))!
  expect(review.method).toBe('POST')
  const body = review.postData as { event: string; comments: Array<{ path: string; body: string }> }
  expect(body.event).toBe('APPROVE')
  expect(body.comments).toHaveLength(1)
  expect(body.comments[0]).toMatchObject({ path: 'src/main.rs', body: 'please fix' })
})

test('shows GitHub sign-in when unauthenticated', async ({ page }) => {
  // Override the authenticated mock from beforeEach (page.route is last-registered-first).
  await page.route('**/api/auth/me', (r) =>
    r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ authenticated: false }) }),
  )
  await page.goto('/')
  const signin = page.locator('.gh-signin')
  await expect(signin).toBeVisible()
  await expect(signin).toHaveAttribute('href', '/api/auth/login')
  // the app proper should not render
  await expect(page.locator('.topbar')).toHaveCount(0)
})

test('toggles between unified and split views', async ({ page }) => {
  await openDemoPr(page)
  await page.getByRole('button', { name: 'Split' }).click()
  await expect(page.locator('.diff-split')).toHaveCount(2) // one table per non-collapsed file
  await page.getByRole('button', { name: 'Unified' }).click()
  await expect(page.locator('.diff-unified')).toHaveCount(2)
})
