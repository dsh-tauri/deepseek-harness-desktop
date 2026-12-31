import { spawnSync } from 'node:child_process'
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import process from 'node:process'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { afterAll, expect, it } from 'vitest'

const script = fileURLToPath(new URL('./macos-build-retry.sh', import.meta.url))
const runner = fileURLToPath(new URL('../apps/desktop/scripts/macos-sign-runner.mjs', import.meta.url))
const root = mkdtempSync(path.join(tmpdir(), 'macos-sign-build-retry-'))
afterAll(() => rmSync(root, { recursive: true, force: true }))

const TIMESTAMP_MISSING = '/tmp/app/Helper: A timestamp was expected but was not found.\nError: CommandFailed { command: "codesign", error: Custom { kind: Other, error: "failed to sign app" } }\n'
const NOTARY_REJECTED = 'failed to notarize app: Error: HTTPError(statusCode: 403, error: Forbidden: The binary is not signed with a valid Developer ID certificate.)'
const SIGNATURE_INVALID = 'resource signature verification failed: /tmp/app/Helper\nError: CommandFailed { command: "codesign", error: Custom { kind: Other, error: "failed to sign app" } }'

function scenarioCase(scenario) {
  const dir = mkdtempSync(path.join(root, 'case-'))
  const fakeCargo = path.join(dir, 'fake-cargo.mjs')
  writeFileSync(fakeCargo, [
    'import { existsSync, readFileSync, writeFileSync } from "node:fs"',
    'import path from "node:path"',
    'const dir = process.argv[2]',
    'const state = path.join(dir, "sign-attempts")',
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

  const fakePnpm = path.join(dir, 'fake-pnpm.mjs')
  writeFileSync(fakePnpm, [
    'import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs"',
    'import path from "node:path"',
    'import process from "node:process"',
    `import { runSigningCommand } from ${JSON.stringify(pathToFileURL(runner).href)}`,
    'const dir = process.argv[2]',
    'const cargo = process.argv[3]',
    'const state = path.join(dir, "build-attempts")',
    'const buildAttempt = Number((existsSync(state) ? readFileSync(state, "utf8") : "0")) + 1',
    'writeFileSync(state, String(buildAttempt))',
    'const scenario = JSON.parse(readFileSync(path.join(dir, "scenario.json"), "utf8"))',
    'const signDir = path.join(dir, "sign-" + buildAttempt)',
    'mkdirSync(signDir, { recursive: true })',
    ';(scenario.signFailures ?? []).forEach((failure, index) => {',
    '  writeFileSync(path.join(signDir, "message-" + (index + 1)), failure.output)',
    '  writeFileSync(path.join(signDir, "code-" + (index + 1)), String(failure.code))',
    '})',
    'const result = await runSigningCommand({',
    '  command: process.execPath,',
    '  args: [cargo, signDir],',
    '  attempts: scenario.signAttempts ?? 3,',
    '  retryDelayMs: 0,',
    '})',
    'if (result.status !== 0)',
    '  process.exit(result.status)',
    'const after = scenario.afterSign',
    'if (after) {',
    '  if (after.stderr) process.stderr.write(after.stderr + "\\n")',
    '  if (after.stdout) process.stdout.write(after.stdout + "\\n")',
    '  process.exit(after.code ?? 1)',
    '}',
    'process.stdout.write("fake build completed\\n")',
  ].join('\n'))

  const fake = path.join(dir, 'pnpm')
  writeFileSync(fake, `#!/usr/bin/env bash\nexec ${JSON.stringify(process.execPath)} ${JSON.stringify(fakePnpm)} ${JSON.stringify(dir)} ${JSON.stringify(fakeCargo)} "$@"\n`)
  chmodSync(fake, 0o755)
  writeFileSync(path.join(dir, 'scenario.json'), JSON.stringify(scenario))
  return { dir, fake }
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

function readCount(case_, name) {
  return readFileSync(path.join(case_.dir, name), 'utf8').trim()
}

function signAttempts(case_, buildAttempt) {
  return readFileSync(path.join(case_.dir, `sign-${buildAttempt}`, 'sign-attempts'), 'utf8').trim()
}

function buildLog(case_, attempt) {
  return readFileSync(path.join(case_.dir, `tauri-build-${attempt}.log`), 'utf8')
}

function signResult(case_, attempt) {
  return JSON.parse(readFileSync(path.join(case_.dir, `tauri-build-${attempt}.sign-result.json`), 'utf8'))
}

it('does not retry the build when a recovered signing timestamp failure is followed by a deterministic notary rejection', () => {
  const case_ = scenarioCase({
    signFailures: [{ code: 65, output: TIMESTAMP_MISSING }],
    afterSign: { code: 23, stderr: NOTARY_REJECTED },
  })
  const result = run(case_)
  expect(result.status).toBe(23)
  expect(readCount(case_, 'build-attempts')).toBe('1')
  expect(signAttempts(case_, 1)).toBe('2')
  const log = buildLog(case_, 1)
  expect(log).toContain('A timestamp was expected but was not found.')
  expect(log).toContain('[macos-sign] attempt 2/3 succeeded')
  expect(log).toContain(NOTARY_REJECTED)
  expect(result.stderr).toContain('non-transient failure on attempt 1/3')
  expect(result.stderr).not.toContain('retrying in')
  expect(signResult(case_, 1)).toMatchObject({ status: 'success', attempt: 2, exitCode: 0 })
})

it('keeps recovered signing diagnostics and succeeds without retrying the build', () => {
  const case_ = scenarioCase({
    signFailures: [{ code: 65, output: TIMESTAMP_MISSING }],
  })
  const result = run(case_)
  expect(result.status).toBe(0)
  expect(readCount(case_, 'build-attempts')).toBe('1')
  expect(signAttempts(case_, 1)).toBe('2')
  const log = buildLog(case_, 1)
  expect(log).toContain('A timestamp was expected but was not found.')
  expect(log).toContain('[macos-sign] attempt 2/3 succeeded')
  expect(log).toContain('fake build completed')
  expect(result.stdout).toContain('[macos-build] attempt 1/3 succeeded')
  expect(result.stdout).not.toContain('::warning::[macos-build]')
  expect(signResult(case_, 1)).toMatchObject({ status: 'success', attempt: 2 })
})

it('retries the build when timestamp failures are reported as exhausted, then fails with the real status', () => {
  const case_ = scenarioCase({
    signFailures: [
      { code: 65, output: TIMESTAMP_MISSING },
      { code: 65, output: TIMESTAMP_MISSING },
      { code: 65, output: TIMESTAMP_MISSING },
    ],
  })
  const result = run(case_, { MACOS_BUILD_ATTEMPTS: '2' })
  expect(result.status).toBe(65)
  expect(readCount(case_, 'build-attempts')).toBe('2')
  expect(signAttempts(case_, 1)).toBe('3')
  expect(signAttempts(case_, 2)).toBe('3')
  expect(result.stderr).toContain('codesign timestamp service failure on attempt 1/2')
  expect(result.stderr).toContain('codesign timestamp service failure persisted after 2 attempts (exit code 65')
  for (const attempt of [1, 2]) {
    expect(buildLog(case_, attempt)).toContain('codesign timestamp failure persisted after 3 attempts (exit code 65)')
    expect(signResult(case_, attempt)).toMatchObject({ status: 'failed', failureClass: 'transient-timestamp', attempt: 3, exitCode: 65 })
  }
})

it('does not retry a non-transient signing failure reported by the runner', () => {
  const case_ = scenarioCase({
    signFailures: [{ code: 1, output: SIGNATURE_INVALID }],
  })
  const result = run(case_)
  expect(result.status).toBe(1)
  expect(readCount(case_, 'build-attempts')).toBe('1')
  expect(signAttempts(case_, 1)).toBe('1')
  expect(result.stderr).toContain('non-transient failure on attempt 1/3')
  expect(result.stderr).not.toContain('retrying in')
  expect(signResult(case_, 1)).toMatchObject({ status: 'failed', failureClass: 'non-transient', attempt: 1, exitCode: 1 })
})
