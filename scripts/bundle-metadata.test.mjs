import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, expect, it, vi } from 'vitest'
import { applyBundleManifest, bundleAssets, isSupportedDshVersion, MINIMUM_DSH_VERSION, nodeAssetName, NPM_MIRROR_URL, NPM_REGISTRY_URL, readBuildConstants, readManifest, resolveLatestDshVersion, toAssetTable } from './bundle-metadata.mjs'

vi.mock('../packages/builtin-plugin-remote/src/host/service/gateway.auth.ts', () => ({ gatewayAuthHtml: async () => '' }))

it('loads remote build engine definitions from the repository manifest without building plugins', async () => {
  const { default: configure } = await import('../packages/builtin-plugin-remote/tsdown.config.ts')
  const [server] = await configure()
  const { dsh } = readManifest(fileURLToPath(new URL('../', import.meta.url))).engines
  expect(server.define.__REMOTE_DSH_MINIMUM__).toBe(JSON.stringify(dsh.minimum))
})

const repoRoot = fileURLToPath(new URL('../', import.meta.url))
const packageDocumentUrl = `${NPM_REGISTRY_URL}@deepseek-ai%2Fdsh`
const mirrorDocumentUrl = `${NPM_MIRROR_URL}@deepseek-ai%2Fdsh`

function packageDocument(latest, versions = [latest]) {
  return {
    'dist-tags': { latest },
    'versions': Object.fromEntries(versions.map(version => [version, {}])),
  }
}

afterEach(() => vi.restoreAllMocks())

it('resolves the bundled core from npm dist-tags.latest', async () => {
  const urls = []
  const version = await resolveLatestDshVersion(async (url) => {
    urls.push(url)
    return packageDocument('0.2.2-rc.5')
  })
  expect(version).toBe('0.2.2-rc.5')
  expect(urls).toEqual([packageDocumentUrl])
})

it('falls back to the npmmirror registry when npmjs.org is unreachable', async () => {
  const urls = []
  const version = await resolveLatestDshVersion(async (url) => {
    urls.push(url)
    if (url === packageDocumentUrl)
      throw new Error('registry unavailable')
    return packageDocument('0.2.2-rc.5')
  })
  expect(version).toBe('0.2.2-rc.5')
  expect(urls).toEqual([packageDocumentUrl, mirrorDocumentUrl])
})

it.each([
  ['0.2.3-alpha.3'],
  ['0.2.3-beta.1'],
  ['0.2.3-preview.1'],
  ['0.2.3-canary.2'],
  ['0.2.2-rc.0'],
  ['0.2.1'],
  ['0.1.9'],
  ['0.3.0'],
  ['not-a-version'],
])('rejects an unsupported npm latest %s', async (latest) => {
  await expect(resolveLatestDshVersion(async () => packageDocument(latest)))
    .rejects
    .toThrow(/not a supported 0\.2 core/)
})

it.each([
  {},
  null,
  { 'dist-tags': {} },
  { 'dist-tags': { latest: 42 } },
])('rejects a package document without a usable latest tag: %j', async (document) => {
  await expect(resolveLatestDshVersion(async () => document))
    .rejects
    .toThrow(/no dist-tags\.latest/)
})

it('reports both registry endpoints when neither responds', async () => {
  await expect(resolveLatestDshVersion(async (url) => {
    throw new Error(`down: ${url}`)
  })).rejects.toThrow(/cannot read @deepseek-ai\/dsh from the npm registry/)
})

it('matches the manifest minimum core version', () => {
  expect(readManifest(repoRoot).engines.dsh.minimum).toBe(MINIMUM_DSH_VERSION)
})

it.each(['0.2.2', '0.2.2-rc.1', '0.2.2-rc.10', '0.2.3', '0.2.3-rc.2', '0.2.10'])('accepts supported core version %s', (version) => {
  expect(isSupportedDshVersion(version)).toBe(true)
})

it.each(['0.2.2-rc.0', '0.2.1', '0.1.9', '0.3.0', '0.2.3-alpha.1', '0.2.3-next.1', 'v0.2.2', '0.2', 42])('rejects unsupported core version %j', (version) => {
  expect(isSupportedDshVersion(version)).toBe(false)
})

it('generates offline pnpm, Node.js and MinGit assets without a core archive', () => {
  const constants = readBuildConstants(repoRoot)
  const assets = bundleAssets({ platform: 'windows', arch: 'arm64', constants, withGit: true })
  expect(Object.keys(assets)).toEqual(['pnpm', 'node', 'git'])
  expect(assets.pnpm).toEqual({
    name: `pnpm-${constants.pnpmVersion}.tgz`,
    url: `${constants.pnpmBaseUrl}pnpm-${constants.pnpmVersion}.tgz`,
    sha256: constants.pnpmSha256,
  })
  expect(assets.node).toEqual({
    name: `node-v${constants.nodeVersion}-win-arm64.zip`,
    url: `${constants.nodeBaseUrl}v${constants.nodeVersion}/node-v${constants.nodeVersion}-win-arm64.zip`,
    sha256: constants.nodeSha256['windows-arm64'],
  })
  expect(assets.git.name).toBe('MinGit-2.53.0.2-arm64.zip')
})

it.each([
  ['windows', false],
  ['linux', false],
])('omits MinGit for %s when Git is not bundled', (platform, withGit) => {
  const assets = bundleAssets({ platform, arch: 'x64', constants: readBuildConstants(repoRoot), withGit })
  expect(Object.keys(assets)).toEqual(['pnpm', 'node'])
})

it.each([
  ['windows', 'x64', 'node-v{version}-win-x64.zip'],
  ['windows', 'arm64', 'node-v{version}-win-arm64.zip'],
  ['macos', 'x64', 'node-v{version}-darwin-x64.tar.gz'],
  ['macos', 'arm64', 'node-v{version}-darwin-arm64.tar.gz'],
  ['linux', 'x64', 'node-v{version}-linux-x64.tar.gz'],
  ['linux', 'arm64', 'node-v{version}-linux-arm64.tar.gz'],
])('names the %s %s Node.js release %s', (platform, arch, pattern) => {
  const { nodeVersion } = readBuildConstants(repoRoot)
  expect(nodeAssetName(platform, arch, nodeVersion)).toBe(pattern.replace('{version}', nodeVersion))
})

it('rejects a Node.js release for an unsupported platform', () => {
  expect(() => nodeAssetName('windows', 'ia32', '22.23.5')).toThrow(/Node\.js is not available for windows ia32/)
})

it('renders the asset table consumed by the composite action', () => {
  expect(toAssetTable({ pnpm: { name: 'pnpm.tgz', url: 'https://example.test/pnpm.tgz', sha256: 'abc' } }))
    .toBe('pnpm|pnpm.tgz|https://example.test/pnpm.tgz|abc')
})

it.each([
  ['windows', false],
  ['windows', true],
  ['linux', true],
])('rewrites only bundled roots for %s with Git set to %s', (platform, withGit) => {
  const repo = mkdtempSync(path.join(tmpdir(), 'bundle-metadata-'))
  try {
    const resources = path.join(repo, 'apps/desktop/src-tauri/resources')
    mkdirSync(resources, { recursive: true })
    const file = path.join(resources, 'manifest.jsonc')
    writeFileSync(file, JSON.stringify({
      dependencies: { pnpm: {}, node: {}, dsh: {}, git: { managedRoot: 'unchanged' } },
    }))
    expect(applyBundleManifest({ repo, platform, withGit }).file).toBe(file)
    // Windows 离线包把 node/pnpm/内核解压到安装目录的 dependencies/（安装期解压，
    // 绕开 MAX_PATH），MinGit 仍摊在 resources/ 下；其余平台整棵树都留在 resources/。
    const root = dependency => platform === 'windows' && dependency !== 'git'
      ? `$InstallDir/dependencies/${dependency}`
      : `$Resources/${dependency}`
    expect(JSON.parse(readFileSync(file, 'utf8')).dependencies).toEqual({
      pnpm: { managedRoot: root('pnpm'), overridable: false },
      node: { managedRoot: root('node'), overridable: false },
      dsh: { managedRoot: root('dsh'), overridable: true },
      git: platform === 'windows' && withGit ? { managedRoot: '$Resources/git', overridable: false } : { managedRoot: 'unchanged' },
    })
  }
  finally {
    rmSync(repo, { recursive: true, force: true })
  }
})
