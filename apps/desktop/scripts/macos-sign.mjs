import { join, resolve } from 'node:path'
import process from 'node:process'
import { runSigningCommand } from './macos-sign-runner.mjs'

if (process.platform !== 'darwin')
  process.exit(0)

const root = resolve(import.meta.dirname, '..')
const manifest = join(root, '..', '..', 'crates', 'tauri-runtime-electron', 'tools', 'macos-sign', 'Cargo.toml')

function integerFromEnv(name, fallback, minimum) {
  const raw = process.env[name]
  if (raw === undefined || raw === '')
    return fallback
  if (!/^\d+$/.test(raw) || Number(raw) < minimum)
    throw new Error(`${name} must be an integer >= ${minimum}`)
  return Number(raw)
}

const result = await runSigningCommand({
  command: 'cargo',
  args: [
    'run',
    '--locked',
    '--manifest-path',
    manifest,
    '--',
    join(root, 'src-tauri', 'target', 'electron'),
    join(root, 'src-tauri', 'resources'),
  ],
  attempts: integerFromEnv('MACOS_SIGN_ATTEMPTS', 3, 1),
  retryDelayMs: integerFromEnv('MACOS_SIGN_RETRY_DELAY_SECONDS', 30, 0) * 1000,
})

process.exitCode = result.status
