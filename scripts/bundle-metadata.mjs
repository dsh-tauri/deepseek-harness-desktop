import { appendFileSync, readFileSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import process from 'node:process'
import { pathToFileURL } from 'node:url'

const DSH_NPM_NAME = '@deepseek-ai/dsh'
const NPM_REGISTRY_URL = 'https://registry.npmjs.org/'
const NPM_MIRROR_URL = 'https://registry.npmmirror.com/'
const MINIMUM_DSH_VERSION = '0.2.2-rc.1'
const RESOURCES_TOKEN = '$Resources'
const SUPPORTED_DSH_VERSION = /^0\.2\.(\d+)(?:-rc\.([1-9]\d*))?(?:\+[0-9A-Za-z.-]+)?$/

const BUNDLED_DIRS = { pnpm: 'pnpm', dsh: 'dsh', git: 'git' }

function bundleError(message, cause) {
  const error = new Error(`BUNDLE_METADATA: ${message}`)
  if (cause !== undefined)
    error.cause = cause
  return error
}

function readRustStringConst(source, name) {
  const pattern = new RegExp(`pub const ${name}:\\s*&str\\s*=\\s*"([^"]*)"`)
  const match = pattern.exec(source)
  if (!match)
    throw bundleError(`constants.rs is missing string const ${name}`)
  return match[1]
}

export function stripJsonc(raw) {
  let out = ''
  let inString = false
  for (let i = 0; i < raw.length; i += 1) {
    const char = raw[i]
    if (inString) {
      out += char
      if (char === '\\') {
        out += raw[i + 1] ?? ''
        i += 1
      }
      else if (char === '"') {
        inString = false
      }
      continue
    }
    if (char === '"') {
      inString = true
      out += char
      continue
    }
    if (char === '/' && raw[i + 1] === '/') {
      while (i < raw.length && raw[i] !== '\n')
        i += 1
      continue
    }
    if (char === '/' && raw[i + 1] === '*') {
      i += 2
      while (i + 1 < raw.length && !(raw[i] === '*' && raw[i + 1] === '/'))
        i += 1
      i += 1
      continue
    }
    if (char === ',') {
      let next = i + 1
      while (next < raw.length && /\s/.test(raw[next]))
        next += 1
      if (raw[next] === '}' || raw[next] === ']')
        continue
    }
    out += char
  }
  return out
}

function manifestPath(repo) {
  return path.join(repo, 'apps/desktop/src-tauri', 'resources', 'manifest.jsonc')
}

export function readManifest(repo = process.cwd()) {
  const file = manifestPath(repo)
  let raw
  try {
    raw = readFileSync(file, 'utf8')
  }
  catch (error) {
    throw bundleError(`cannot read ${file}`, error)
  }
  try {
    return JSON.parse(stripJsonc(raw.replace(/^\uFEFF/, '')))
  }
  catch (error) {
    throw bundleError(`cannot parse ${file}`, error)
  }
}

export function isSupportedDshVersion(version) {
  if (typeof version !== 'string')
    return false
  const match = SUPPORTED_DSH_VERSION.exec(version)
  if (match === null)
    return false
  return Number(match[1]) >= 2
}

export function mingitAssetName(arch, version) {
  if (arch === 'arm64')
    return `MinGit-${version}-arm64.zip`
  if (arch === 'x64')
    return `MinGit-${version}-64-bit.zip`
  throw bundleError(`MinGit is not available for windows ${arch}`)
}

export function readBuildConstants(repo = process.cwd()) {
  const constantsPath = path.join(repo, 'apps/desktop/src-tauri', 'src', 'config', 'constants.rs')
  let source
  try {
    source = readFileSync(constantsPath, 'utf8')
  }
  catch (error) {
    throw bundleError(`cannot read ${constantsPath}`, error)
  }
  return {
    pnpmVersion: readRustStringConst(source, 'PNPM_VERSION'),
    pnpmBaseUrl: readRustStringConst(source, 'PNPM_BASE_URL'),
    pnpmSha256: readRustStringConst(source, 'PNPM_SHA256'),
    mingitVersion: readRustStringConst(source, 'MINGIT_VERSION'),
    mingitBaseUrl: readRustStringConst(source, 'MINGIT_BASE_URL'),
    mingitX64Sha256: readRustStringConst(source, 'MINGIT_X64_SHA256'),
    mingitArm64Sha256: readRustStringConst(source, 'MINGIT_ARM64_SHA256'),
  }
}

export function bundleTargets(platform, { withGit = false } = {}) {
  const keys = ['pnpm', 'dsh']
  if (platform === 'windows' && withGit)
    keys.push('git')
  return keys
}

export function bundleAssets({ platform, arch, constants, withGit = false }) {
  const assets = {
    pnpm: {
      name: `pnpm-${constants.pnpmVersion}.tgz`,
      url: `${constants.pnpmBaseUrl}pnpm-${constants.pnpmVersion}.tgz`,
      sha256: constants.pnpmSha256,
    },
  }
  if (platform === 'windows' && withGit) {
    const name = mingitAssetName(arch, constants.mingitVersion)
    assets.git = {
      name,
      url: `${constants.mingitBaseUrl}${name}`,
      sha256: arch === 'arm64' ? constants.mingitArm64Sha256 : constants.mingitX64Sha256,
    }
  }
  return assets
}

export function toAssetTable(assets) {
  return Object.entries(assets)
    .map(([key, asset]) => [key, asset.name, asset.url, asset.sha256 ?? ''].join('|'))
    .join('\n')
}

export function applyBundleManifest({ repo = process.cwd(), platform, withGit = false } = {}) {
  if (!['windows', 'macos', 'linux'].includes(platform))
    throw bundleError(`platform must be windows|macos|linux, got ${JSON.stringify(platform)}`)
  const manifest = readManifest(repo)
  const dependencies = manifest?.dependencies
  if (!dependencies || typeof dependencies !== 'object')
    throw bundleError('manifest.jsonc is missing the dependencies section')

  const applied = []
  for (const key of bundleTargets(platform, { withGit })) {
    const spec = dependencies[key]
    if (!spec || typeof spec !== 'object')
      throw bundleError(`manifest.jsonc is missing dependencies.${key}`)
    const managedRoot = `${RESOURCES_TOKEN}/${BUNDLED_DIRS[key]}`
    spec.managedRoot = managedRoot
    spec.overridable = key === 'dsh'
    applied.push(`${key} -> ${managedRoot} (overridable: ${spec.overridable})`)
  }

  const file = manifestPath(repo)
  writeFileSync(file, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8')
  return { file, applied }
}

async function npmJson(url) {
  const response = await fetch(url, {
    headers: {
      'accept': 'application/vnd.npm.install-v1+json',
      'user-agent': 'deepseek-harness-desktop-bundle',
    },
  })
  if (!response.ok)
    throw bundleError(`npm registry ${url} responded ${response.status}`)
  return response.json()
}

export async function resolveLatestDshVersion(fetchJson = npmJson) {
  const documentPath = DSH_NPM_NAME.replace('/', '%2F')
  let document
  try {
    document = await fetchJson(`${NPM_REGISTRY_URL}${documentPath}`)
  }
  catch (primaryError) {
    try {
      document = await fetchJson(`${NPM_MIRROR_URL}${documentPath}`)
    }
    catch {
      throw bundleError(`cannot read ${DSH_NPM_NAME} from the npm registry`, primaryError)
    }
  }
  const latest = document?.['dist-tags']?.latest
  if (typeof latest !== 'string' || latest.length === 0)
    throw bundleError('npm package document has no dist-tags.latest')
  if (!isSupportedDshVersion(latest))
    throw bundleError(`npm dist-tags.latest ${JSON.stringify(latest)} is not a supported 0.2 core (>= ${MINIMUM_DSH_VERSION})`)
  return latest
}

function appendOutputs(outputPath, values) {
  if (!outputPath)
    throw bundleError('GITHUB_OUTPUT is missing')
  const lines = Object.entries(values)
    .filter(([, value]) => value !== undefined && value !== null)
    .map(([key, value]) => `${key}=${value}`)
  appendFileSync(outputPath, `${lines.join('\n')}\n`, 'utf8')
}

function parseArgs(argv) {
  const args = { assets: false, manifest: false, platform: '', arch: '', withGit: false, validateVersion: null }
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]
    if (arg === '--assets')
      args.assets = true
    else if (arg === '--manifest')
      args.manifest = true
    else if (arg === '--with-git')
      args.withGit = true
    else if (arg === '--validate-version')
      args.validateVersion = argv[++i] ?? ''
    else if (arg === '--platform')
      args.platform = argv[++i] ?? ''
    else if (arg === '--arch')
      args.arch = argv[++i] ?? ''
    else
      throw bundleError(`unknown argument ${arg}`)
  }
  return args
}

function requirePlatformArch(args) {
  if (!['windows', 'macos', 'linux'].includes(args.platform))
    throw bundleError(`--platform must be windows|macos|linux, got ${JSON.stringify(args.platform)}`)
  if (!['x64', 'arm64'].includes(args.arch))
    throw bundleError(`--arch must be x64|arm64, got ${JSON.stringify(args.arch)}`)
}

async function main() {
  const args = parseArgs(process.argv.slice(2))
  const repo = process.env.GITHUB_WORKSPACE || process.cwd()

  if (args.validateVersion !== null) {
    if (!isSupportedDshVersion(args.validateVersion))
      throw bundleError(`unsupported core version ${JSON.stringify(args.validateVersion)}; expected the 0.2 series from ${MINIMUM_DSH_VERSION}`)
    return
  }

  const constants = readBuildConstants(repo)

  if (args.assets) {
    requirePlatformArch(args)
    process.stdout.write(`${toAssetTable(bundleAssets({ platform: args.platform, arch: args.arch, constants, withGit: args.withGit }))}\n`)
    return
  }

  if (args.manifest) {
    requirePlatformArch(args)
    const { file, applied } = applyBundleManifest({ repo, platform: args.platform, withGit: args.withGit })
    process.stdout.write(`${file}\n${applied.map(line => `  ${line}`).join('\n')}\n`)
    return
  }

  const dshVersion = await resolveLatestDshVersion()
  appendOutputs(process.env.GITHUB_OUTPUT, {
    pnpm_version: constants.pnpmVersion,
    mingit_version: constants.mingitVersion,
    dsh_version: dshVersion,
  })
}

const entryPoint = process.argv[1]
if (entryPoint && import.meta.url === pathToFileURL(path.resolve(entryPoint)).href) {
  try {
    await main()
  }
  catch (error) {
    const message = error instanceof Error ? error.message : String(error)
    console.error(message.startsWith('BUNDLE_METADATA:') ? message : `BUNDLE_METADATA: ${message}`)
    process.exitCode = 1
  }
}

export {
  BUNDLED_DIRS,
  DSH_NPM_NAME,
  MINIMUM_DSH_VERSION,
  NPM_MIRROR_URL,
  NPM_REGISTRY_URL,
}
