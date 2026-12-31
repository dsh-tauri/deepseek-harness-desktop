import { spawnSync } from 'node:child_process'
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterAll, expect, it } from 'vitest'

const script = fileURLToPath(new URL('./macos-build-retry.sh', import.meta.url))
const root = mkdtempSync(path.join(tmpdir(), 'macos-build-retry-'))
afterAll(() => rmSync(root, { recursive: true, force: true }))

const NOTARY_TIMEOUT = 'failed to bundle project: failed codesign application: failed to notarize app: Error: HTTPError(statusCode: nil, error: Error Domain=NSURLErrorDomain Code=-1001 "The request timed out." UserInfo={NSLocalizedDescription=The request timed out.})'
const NOTARY_OFFLINE = 'failed to notarize app: Error: Error Domain=NSURLErrorDomain Code=-1009 "The Internet connection appears to be offline."'
const TIMESTAMP_MISSING = '/tmp/app/Contents/Frameworks/Helper: A timestamp was expected but was not found.\nError: CommandFailed { command: "codesign", error: Custom { kind: Other, error: "failed to sign app" } }'

function fakePnpm(failures) {
  const dir = mkdtempSync(path.join(root, 'case-'))
  const state = path.join(dir, 'attempts')
  const fake = path.join(dir, 'pnpm')
  failures.forEach((failure, index) => {
    const attempt = index + 1
    writeFileSync(path.join(dir, `message-${attempt}`), `${failure.output}\n`)
    writeFileSync(path.join(dir, `code-${attempt}`), `${failure.code}`)
  })
  writeFileSync(fake, [
    '#!/usr/bin/env bash',
    `dir=${JSON.stringify(dir)}`,
    `state=${JSON.stringify(state)}`,
    'count=$(cat "$state" 2>/dev/null || echo 0)',
    'count=$((count + 1))',
    'echo "$count" > "$state"',
    'echo "invocation $count: $*" >> "$dir/invocations"',
    'if [ -f "$dir/message-$count" ]; then',
    '  echo "fake pnpm stdout before failure on attempt $count"',
    '  cat "$dir/message-$count" >&2',
    '  exit "$(cat "$dir/code-$count")"',
    'fi',
    'echo "fake pnpm build success on attempt $count"',
  ].join('\n'))
  chmodSync(fake, 0o755)
  return { dir, fake, state }
}

function run(case_, env = {}) {
  return spawnSync('bash', [script, '--', 'bash', case_.fake, 'tauri', 'build', '--target', 'x86_64-apple-darwin'], {
    cwd: case_.dir,
    encoding: 'utf8',
    env: {
      ...process.env,
      MACOS_BUILD_ATTEMPTS: '3',
      MACOS_BUILD_RETRY_DELAY_SECONDS: '0',
      MACOS_BUILD_LOG_PREFIX: 'tauri-build',
      ...env,
    },
  })
}

function attempts(case_) {
  return readFileSync(case_.state, 'utf8').trim()
}

function log(case_, attempt) {
  return readFileSync(path.join(case_.dir, `tauri-build-${attempt}.log`), 'utf8')
}

it('propagates a failed build status even when tee writes the log successfully', () => {
  const case_ = fakePnpm([{ code: 7, output: 'error: simulated compiler failure' }])
  const result = run(case_)
  expect(result.error).toBeUndefined()
  expect(result.status).toBe(7)
  expect(attempts(case_)).toBe('1')
  expect(log(case_, 1)).toContain('error: simulated compiler failure')
  expect(result.stderr).toContain('non-transient failure')
})

it('does not retry when the first build attempt succeeds', () => {
  const case_ = fakePnpm([])
  const result = run(case_)
  expect(result.status).toBe(0)
  expect(attempts(case_)).toBe('1')
  expect(log(case_, 1)).toContain('fake pnpm build success on attempt 1')
  expect(result.stderr).not.toContain('retrying in')
})

it('retries a transient notary timeout and succeeds on the final allowed attempt', () => {
  const case_ = fakePnpm([
    { code: 1, output: NOTARY_TIMEOUT },
    { code: 1, output: NOTARY_TIMEOUT },
  ])
  const result = run(case_)
  expect(result.status).toBe(0)
  expect(attempts(case_)).toBe('3')
  expect(log(case_, 1)).toContain('NSURLErrorDomain Code=-1001')
  expect(log(case_, 2)).toContain('NSURLErrorDomain Code=-1001')
  expect(log(case_, 3)).toContain('fake pnpm build success on attempt 3')
  expect(result.stderr).toContain('notarization network failure on attempt 1/3')
  expect(result.stderr).toContain('notarization network failure on attempt 2/3')
  expect(result.stdout).toContain('attempt 3/3 succeeded')
})

it('fails with the last command status when transient notary failures exhaust all attempts', () => {
  const case_ = fakePnpm([
    { code: 65, output: NOTARY_OFFLINE },
    { code: 65, output: NOTARY_OFFLINE },
    { code: 65, output: NOTARY_OFFLINE },
  ])
  const result = run(case_, { MACOS_BUILD_ATTEMPTS: '3' })
  expect(result.status).toBe(65)
  expect(attempts(case_)).toBe('3')
  expect(existsSync(path.join(case_.dir, 'tauri-build-3.log'))).toBe(true)
  expect(log(case_, 3)).toContain('NSURLErrorDomain Code=-1009')
  expect(result.stderr).toContain('notarization network failure persisted after 3 attempts')
})

it('retries a transient codesign timestamp failure and keeps the original diagnostics', () => {
  const case_ = fakePnpm([{ code: 1, output: TIMESTAMP_MISSING }])
  const result = run(case_, { MACOS_BUILD_ATTEMPTS: '3' })
  expect(result.status).toBe(0)
  expect(attempts(case_)).toBe('2')
  expect(log(case_, 1)).toContain('A timestamp was expected but was not found.')
  expect(log(case_, 1)).toContain('Error: CommandFailed { command: "codesign"')
  expect(log(case_, 2)).toContain('fake pnpm build success on attempt 2')
  expect(result.stderr).toContain('codesign timestamp service failure on attempt 1/3')
})

it('fails immediately on a non-transient codesign error', () => {
  const case_ = fakePnpm([{
    code: 1,
    output: 'resource signature verification failed: /tmp/app\nError: CommandFailed { command: "codesign", error: Custom { kind: Other, error: "failed to sign app" } }',
  }])
  const result = run(case_, { MACOS_BUILD_ATTEMPTS: '3' })
  expect(result.status).toBe(1)
  expect(attempts(case_)).toBe('1')
  expect(result.stderr).toContain('non-transient failure')
  expect(result.stderr).not.toContain('retrying in')
})

it('fails immediately on a deterministic notarization rejection', () => {
  const case_ = fakePnpm([{
    code: 1,
    output: 'failed to notarize app: Error: HTTPError(statusCode: 403, error: Forbidden: The binary is not signed with a valid Developer ID certificate.)',
  }])
  const result = run(case_, { MACOS_BUILD_ATTEMPTS: '3' })
  expect(result.status).toBe(1)
  expect(attempts(case_)).toBe('1')
  expect(result.stderr).toContain('non-transient failure')
  expect(result.stderr).not.toContain('retrying in')
})
