import { Buffer } from 'node:buffer'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  chmodSync,
  closeSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readFileSync,
  readSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import process from 'node:process'
import { fileURLToPath, pathToFileURL } from 'node:url'

export const CUA_ANIMATOR_PACKAGE = '@deepseek-ai/dsh-cua-animations'
export const CUA_ANIMATOR_VERSION = '0.3.0-rc.5'
export const CUA_ANIMATOR_UPSTREAM_TAG = 'dsh-v0.3.0-rc.5'
export const CUA_ANIMATOR_UPSTREAM_COMMIT = '42235f1263a2e7bd2e07617d27f498dcbb77a261'
export const CUA_ANIMATOR_TARBALL = 'https://registry.npmjs.org/@deepseek-ai/dsh-cua-animations/-/dsh-cua-animations-0.3.0-rc.5.tgz'
export const CUA_ANIMATOR_INTEGRITY = 'sha512-BMmIMZqa+a1tt7W8ooIOVoGrAiuBcJcSq7ZrC6RH/6FPTKUqYw4PqEjUaVF22IHudeBrwQ6kCV00/LL8pse+7w=='
export const CUA_ANIMATOR_PLUGIN_VERSIONS = ['0.3.0-rc.4', '0.3.0-rc.5']

export const CUA_ANIMATOR_TARGETS = {
  win32: {
    x64: { executable: 'dsh-cua-animator.exe', config: 'dsh-cua-animator.exe.config' },
    arm64: { executable: 'dsh-cua-animator.exe', config: 'dsh-cua-animator.exe.config' },
  },
  darwin: {
    x64: { executable: 'dsh-cua-animator', shader: 'WindowBorder.metal' },
    arm64: { executable: 'dsh-cua-animator', shader: 'WindowBorder.metal' },
  },
}

const REPO_ROOT = fileURLToPath(new URL('..', import.meta.url))
const DEFAULT_RESOURCES_DIR = path.join(REPO_ROOT, 'apps/desktop/src-tauri/resources/cua-animations')
const RECORD_FILE = 'dsh-cua-animator.json'
const MANIFEST_FILE = 'manifest.json'

function fail(message) {
  throw new Error(`CUA_ANIMATOR: ${message}`)
}

export function targetName(platform, arch) {
  if (!CUA_ANIMATOR_TARGETS[platform]?.[arch])
    fail(`unsupported target ${platform}-${arch}; supported targets are win32/darwin x64/arm64`)
  return `${platform}-${arch}`
}

export function executableName(platform) {
  if (!CUA_ANIMATOR_TARGETS[platform])
    fail(`unsupported platform ${platform}`)
  return platform === 'win32' ? 'dsh-cua-animator.exe' : 'dsh-cua-animator'
}

export function matchingArchitecture(bytes, target) {
  if (target.platform === 'win32') {
    if (bytes.length < 64 || bytes.readUInt16LE(0) !== 0x5A4D)
      return false
    const offset = bytes.readUInt32LE(0x3C)
    if (offset > bytes.length - 6 || bytes.readUInt32LE(offset) !== 0x4550)
      return false
    const machine = bytes.readUInt16LE(offset + 4)
    return (target.arch === 'x64' && machine === 0x8664) || (target.arch === 'arm64' && machine === 0xAA64)
  }
  if (target.platform === 'darwin') {
    if (bytes.length < 8 || bytes.readUInt32LE(0) !== 0xFEEDFACF)
      return false
    const cpu = bytes.readUInt32LE(4)
    return (target.arch === 'x64' && cpu === 0x01000007) || (target.arch === 'arm64' && cpu === 0x0100000C)
  }
  return false
}

export function sha256Bytes(bytes) {
  return createHash('sha256').update(bytes).digest('hex')
}

function sha256File(file) {
  return sha256Bytes(readFileSync(file))
}

function fileDigests(root, prefix = '') {
  const files = {}
  for (const entry of readdirSync(root, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const relative = prefix ? `${prefix}/${entry.name}` : entry.name
    const absolute = path.join(root, entry.name)
    if (entry.isDirectory()) {
      Object.assign(files, fileDigests(absolute, relative))
      continue
    }
    if (!entry.isFile())
      fail(`unexpected non-file entry in animator output: ${absolute}`)
    files[relative] = sha256File(absolute)
  }
  return files
}

function readJson(file, label) {
  let raw
  try {
    raw = readFileSync(file, 'utf8')
  }
  catch (error) {
    fail(`cannot read ${label} at ${file}: ${error instanceof Error ? error.message : String(error)}`)
  }
  try {
    return JSON.parse(raw)
  }
  catch (error) {
    fail(`cannot parse ${label} at ${file}: ${error instanceof Error ? error.message : String(error)}`)
  }
}

export function verifyTargetDirectory(targetDir, platform, arch, { manifest } = {}) {
  const target = targetName(platform, arch)
  const spec = CUA_ANIMATOR_TARGETS[platform][arch]
  if (!existsSync(targetDir) || !statSync(targetDir).isDirectory())
    fail(`animator target directory is missing: ${targetDir}`)

  const executable = path.join(targetDir, spec.executable)
  if (!existsSync(executable) || !statSync(executable).isFile())
    fail(`animator executable is missing: ${executable}`)
  const bytes = readFileSync(executable)
  if (bytes.length === 0)
    fail(`animator executable is empty: ${executable}`)
  if (!matchingArchitecture(bytes, { platform, arch }))
    fail(`animator executable is not a ${target} binary: ${executable}`)
  const sha256 = sha256Bytes(bytes)

  const recordFile = path.join(targetDir, RECORD_FILE)
  if (!existsSync(recordFile))
    fail(`animator build record is missing: ${recordFile}`)
  const record = readJson(recordFile, 'animator build record')
  if (record.platform !== target)
    fail(`animator build record names ${String(record.platform)}, expected ${target}`)
  if (record.sha256 !== sha256)
    fail(`animator executable (${sha256}) differs from its build record (${String(record.sha256)})`)

  if (spec.shader) {
    const shader = path.join(targetDir, spec.shader)
    if (!existsSync(shader) || !statSync(shader).isFile())
      fail(`animator shader is missing: ${shader}`)
  }
  if (spec.config) {
    const config = path.join(targetDir, spec.config)
    if (!existsSync(config) || !statSync(config).isFile())
      fail(`animator configuration is missing: ${config}`)
  }

  if (manifest !== undefined) {
    const entry = manifest.targets?.[target]
    if (!entry || typeof entry !== 'object')
      fail(`manifest has no entry for ${target}`)
    if (entry.platform !== platform || entry.arch !== arch || entry.entry !== spec.executable)
      fail(`manifest entry for ${target} does not describe ${spec.executable}`)
    if (entry.sha256 !== sha256)
      fail(`manifest executable digest ${String(entry.sha256)} differs from ${sha256}`)
    if (!entry.files || typeof entry.files !== 'object' || Object.keys(entry.files).length === 0)
      fail(`manifest entry for ${target} has no file digests`)
    for (const [relative, expected] of Object.entries(entry.files)) {
      const file = path.join(targetDir, relative)
      if (!existsSync(file) || !statSync(file).isFile())
        fail(`manifest-listed animator file is missing: ${file}`)
      const actual = sha256File(file)
      if (actual !== expected)
        fail(`animator file differs from the manifest: ${file}`)
    }
    const digests = fileDigests(targetDir)
    for (const relative of Object.keys(digests)) {
      if (!(relative in entry.files))
        fail(`animator output contains an unrecorded file: ${path.join(targetDir, relative)}`)
    }
  }

  return { target, platform, arch, version: manifest?.version, executable, sha256 }
}

export function verifyAnimatorResources(resourcesDir, platform, arch) {
  const target = targetName(platform, arch)
  const manifestFile = path.join(resourcesDir, MANIFEST_FILE)
  if (!existsSync(manifestFile))
    fail(`animator resource manifest is missing: ${manifestFile}`)
  const manifest = readJson(manifestFile, 'animator resource manifest')
  if (manifest.package !== CUA_ANIMATOR_PACKAGE)
    fail(`animator resource manifest names ${String(manifest.package)}, expected ${CUA_ANIMATOR_PACKAGE}`)
  if (manifest.version !== CUA_ANIMATOR_VERSION)
    fail(`animator resource version ${String(manifest.version)} does not match pinned ${CUA_ANIMATOR_VERSION}`)
  if (manifest.upstreamTag !== CUA_ANIMATOR_UPSTREAM_TAG || manifest.upstreamCommit !== CUA_ANIMATOR_UPSTREAM_COMMIT)
    fail('animator resource provenance does not match the pinned upstream tag and commit')
  const compatible = manifest.compatiblePluginVersions
  if (!Array.isArray(compatible)
    || compatible.length !== CUA_ANIMATOR_PLUGIN_VERSIONS.length
    || !CUA_ANIMATOR_PLUGIN_VERSIONS.every(version => compatible.includes(version))) {
    fail('animator resource compatible plugin versions do not match the pinned compatibility list')
  }
  const result = verifyTargetDirectory(path.join(resourcesDir, target), platform, arch, { manifest })
  return { ...result, version: manifest.version }
}

export function refreshSignedAnimatorResources(resourcesDir, platform = 'darwin', arch = process.arch) {
  if (platform !== 'darwin')
    fail(`only macOS animator resources are code-signed after build, received ${platform}-${arch}`)
  const target = targetName(platform, arch)
  const spec = CUA_ANIMATOR_TARGETS[platform][arch]
  const manifestFile = path.join(resourcesDir, MANIFEST_FILE)
  if (!existsSync(manifestFile))
    fail(`animator resource manifest is missing: ${manifestFile}`)
  const manifest = readJson(manifestFile, 'animator resource manifest')
  if (manifest.package !== CUA_ANIMATOR_PACKAGE || manifest.version !== CUA_ANIMATOR_VERSION)
    fail('signed animator manifest does not match the pinned package and version')
  if (manifest.upstreamTag !== CUA_ANIMATOR_UPSTREAM_TAG || manifest.upstreamCommit !== CUA_ANIMATOR_UPSTREAM_COMMIT)
    fail('signed animator manifest provenance does not match the pinned upstream tag and commit')
  const compatible = manifest.compatiblePluginVersions
  if (!Array.isArray(compatible)
    || compatible.length !== CUA_ANIMATOR_PLUGIN_VERSIONS.length
    || !CUA_ANIMATOR_PLUGIN_VERSIONS.every(version => compatible.includes(version))) {
    fail('signed animator manifest compatibility list does not match the pinned versions')
  }
  const entry = manifest.targets?.[target]
  if (!entry || entry.platform !== platform || entry.arch !== arch || entry.entry !== spec.executable)
    fail(`signed animator manifest has no matching entry for ${target}`)

  const targetDir = path.join(resourcesDir, target)
  const executable = path.join(targetDir, spec.executable)
  if (!existsSync(executable) || !statSync(executable).isFile())
    fail(`signed animator executable is missing: ${executable}`)
  const bytes = readFileSync(executable)
  if (!matchingArchitecture(bytes, { platform, arch }))
    fail(`signed animator executable is no longer a ${target} binary: ${executable}`)
  const recordFile = path.join(targetDir, RECORD_FILE)
  if (!existsSync(recordFile) || !statSync(recordFile).isFile())
    fail(`animator build record is missing: ${recordFile}`)
  const record = readJson(recordFile, 'animator build record')
  if (record.platform !== target)
    fail(`animator build record names ${String(record.platform)}, expected ${target}`)
  if (entry.sha256 !== record.sha256 || entry.files?.[spec.executable] !== record.sha256)
    fail('animator manifest and build record disagree before refreshing the signed executable digest')

  const sha256 = sha256Bytes(bytes)
  record.sha256 = sha256
  writeFileSync(recordFile, `${JSON.stringify(record, null, 2)}\n`, 'utf8')
  entry.sha256 = sha256
  entry.files = fileDigests(targetDir)
  manifest.targets[target] = entry
  writeFileSync(manifestFile, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8')
  return verifyAnimatorResources(resourcesDir, platform, arch)
}

export function readAsarJson(archiveFile, memberPath) {
  const fd = openSync(archiveFile, 'r')
  try {
    const header = Buffer.alloc(16)
    if (readSync(fd, header, 0, 16, 0) !== 16)
      fail(`cannot read asar header: ${archiveFile}`)
    const headerSize = header.readUInt32LE(4)
    const jsonLength = header.readUInt32LE(12)
    if (header.readUInt32LE(0) !== 4 || jsonLength === 0 || jsonLength > headerSize - 8)
      fail(`invalid asar header: ${archiveFile}`)
    const json = Buffer.alloc(jsonLength)
    readSync(fd, json, 0, jsonLength, 16)
    let node = JSON.parse(json.toString('utf8'))
    for (const segment of memberPath.split('/')) {
      node = node?.files?.[segment]
      if (!node)
        fail(`asar member is missing: ${memberPath} in ${archiveFile}`)
    }
    if (typeof node.offset !== 'string' || typeof node.size !== 'number' || node.unpacked === true)
      fail(`asar member is not a stored file: ${memberPath}`)
    const contents = Buffer.alloc(node.size)
    const dataStart = 8 + headerSize
    readSync(fd, contents, 0, node.size, dataStart + Number(node.offset))
    return JSON.parse(contents.toString('utf8'))
  }
  catch (error) {
    if (error instanceof Error && error.message.startsWith('CUA_ANIMATOR:'))
      throw error
    fail(`cannot read ${memberPath} from ${archiveFile}: ${error instanceof Error ? error.message : String(error)}`)
  }
  finally {
    closeSync(fd)
  }
}

export function verifyCoreCompatibility(archiveFile) {
  const manifest = readAsarJson(archiveFile, `node_modules/${CUA_ANIMATOR_PACKAGE}/package.json`)
  if (manifest.name !== CUA_ANIMATOR_PACKAGE)
    fail(`core archive contains ${String(manifest.name)} instead of ${CUA_ANIMATOR_PACKAGE}`)
  if (!CUA_ANIMATOR_PLUGIN_VERSIONS.includes(manifest.version))
    fail(`core archive carries ${CUA_ANIMATOR_PACKAGE}@${String(manifest.version)}, but the bundled animator is pinned to ${CUA_ANIMATOR_VERSION} and compatible only with ${CUA_ANIMATOR_PLUGIN_VERSIONS.join(', ')}`)
  return { version: manifest.version, package: manifest.name }
}

function downloadPackage(workdir) {
  const expected = CUA_ANIMATOR_INTEGRITY.match(/^sha512-(.+)$/)?.[1]
  if (!expected)
    fail('pinned tarball integrity must use sha512')
  return (async () => {
    const response = await fetch(CUA_ANIMATOR_TARBALL)
    if (!response.ok)
      fail(`tarball download failed (${response.status}): ${CUA_ANIMATOR_TARBALL}`)
    const bytes = Buffer.from(await response.arrayBuffer())
    const actual = createHash('sha512').update(bytes).digest('base64')
    if (actual !== expected)
      fail(`tarball integrity mismatch for ${CUA_ANIMATOR_PACKAGE}@${CUA_ANIMATOR_VERSION}`)
    const archive = path.join(workdir, 'package.tgz')
    writeFileSync(archive, bytes)
    const extracted = path.join(workdir, 'source')
    mkdirSync(extracted, { recursive: true })
    const tar = spawnSync('tar', ['-xzf', 'package.tgz', '-C', 'source'], { cwd: workdir, stdio: 'inherit' })
    if (tar.error)
      throw tar.error
    if (tar.status !== 0)
      fail(`failed to extract ${CUA_ANIMATOR_PACKAGE} tarball (${String(tar.status)})`)
    return path.join(extracted, 'package')
  })()
}

function assertPackageSource(packageDir) {
  const manifest = readJson(path.join(packageDir, 'package.json'), 'upstream package manifest')
  if (manifest.name !== CUA_ANIMATOR_PACKAGE || manifest.version !== CUA_ANIMATOR_VERSION)
    fail(`expected ${CUA_ANIMATOR_PACKAGE}@${CUA_ANIMATOR_VERSION} sources, got ${String(manifest.name)}@${String(manifest.version)}`)
  const buildScript = path.join(packageDir, 'native/build.mjs')
  if (!existsSync(buildScript))
    fail(`upstream native build script is missing: ${buildScript}`)
  return buildScript
}

function checkToolchain(packageDir, env) {
  const buildScript = path.join(packageDir, 'native/build.mjs')
  if (process.platform === 'win32') {
    const version = spawnSync('dotnet', ['--version'], { cwd: packageDir, env, encoding: 'utf8' })
    if (version.error || version.status !== 0)
      fail(`the .NET SDK is required to build the Windows animator: ${version.error?.message ?? version.stderr.trim()}`)
    const major = Number.parseInt(version.stdout.trim().split('.')[0] ?? '', 10)
    if (!Number.isFinite(major) || major < 10)
      fail(`the Windows animator needs .NET SDK 10 or newer (C# 14), found ${version.stdout.trim()}`)
  }
  const check = spawnSync(process.execPath, [buildScript, '--check-toolchain'], { cwd: packageDir, env, encoding: 'utf8' })
  if (check.error)
    throw check.error
  if (check.status !== 0)
    fail(check.stderr.trim() || `upstream animator toolchain check failed (${String(check.status)})`)
}

function writeManifest(resourcesDir, target, entry) {
  const manifestFile = path.join(resourcesDir, MANIFEST_FILE)
  let previous
  if (existsSync(manifestFile)) {
    try {
      previous = JSON.parse(readFileSync(manifestFile, 'utf8'))
    }
    catch {}
  }
  const samePin = previous?.package === CUA_ANIMATOR_PACKAGE
    && previous?.version === CUA_ANIMATOR_VERSION
    && previous?.upstreamTag === CUA_ANIMATOR_UPSTREAM_TAG
    && previous?.upstreamCommit === CUA_ANIMATOR_UPSTREAM_COMMIT
    && Array.isArray(previous?.compatiblePluginVersions)
    && previous.compatiblePluginVersions.length === CUA_ANIMATOR_PLUGIN_VERSIONS.length
    && CUA_ANIMATOR_PLUGIN_VERSIONS.every(version => previous.compatiblePluginVersions.includes(version))
  const previousTargets = samePin && previous?.targets && typeof previous.targets === 'object' ? previous.targets : {}
  const targets = Object.fromEntries(Object.entries(previousTargets)
    .filter(([key, value]) => key === `${value?.platform}-${value?.arch}` && CUA_ANIMATOR_TARGETS[value?.platform]?.[value?.arch]))
  targets[target] = entry
  const manifest = {
    schema: 1,
    package: CUA_ANIMATOR_PACKAGE,
    version: CUA_ANIMATOR_VERSION,
    upstreamTag: CUA_ANIMATOR_UPSTREAM_TAG,
    upstreamCommit: CUA_ANIMATOR_UPSTREAM_COMMIT,
    compatiblePluginVersions: [...CUA_ANIMATOR_PLUGIN_VERSIONS],
    targets: Object.fromEntries(Object.entries(targets).sort(([a], [b]) => a.localeCompare(b))),
  }
  writeFileSync(manifestFile, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8')
  return manifest
}

export async function buildAnimator({
  platform = process.platform,
  arch = process.arch,
  resourcesDir = DEFAULT_RESOURCES_DIR,
  sourceDir,
  env = process.env,
  run = spawnSync,
} = {}) {
  const target = targetName(platform, arch)
  if (process.platform !== platform)
    fail(`this host is ${process.platform}; build ${platform} on a matching runner`)
  if (process.arch !== arch)
    fail(`this host is ${process.arch}; build ${arch} on a matching runner`)

  const workspace = mkdtempSync(path.join(tmpdir(), 'dsh-cua-animator-src-'))
  let staging
  try {
    const packageDir = sourceDir ? path.resolve(sourceDir) : await downloadPackage(workspace)
    assertPackageSource(packageDir)
    checkToolchain(packageDir, env)
    mkdirSync(resourcesDir, { recursive: true })
    staging = path.join(resourcesDir, `.staging-${target}-${process.pid}`)
    rmSync(staging, { recursive: true, force: true })
    mkdirSync(staging, { recursive: true })
    const buildScript = path.join(packageDir, 'native/build.mjs')
    const result = run(process.execPath, [
      buildScript,
      '--arch',
      arch,
      '--output-directory',
      staging,
    ], { cwd: packageDir, env, stdio: 'inherit' })
    if (result.error)
      throw result.error
    if (result.status !== 0)
      fail(`upstream animator build failed (${String(result.status)})`)

    const spec = CUA_ANIMATOR_TARGETS[platform][arch]
    const executable = path.join(staging, spec.executable)
    const record = readJson(path.join(staging, RECORD_FILE), 'animator build record')
    if (record.platform !== target)
      fail(`animator build produced ${String(record.platform)}, expected ${target}`)
    const bytes = readFileSync(executable)
    if (record.sha256 !== sha256Bytes(bytes))
      fail('animator executable differs from the build record written by the upstream build')
    if (!matchingArchitecture(bytes, { platform, arch }))
      fail(`animator executable is not a ${target} binary`)
    if (platform === 'darwin')
      chmodSync(executable, 0o755)

    const destination = path.join(resourcesDir, target)
    rmSync(destination, { recursive: true, force: true })
    renameSync(staging, destination)
    staging = undefined
    const files = fileDigests(destination)
    const entry = {
      platform,
      arch,
      entry: spec.executable,
      sha256: record.sha256,
      files,
    }
    writeManifest(resourcesDir, target, entry)
    return verifyAnimatorResources(resourcesDir, platform, arch)
  }
  finally {
    if (staging)
      rmSync(staging, { recursive: true, force: true })
    rmSync(workspace, { recursive: true, force: true })
  }
}

function parseArgs(argv) {
  const [command, ...rest] = argv
  const options = { command }
  for (let index = 0; index < rest.length; index += 1) {
    const arg = rest[index]
    const value = rest[index + 1]
    if (arg === '--platform' && value)
      options.platform = rest[++index]
    else if (arg === '--arch' && value)
      options.arch = rest[++index]
    else if (arg === '--resources' && value)
      options.resources = rest[++index]
    else if (arg === '--archive' && value)
      options.archive = rest[++index]
    else if (arg === '--source-dir' && value)
      options.sourceDir = rest[++index]
    else
      fail(`unknown argument ${arg}`)
  }
  return options
}

async function main() {
  const options = parseArgs(process.argv.slice(2))
  if (options.command === 'build') {
    if (!options.platform || !options.arch)
      fail('build requires --platform <win32|darwin> and --arch <x64|arm64>')
    const resourcesDir = options.resources ? path.resolve(options.resources) : DEFAULT_RESOURCES_DIR
    const result = await buildAnimator({
      platform: options.platform,
      arch: options.arch,
      resourcesDir,
      sourceDir: options.sourceDir,
    })
    process.stdout.write(`CUA animator built and verified: ${result.target} (${result.version})\n`)
    return
  }
  if (options.command === 'verify') {
    if (!options.platform || !options.arch)
      fail('verify requires --platform <win32|darwin> and --arch <x64|arm64>')
    const resourcesDir = options.resources ? path.resolve(options.resources) : DEFAULT_RESOURCES_DIR
    const result = verifyAnimatorResources(resourcesDir, options.platform, options.arch)
    process.stdout.write(`CUA animator verified: ${result.target} (${result.version}) ${result.executable}\n`)
    return
  }
  if (options.command === 'verify-core') {
    if (!options.archive)
      fail('verify-core requires --archive <core.asar>')
    const result = verifyCoreCompatibility(path.resolve(options.archive))
    process.stdout.write(`DSH core carries compatible ${result.package}@${result.version}\n`)
    return
  }
  fail('usage: cua-animator.mjs <build|verify|verify-core> [options]')
}

const entry = process.argv[1]
if (entry && import.meta.url === pathToFileURL(path.resolve(entry)).href) {
  main().catch((error) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exitCode = 1
  })
}

export {
  DEFAULT_RESOURCES_DIR,
  MANIFEST_FILE,
  RECORD_FILE,
}
