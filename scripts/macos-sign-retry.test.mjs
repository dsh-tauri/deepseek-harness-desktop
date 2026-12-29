import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import process from 'node:process'
import { afterAll, expect, it } from 'vitest'
import { isTransientTimestampFailure, runSigningCommand } from '../apps/desktop/scripts/macos-sign-runner.mjs'

const root = mkdtempSync(path.join(tmpdir(), 'macos-sign-retry-'))
const fakeCargo = path.join(root, 'fake-cargo.mjs')
writeFileSync(fakeCargo, [
  'import { existsSync, readFileSync, writeFileSync } from "node:fs"',
  'import path from "node:path"',
  'const dir = process.argv[2]',
  'const state = path.join(dir, "attempts")',
  'const count = Number((existsSync(state) ? readFileSync(state, "utf8") : "0")) + 1',
  'writeFileSync(state, String(count))',
  'const codeFile = path.join(dir, "code-" + count)',
  'if (existsSync(codeFile)) {',
  '  process.stdout.write("fake cargo stdout attempt " + count + "\\n")',
  '  process.stderr.write(readFileSync(path.join(dir, "message-" + count), "utf8"))',
  '  process.exit(Number(readFileSync(codeFile, "utf8")))',
  '}',
  'process.stdout.write("fake cargo success attempt " + count + "\\n")',
].join('\n'))

afterAll(() => rmSync(root, { recursive: true, force: true }))

const TIMESTAMP_MISSING = '/tmp/app/Helper: A timestamp was expected but was not found.\nError: CommandFailed { command: "codesign", error: Custom { kind: Other, error: "failed to sign app" } }\n'

function fakeSigner(failures) {
  const dir = mkdtempSync(path.join(root, 'case-'))
  failures.forEach((failure, index) => {
    const attempt = index + 1
    writeFileSync(path.join(dir, `message-${attempt}`), failure.output)
    writeFileSync(path.join(dir, `code-${attempt}`), `${failure.code}`)
  })
  return dir
}

async function run(dir, { attempts = 3, retryDelayMs = 0, sleep } = {}) {
  const stdout = []
  const stderr = []
  const result = await runSigningCommand({
    command: process.execPath,
    args: [fakeCargo, dir],
    attempts,
    retryDelayMs,
    sleep,
    stdout: { write: chunk => stdout.push(chunk.toString()) },
    stderr: { write: chunk => stderr.push(chunk.toString()) },
  })
  return {
    status: result.status,
    attempts: readFileSync(path.join(dir, 'attempts'), 'utf8').trim(),
    stdout: stdout.join(''),
    stderr: stderr.join(''),
  }
}

it('succeeds on the first signing attempt without retrying', async () => {
  const dir = fakeSigner([])
  const result = await run(dir)
  expect(result.status).toBe(0)
  expect(result.attempts).toBe('1')
  expect(result.stdout).toContain('[macos-sign] attempt 1/3')
  expect(result.stdout).toContain('fake cargo success attempt 1')
  expect(result.stderr).not.toContain('retrying')
})

it('retries a transient codesign timestamp failure and preserves original output', async () => {
  const dir = fakeSigner([{ code: 65, output: TIMESTAMP_MISSING }])
  const result = await run(dir, { attempts: 3 })
  expect(result.status).toBe(0)
  expect(result.attempts).toBe('2')
  expect(result.stderr).toContain('[macos-sign] attempt 1/3 failed with exit code 65')
  expect(result.stderr).toContain('transient codesign timestamp failure; retrying in 0ms')
  expect(result.stderr).toContain('A timestamp was expected but was not found.')
  expect(result.stderr).toContain('Error: CommandFailed { command: "codesign"')
  expect(result.stdout).toContain('fake cargo success attempt 2')
})

it('waits for the configured delay before retrying a transient failure', async () => {
  const dir = fakeSigner([{ code: 65, output: TIMESTAMP_MISSING }])
  const sleeps = []
  const result = await run(dir, {
    attempts: 2,
    retryDelayMs: 1500,
    sleep: (ms) => {
      sleeps.push(ms)
      return Promise.resolve()
    },
  })
  expect(result.status).toBe(0)
  expect(result.attempts).toBe('2')
  expect(sleeps).toEqual([1500])
})

it('fails with the last status when timestamp failures exhaust all attempts', async () => {
  const dir = fakeSigner([
    { code: 65, output: TIMESTAMP_MISSING },
    { code: 65, output: TIMESTAMP_MISSING },
    { code: 65, output: TIMESTAMP_MISSING },
  ])
  const result = await run(dir, { attempts: 3 })
  expect(result.status).toBe(65)
  expect(result.attempts).toBe('3')
  expect(result.stderr).toContain('codesign timestamp failure persisted after 3 attempts (exit code 65)')
  expect(result.stderr.split('A timestamp was expected but was not found.').length - 1).toBe(3)
})

it('does not retry a non-transient signing failure', async () => {
  const dir = fakeSigner([{
    code: 1,
    output: 'resource signature verification failed: /tmp/app/Helper\nError: CommandFailed { command: "codesign", error: Custom { kind: Other, error: "failed to sign app" } }\n',
  }])
  const result = await run(dir, { attempts: 3 })
  expect(result.status).toBe(1)
  expect(result.attempts).toBe('1')
  expect(result.stderr).toContain('non-transient signing failure (exit code 1); not retrying')
  expect(result.stderr).not.toContain('retrying in')
})

it('classifies only explicit timestamp service failures as transient', () => {
  expect(isTransientTimestampFailure(TIMESTAMP_MISSING)).toBe(true)
  expect(isTransientTimestampFailure('The timestamp service is not available.')).toBe(true)
  expect(isTransientTimestampFailure('unable to communicate with the timestamp service')).toBe(true)
  expect(isTransientTimestampFailure('resource signature verification failed')).toBe(false)
  expect(isTransientTimestampFailure('code object is not signed at all')).toBe(false)
})
