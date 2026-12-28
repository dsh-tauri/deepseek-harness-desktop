import { Buffer } from 'node:buffer'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import {
  buildAnimator,
  CUA_ANIMATOR_PACKAGE,
  CUA_ANIMATOR_PLUGIN_VERSIONS,
  CUA_ANIMATOR_UPSTREAM_COMMIT,
  CUA_ANIMATOR_UPSTREAM_TAG,
  CUA_ANIMATOR_VERSION,
  executableName,
  MANIFEST_FILE,
  matchingArchitecture,
  readAsarJson,
  RECORD_FILE,
  refreshSignedAnimatorResources,
  sha256Bytes,
  targetName,
  verifyAnimatorResources,
  verifyCoreCompatibility,
} from './cua-animator.mjs'

const roots = []

afterEach(() => {
  for (const root of roots.splice(0))
    rmSync(root, { recursive: true, force: true })
})

function scratch() {
  const root = mkdtempSync(path.join(tmpdir(), 'cua-animator-test-'))
  roots.push(root)
  return root
}

function pe(arch) {
  const bytes = Buffer.alloc(0x80)
  bytes.writeUInt16LE(0x5A4D, 0)
  bytes.writeUInt32LE(0x40, 0x3C)
  bytes.writeUInt32LE(0x4550, 0x40)
  bytes.writeUInt16LE(arch === 'x64' ? 0x8664 : 0xAA64, 0x44)
  return bytes
}

function macho(arch) {
  const bytes = Buffer.alloc(32)
  bytes.writeUInt32LE(0xFEEDFACF, 0)
  bytes.writeUInt32LE(arch === 'x64' ? 0x01000007 : 0x0100000C, 4)
  return bytes
}

function writeResources(root, { platform = 'win32', arch = 'x64', executableBytes } = {}) {
  const target = `${platform}-${arch}`
  const executable = platform === 'win32' ? 'dsh-cua-animator.exe' : 'dsh-cua-animator'
  const dir = path.join(root, target)
  mkdirSync(dir, { recursive: true })
  const binary = executableBytes ?? (platform === 'win32' ? pe(arch) : macho(arch))
  const files = {
    [executable]: sha256Bytes(binary),
  }
  writeFileSync(path.join(dir, executable), binary)
  const companion = platform === 'win32' ? `${executable}.config` : 'WindowBorder.metal'
  const companionBytes = Buffer.from('companion asset')
  writeFileSync(path.join(dir, companion), companionBytes)
  files[companion] = sha256Bytes(companionBytes)
  const record = Buffer.from(JSON.stringify({ platform: target, sha256: sha256Bytes(binary) }))
  writeFileSync(path.join(dir, RECORD_FILE), record)
  files[RECORD_FILE] = sha256Bytes(record)
  writeFileSync(path.join(root, MANIFEST_FILE), JSON.stringify({
    schema: 1,
    package: CUA_ANIMATOR_PACKAGE,
    version: CUA_ANIMATOR_VERSION,
    upstreamTag: CUA_ANIMATOR_UPSTREAM_TAG,
    upstreamCommit: CUA_ANIMATOR_UPSTREAM_COMMIT,
    compatiblePluginVersions: [...CUA_ANIMATOR_PLUGIN_VERSIONS],
    targets: {
      [target]: {
        platform,
        arch,
        entry: executable,
        sha256: sha256Bytes(binary),
        files,
      },
    },
  }, null, 2))
  return { dir, target, executable, companion }
}

function writeAsar(file, member, value) {
  const content = Buffer.from(JSON.stringify(value))
  const segments = member.split('/')
  const leaf = { size: content.length, offset: '0' }
  const tree = { files: {} }
  let node = tree
  for (const [index, segment] of segments.entries()) {
    if (index === segments.length - 1) {
      node.files[segment] = leaf
    }
    else {
      node.files[segment] = { files: {} }
      node = node.files[segment]
    }
  }
  let json = Buffer.from(JSON.stringify(tree))
  const padding = (4 - (json.length % 4)) % 4
  json = Buffer.concat([json, Buffer.alloc(padding, 0x20)])
  const headerSize = 8 + json.length
  const head = Buffer.alloc(16)
  head.writeUInt32LE(4, 0)
  head.writeUInt32LE(headerSize, 4)
  head.writeUInt32LE(4 + json.length, 8)
  head.writeUInt32LE(json.length, 12)
  writeFileSync(file, Buffer.concat([head, json, content]))
}

describe('matchingArchitecture', () => {
  it('accepts PE and Mach-O executables for the requested target only', () => {
    expect(matchingArchitecture(pe('x64'), { platform: 'win32', arch: 'x64' })).toBe(true)
    expect(matchingArchitecture(pe('arm64'), { platform: 'win32', arch: 'arm64' })).toBe(true)
    expect(matchingArchitecture(pe('arm64'), { platform: 'win32', arch: 'x64' })).toBe(false)
    expect(matchingArchitecture(macho('x64'), { platform: 'darwin', arch: 'x64' })).toBe(true)
    expect(matchingArchitecture(macho('arm64'), { platform: 'darwin', arch: 'arm64' })).toBe(true)
    expect(matchingArchitecture(macho('x64'), { platform: 'darwin', arch: 'arm64' })).toBe(false)
    expect(matchingArchitecture(Buffer.from('not a binary'), { platform: 'win32', arch: 'x64' })).toBe(false)
  })
})

describe('platform scope', () => {
  it('rejects unsupported targets and never builds for another host platform', async () => {
    expect(() => targetName('linux', 'x64')).toThrow(/unsupported target linux-x64/)
    expect(() => executableName('linux')).toThrow(/unsupported platform linux/)
    const other = process.platform === 'win32' ? 'darwin' : 'win32'
    await expect(buildAnimator({ platform: other, arch: process.arch })).rejects.toThrow(new RegExp(`build ${other} on a matching runner`))
  })

  it('fails fast without touching existing resources when the native toolchain is unavailable', async () => {
    const root = scratch()
    const source = path.join(root, 'source')
    mkdirSync(path.join(source, 'native'), { recursive: true })
    writeFileSync(path.join(source, 'package.json'), JSON.stringify({
      name: CUA_ANIMATOR_PACKAGE,
      version: CUA_ANIMATOR_VERSION,
    }))
    writeFileSync(path.join(source, 'native/build.mjs'), [
      'if (process.argv.includes("--check-toolchain")) {',
      '  console.error("missing animator toolchain fixture")',
      '  process.exit(2)',
      '}',
      'process.exit(1)',
    ].join('\n'))
    const resources = path.join(root, 'resources')
    mkdirSync(resources, { recursive: true })
    writeFileSync(path.join(resources, 'existing.txt'), 'keep')
    const expected = process.platform === 'win32' || process.platform === 'darwin'
      ? /the \.NET SDK is required|missing animator toolchain fixture/
      : /unsupported target/
    await expect(buildAnimator({
      platform: process.platform,
      arch: process.arch,
      resourcesDir: resources,
      sourceDir: source,
      env: { ...process.env, PATH: '' },
    })).rejects.toThrow(expected)
    expect(readFileSync(path.join(resources, 'existing.txt'), 'utf8')).toBe('keep')
  })
})

describe('verifyAnimatorResources', () => {
  it('accepts a complete Windows resource directory whose hashes and architecture match', () => {
    const root = scratch()
    writeResources(root)
    const result = verifyAnimatorResources(root, 'win32', 'x64')
    expect(result.target).toBe('win32-x64')
    expect(result.version).toBe(CUA_ANIMATOR_VERSION)
    expect(readFileSync(result.executable).subarray(0, 2).toString()).toBe('MZ')
  })

  it('accepts a complete macOS resource directory with the border shader', () => {
    const root = scratch()
    const { dir } = writeResources(root, { platform: 'darwin', arch: 'arm64' })
    const result = verifyAnimatorResources(root, 'darwin', 'arm64')
    expect(result.target).toBe('darwin-arm64')
    expect(readFileSync(path.join(dir, 'WindowBorder.metal'), 'utf8')).toBe('companion asset')
  })

  it('fails when the executable is missing, has the wrong architecture, or a companion was altered', () => {
    const missing = scratch()
    writeResources(missing)
    rmSync(path.join(missing, 'win32-x64', 'dsh-cua-animator.exe'))
    expect(() => verifyAnimatorResources(missing, 'win32', 'x64')).toThrow(/executable is missing/)

    const wrongArch = scratch()
    writeResources(wrongArch, { executableBytes: pe('arm64') })
    expect(() => verifyAnimatorResources(wrongArch, 'win32', 'x64')).toThrow(/not a win32-x64 binary/)

    const tampered = scratch()
    const { dir } = writeResources(tampered)
    writeFileSync(path.join(dir, 'dsh-cua-animator.exe.config'), 'changed')
    expect(() => verifyAnimatorResources(tampered, 'win32', 'x64')).toThrow(/differs from the manifest/)
  })

  it('fails when the manifest pin differs from the animator version', () => {
    const root = scratch()
    writeResources(root)
    const manifest = JSON.parse(readFileSync(path.join(root, MANIFEST_FILE), 'utf8'))
    manifest.version = '0.3.0-rc.4'
    writeFileSync(path.join(root, MANIFEST_FILE), JSON.stringify(manifest))
    expect(() => verifyAnimatorResources(root, 'win32', 'x64')).toThrow(/does not match pinned/)
  })

  it('fails when the manifest compatibility list is wider than the pinned versions', () => {
    const root = scratch()
    writeResources(root)
    const manifest = JSON.parse(readFileSync(path.join(root, MANIFEST_FILE), 'utf8'))
    manifest.compatiblePluginVersions = [...CUA_ANIMATOR_PLUGIN_VERSIONS, '0.4.0-rc.1']
    writeFileSync(path.join(root, MANIFEST_FILE), JSON.stringify(manifest))
    expect(() => verifyAnimatorResources(root, 'win32', 'x64')).toThrow(/compatible plugin versions/)
  })

  it('records the post-signature macOS helper digest without changing the pinned provenance', () => {
    const root = scratch()
    const { dir, executable, target } = writeResources(root, { platform: 'darwin', arch: 'arm64' })
    const signed = Buffer.concat([readFileSync(path.join(dir, executable)), Buffer.from('developer-id-signature')])
    writeFileSync(path.join(dir, executable), signed)
    expect(() => verifyAnimatorResources(root, 'darwin', 'arm64')).toThrow(/differs from its build record/)

    const refreshed = refreshSignedAnimatorResources(root, 'darwin', 'arm64')
    expect(refreshed.sha256).toBe(sha256Bytes(signed))
    expect(verifyAnimatorResources(root, 'darwin', 'arm64').sha256).toBe(sha256Bytes(signed))
    const manifest = JSON.parse(readFileSync(path.join(root, MANIFEST_FILE), 'utf8'))
    const record = JSON.parse(readFileSync(path.join(dir, RECORD_FILE), 'utf8'))
    expect(record.sha256).toBe(sha256Bytes(signed))
    expect(record.platform).toBe(target)
    expect(manifest.version).toBe(CUA_ANIMATOR_VERSION)
    expect(manifest.upstreamTag).toBe(CUA_ANIMATOR_UPSTREAM_TAG)
    expect(manifest.upstreamCommit).toBe(CUA_ANIMATOR_UPSTREAM_COMMIT)
    expect(manifest.targets[target].sha256).toBe(sha256Bytes(signed))
    expect(() => refreshSignedAnimatorResources(root, 'win32', 'x64')).toThrow(/only macOS/)
  })
})

describe('verifyCoreCompatibility', () => {
  it('accepts only the explicitly compatible animation plugin versions inside the packaged core archive', () => {
    const root = scratch()
    const archive = path.join(root, 'core.asar')
    const member = `node_modules/${CUA_ANIMATOR_PACKAGE}/package.json`
    writeAsar(archive, member, { name: CUA_ANIMATOR_PACKAGE, version: CUA_ANIMATOR_VERSION })
    expect(verifyCoreCompatibility(archive)).toEqual({ package: CUA_ANIMATOR_PACKAGE, version: CUA_ANIMATOR_VERSION })
    expect(readAsarJson(archive, member).version).toBe(CUA_ANIMATOR_VERSION)

    writeAsar(archive, member, { name: CUA_ANIMATOR_PACKAGE, version: '0.3.0-rc.4' })
    expect(verifyCoreCompatibility(archive)).toEqual({ package: CUA_ANIMATOR_PACKAGE, version: '0.3.0-rc.4' })

    for (const version of ['0.3.0-rc.6', '0.4.0-rc.1']) {
      writeAsar(archive, member, { name: CUA_ANIMATOR_PACKAGE, version })
      expect(() => verifyCoreCompatibility(archive)).toThrow(/compatible only with 0\.3\.0-rc\.4, 0\.3\.0-rc\.5/)
    }
  })
})
