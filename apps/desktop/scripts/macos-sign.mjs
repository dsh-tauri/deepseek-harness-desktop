import { spawnSync } from 'node:child_process'
import { join, resolve } from 'node:path'
import process from 'node:process'

if (process.platform !== 'darwin')
  process.exit(0)

const root = resolve(import.meta.dirname, '..')
const manifest = join(root, '..', '..', 'crates', 'tauri-runtime-electron', 'tools', 'macos-sign', 'Cargo.toml')
const result = spawnSync(
  'cargo',
  [
    'run',
    '--locked',
    '--manifest-path',
    manifest,
    '--',
    join(root, 'src-tauri', 'target', 'electron'),
    join(root, 'src-tauri', 'resources'),
  ],
  { stdio: 'inherit' },
)

if (result.error)
  throw result.error
process.exit(result.status ?? 1)
