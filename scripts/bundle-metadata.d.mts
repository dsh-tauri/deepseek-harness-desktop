export interface BundleAsset {
  name: string
  url: string
  sha256: string
}

export interface BundleAssets {
  pnpm: BundleAsset
  node: BundleAsset
  git?: BundleAsset
}

export interface BundleConstants {
  pnpmVersion: string
  pnpmBaseUrl: string
  pnpmSha256: string
  mingitVersion: string
  mingitBaseUrl: string
  mingitX64Sha256: string
  mingitArm64Sha256: string
  nodeVersion: string
  nodeBaseUrl: string
  nodeSha256: Record<string, string>
}

export type BundlePlatform = 'windows' | 'macos' | 'linux'
export type BundleArch = 'x64' | 'arm64'

export const BUNDLED_DIRS: Record<string, string>
export const DSH_NPM_NAME: string
export const MINIMUM_DSH_VERSION: string
export const NODE_SHA_CONSTS: Record<string, string>
export const NPM_MIRROR_URL: string
export const NPM_REGISTRY_URL: string

export function stripJsonc(raw: string): string

export function readManifest(repo?: string): Record<string, unknown>

export function isSupportedDshVersion(version: unknown): boolean

export function mingitAssetName(arch: BundleArch, version: string): string

export function nodeAssetName(platform: BundlePlatform, arch: BundleArch, version: string): string

export function readBuildConstants(repo?: string): BundleConstants

export function bundleTargets(platform: BundlePlatform, options?: { withGit?: boolean }): string[]

export function bundleAssets(input: {
  platform: BundlePlatform
  arch: BundleArch
  constants: BundleConstants
  withGit?: boolean
}): BundleAssets

export function bundledManagedRoot(platform: BundlePlatform, key: string): string

export function toAssetTable(assets: BundleAssets): string

export function applyBundleManifest(input: {
  repo?: string
  platform: BundlePlatform
  withGit?: boolean
}): { file: string, applied: string[] }

export function resolveLatestDshVersion(
  fetchJson?: (url: string) => Promise<unknown>,
): Promise<string>
