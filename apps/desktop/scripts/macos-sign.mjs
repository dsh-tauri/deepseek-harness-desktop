import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { join, resolve } from 'node:path'
import process from 'node:process'
import { refreshSignedAnimatorResources } from '../../../scripts/cua-animator.mjs'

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
if (result.status !== 0)
  process.exit(result.status ?? 1)

const animatorResources = join(root, 'src-tauri', 'resources', 'cua-animations')
if (existsSync(join(animatorResources, 'manifest.json')))
  refreshSignedAnimatorResources(animatorResources, 'darwin', process.arch)
