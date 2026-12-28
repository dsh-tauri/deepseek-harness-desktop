'use strict'

const childProcess = require('node:child_process')
const crypto = require('node:crypto')
const fs = require('node:fs')
const { createRequire, Module, registerHooks, syncBuiltinESMExports } = require('node:module')
const path = require('node:path')
const process = require('node:process')
const { fileURLToPath, pathToFileURL } = require('node:url')
const { promisify } = require('node:util')
const workerThreads = require('node:worker_threads')

const CACHE_VERSION = '2'
const CUA_ANIMATOR_CACHE_VERSION = '2'
const registrations = new Map()
const NODE_PTY_WRAPPED = Symbol.for('dsh.asarNative.nodePtySpawn')
const NODE_PTY_MARKER = 'dsh-asar-native-node-pty'
const nodePtyPatches = new Map()
const nodePtyCaches = new Map()

function insideRoot(root, filename) {
  const relative = path.relative(root, filename)
  return relative === '' || (!relative.startsWith(`..${path.sep}`) && relative !== '..' && !path.isAbsolute(relative))
}

function insideAnyRoot(roots, filename) {
  const candidates = [path.resolve(filename)]
  try {
    const real = fs.realpathSync(candidates[0])
    if (real !== candidates[0])
      candidates.push(real)
  }
  catch {}
  const expanded = []
  for (const root of roots) {
    const resolved = path.resolve(root)
    expanded.push(resolved)
    try {
      const real = fs.realpathSync(resolved)
      if (real !== resolved)
        expanded.push(real)
    }
    catch {}
  }
  return candidates.some(candidate => expanded.some(root => insideRoot(root, candidate)))
}

// Linux systemd-run scope 会把 runner invocation 放在 `--` 之后；必须把预加载插在
// 可执行文件与 runner 入口之间，而不是 systemd-run 自己的选项前面（issue #1836）。
function rewriteLinuxScopeArguments(filename, args, inside) {
  if (!Array.isArray(args) || typeof filename !== 'string' || path.basename(filename) !== 'systemd-run')
    return null
  const delimiter = args.indexOf('--')
  if (delimiter < 0)
    return null
  const options = args.slice(0, delimiter)
  if (!options.includes('--user') || !options.includes('--scope'))
    return null
  const program = args[delimiter + 1]
  if (typeof program !== 'string' || path.resolve(program) !== path.resolve(process.execPath))
    return null
  const end = args.indexOf('--', delimiter + 2)
  const invocation = args.slice(delimiter + 2, end < 0 ? args.length : end)
  if (invocation.length === 0)
    return null
  if (!invocation.some(arg => typeof arg === 'string' && /\.[cm]?js$/.test(arg) && inside(arg)))
    return null
  if (invocation.includes(__filename))
    return args
  return [...args.slice(0, delimiter + 2), '--require', __filename, ...args.slice(delimiter + 2)]
}

// 终端 scope 直接走 node-pty 的原生 fork，不经过 child_process 包装；在 node-pty
// 入口加载后包住它的 spawn/fork/createTerminal，沿用同一份 argv 与环境改写。
function wrapNodePty(exports, archive, cache) {
  if (exports === null || (typeof exports !== 'object' && typeof exports !== 'function'))
    return exports
  const root = path.resolve(archive)
  if (activeNodePtyCache(root) === null)
    activateNodePty(root, cache)
  let patch = nodePtyPatches.get(exports)
  if (patch === undefined) {
    patch = { archive: root, originals: new Map(), wrappers: new Map() }
    for (const name of ['spawn', 'fork', 'createTerminal']) {
      const original = exports[name]
      if (typeof original !== 'function')
        continue
      patch.originals.set(name, original)
      const wrapped = function nodePtyLinuxScopeSpawn(filename, args, options, ...rest) {
        let environment = options
        const activeCache = activeNodePtyCache(root)
        if (activeCache !== null && Array.isArray(args)) {
          const rewritten = rewriteLinuxScopeArguments(filename, args, candidate => insideAnyRoot([root, activeCache], candidate))
          if (rewritten !== null) {
            args = rewritten
            environment = {
              ...(options || {}),
              env: {
                ...((options && options.env) || process.env),
                DSH_CORE_ARCHIVE: root,
                DSH_CORE_NATIVE_CACHE: activeCache,
              },
            }
          }
        }
        return Reflect.apply(patch.originals.get(name), this, [filename, args, environment, ...rest])
      }
      Object.defineProperty(wrapped, NODE_PTY_WRAPPED, { value: true })
      patch.wrappers.set(name, wrapped)
    }
    nodePtyPatches.set(exports, patch)
  }
  for (const [name, wrapped] of patch.wrappers) {
    if (exports[name] === patch.originals.get(name) || exports[name] === wrapped)
      exports[name] = wrapped
  }
  return exports
}

function activeNodePtyCache(archive) {
  const caches = nodePtyCaches.get(archive)
  return caches && caches.length > 0 ? caches[caches.length - 1] : null
}

function activateNodePty(archive, cache) {
  const root = path.resolve(archive)
  const resolvedCache = path.resolve(cache)
  const caches = nodePtyCaches.get(root) ?? []
  if (!caches.includes(resolvedCache))
    caches.push(resolvedCache)
  nodePtyCaches.set(root, caches)
  for (const [exports, patch] of nodePtyPatches) {
    if (patch.archive !== root)
      continue
    for (const [name, wrapped] of patch.wrappers) {
      if (exports[name] === patch.originals.get(name) || exports[name] === wrapped)
        exports[name] = wrapped
    }
  }
}

function deactivateNodePty(archive, cache) {
  const root = path.resolve(archive)
  const resolvedCache = path.resolve(cache)
  const caches = nodePtyCaches.get(root)
  if (caches !== undefined) {
    const index = caches.lastIndexOf(resolvedCache)
    if (index >= 0)
      caches.splice(index, 1)
    if (caches.length === 0)
      nodePtyCaches.delete(root)
  }
  if (activeNodePtyCache(root) !== null)
    return
  for (const [exports, patch] of nodePtyPatches) {
    if (patch.archive !== root)
      continue
    for (const [name, wrapped] of patch.wrappers) {
      if (exports[name] === wrapped)
        exports[name] = patch.originals.get(name)
    }
  }
}

const CUA_ANIMATOR_PACKAGE = '@deepseek-ai/dsh-cua-animations'

function updateAnimatorDigest(hash, directory, prefix = '') {
  const entries = fs.readdirSync(directory, { withFileTypes: true })
    .sort((a, b) => a.name.localeCompare(b.name))
  for (const entry of entries) {
    const relative = prefix ? `${prefix}/${entry.name}` : entry.name
    const filename = path.join(directory, entry.name)
    if (entry.isDirectory()) {
      updateAnimatorDigest(hash, filename, relative)
    }
    else if (entry.isFile()) {
      hash.update(`file\0${relative}\0`)
      hash.update(fs.readFileSync(filename))
      hash.update('\0')
    }
    else {
      throw new Error(`animator resource contains unsupported entry: ${filename}`)
    }
  }
}

function readCuaAnimatorSource() {
  const root = process.env.DSH_CUA_ANIMATOR_DIR
  if (!root)
    return { status: 'absent' }
  if (process.platform !== 'win32' && process.platform !== 'darwin')
    return { status: 'absent' }
  const target = `${process.platform}-${process.arch}`
  const executable = process.platform === 'win32' ? 'dsh-cua-animator.exe' : 'dsh-cua-animator'
  try {
    const manifestRaw = fs.readFileSync(path.join(root, 'manifest.json'), 'utf8')
    const manifest = JSON.parse(manifestRaw)
    if (manifest.package !== CUA_ANIMATOR_PACKAGE || typeof manifest.version !== 'string' || manifest.version.length === 0)
      throw new Error(`resource manifest does not describe ${CUA_ANIMATOR_PACKAGE}`)
    if (!Array.isArray(manifest.compatiblePluginVersions)
      || manifest.compatiblePluginVersions.length === 0
      || !manifest.compatiblePluginVersions.every(version => typeof version === 'string' && version.length > 0)
      || !manifest.compatiblePluginVersions.includes(manifest.version))
      throw new Error('resource manifest has an invalid compatiblePluginVersions list')
    const pluginVersions = new Set(manifest.compatiblePluginVersions)
    const dir = path.join(root, target)
    const binary = path.join(dir, executable)
    if (!fs.statSync(binary).isFile())
      throw new Error(`animator executable is missing: ${binary}`)
    const record = JSON.parse(fs.readFileSync(path.join(dir, 'dsh-cua-animator.json'), 'utf8'))
    const digest = crypto.createHash('sha256').update(fs.readFileSync(binary)).digest('hex')
    if (record.platform !== target || record.sha256 !== digest)
      throw new Error(`animator executable does not match its build record for ${target}`)
    if (process.platform === 'darwin' && !fs.statSync(path.join(dir, 'WindowBorder.metal')).isFile())
      throw new Error('animator shader WindowBorder.metal is missing')
    const fingerprint = crypto.createHash('sha256')
    fingerprint.update(`manifest\0${manifestRaw}\0`)
    updateAnimatorDigest(fingerprint, dir)
    return { status: 'ready', root, dir, target, version: manifest.version, sha256: digest, digest: fingerprint.digest('hex'), pluginVersions }
  }
  catch (error) {
    return { status: 'invalid', reason: error instanceof Error ? error.message : String(error) }
  }
}

// 目录联接和符号链接让同一个归档、缓存、模块同时存在两种写法。按真实路径归一再比较，
// 否则本机 C:\Users\<user>\AppData\Roaming\dsh-tauri 指向 E:\DSH-Tauri-data 时，
// 归档里解析出来的模块路径会被判成“归档之外”，缓存永远不生效，Electron 只能每个进程
// 重新解包一次原生模块，在 %TEMP% 里留下一份 .tmp.node。
// 注意用 fs.realpathSync 而不是 fs.realpathSync.native：归档内部的路径只有前者能解析。
const realpaths = new Map()
function identity(filename) {
  const resolved = path.resolve(filename)
  const known = realpaths.get(resolved)
  if (known !== undefined)
    return known
  let real
  try {
    real = fs.realpathSync(resolved)
  }
  catch {
    // 目录还没建出来时解析失败，结果不能缓存：缓存根可能落在目录联接上，
    // 建好之后再解析才能拿到真实路径。
    return resolved
  }
  realpaths.set(resolved, real)
  realpaths.set(real, real)
  return real
}

const refused = new Set()
function refuse(name, message, log) {
  if (!refused.has(name)) {
    refused.add(name)
    console.error(log)
  }
  throw Object.assign(new Error(message), { code: 'ERR_DSH_SHARP_ELECTRON_LINUX' })
}

const SHARP_PREBUILT = /@img[\\/](sharp-(?:libvips-)?linux[^\\/]*)/

function sharpPrebuiltName(specifier) {
  if (typeof specifier !== 'string')
    return null
  const match = SHARP_PREBUILT.exec(specifier)
  return match ? `@img/${match[1]}` : null
}

/// Electron 以 Node 模式运行、核心来自普通目录（本地核心）时归档物化不参与，但
/// sharp 的预编译 Linux 二进制同样会撞上 Electron 导出的系统 GLib：可执行文件的
/// 导出符号先于 libvips 自带的 GLib 解析 g_object_*，断言刷屏后 SIGTRAP 杀掉整个
/// Harness（issue #1641）。这里只按 specifier 拒绝预编译包，sharp 自身回落
/// @img/sharp-wasm32 或抛普通 JS 错误，进程存活。
function guardElectronLinuxSharp() {
  if (process.platform !== 'linux' || process.versions.electron === undefined)
    return { deregister() {} }
  return registerHooks({
    resolve(specifier, context, nextResolve) {
      const name = sharpPrebuiltName(specifier)
      if (name) {
        refuse(
          name,
          `${name} is disabled under Electron on Linux: its prebuilt binaries conflict with Electron's bundled glibc and terminate the Harness process (issues #1490, #1641)`,
          `[asar-native] refusing ${name}: Electron's bundled glibc conflicts with sharp's prebuilt Linux binaries and terminates the Harness process, so image decoders stay unavailable (issues #1490, #1641)`,
        )
      }
      return nextResolve(specifier, context)
    },
  })
}

module.exports = function registerNativePackages(archive, cache) {
  // 同一组入参在缓存目录建出来前后要认成同一次注册，否则会重复挂 hook 和包装器。
  // 字面路径稳定，先按它去重；再按解析后的真实路径去重，别名和真实写法只注册一次。
  const requested = `${path.resolve(archive)}\0${path.resolve(cache)}`
  if (registrations.has(requested))
    return registrations.get(requested)
  archive = identity(archive)
  cache = identity(cache)
  const key = `${archive}\0${cache}`
  if (registrations.has(key))
    return registrations.get(key)
  // 缓存目录可能在注册后才建出来，那时才解析得到真实路径；后一次用真实路径注册
  // 要认出前一次的字面注册，不能再挂一套 hook。
  for (const existing of registrations.values()) {
    if (identity(existing.archive) === archive && identity(existing.cache) === cache)
      return existing
  }
  const packages = new Map()
  const completed = new Set()
  const archived = archive.endsWith('.asar')
  const reported = new Set()
  function reportOnce(key, message) {
    if (reported.has(key))
      return
    reported.add(key)
    console.error(`[asar-native] ${message}`)
  }
  const cuaAnimator = readCuaAnimatorSource()
  if (cuaAnimator.status === 'invalid')
    reportOnce('cua-animator-invalid', `CUA_ANIMATOR_RESOURCE_INVALID: ${cuaAnimator.reason}; the CUA overlay stays disabled`)

  function cuaAnimatorFor(root) {
    if (cuaAnimator.status !== 'ready')
      return null
    if (path.basename(root) !== 'dsh-cua-animations' || path.basename(path.dirname(root)) !== '@deepseek-ai')
      return null
    let version
    try {
      version = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8')).version
    }
    catch (error) {
      reportOnce('cua-animator-package', `CUA_ANIMATOR_DISABLED: cannot read the loaded animation plugin version: ${error instanceof Error ? error.message : String(error)}`)
      return null
    }
    if (!cuaAnimator.pluginVersions.has(version)) {
      reportOnce(`cua-animator-version:${String(version)}`, `CUA_ANIMATOR_VERSION_MISMATCH: bundled animator ${cuaAnimator.version} cannot drive ${CUA_ANIMATOR_PACKAGE} ${String(version)}; compatible plugin versions: ${[...cuaAnimator.pluginVersions].join(', ')}; the CUA overlay stays disabled`)
      return null
    }
    return cuaAnimator
  }

  function relative(root, filename) {
    const result = path.relative(root, filename)
    if (result === '' || (!result.startsWith(`..${path.sep}`) && result !== '..' && !path.isAbsolute(result)))
      return result
    return null
  }

  // 模块路径经别名写法进入时字面比较会落空，按真实路径再试一次。
  // 缓存根可能在注册后才创建，指向它的目录联接也到那时才能解析成真实路径。
  function cacheRoots() {
    const real = identity(cache)
    return real === cache ? [cache] : [cache, real]
  }

  function entryIn(roots, filename) {
    for (const root of roots) {
      const entry = relative(root, filename)
      if (entry !== null)
        return entry
    }
    return null
  }

  function inArchive(filename) {
    const entry = relative(archive, filename)
    if (entry !== null)
      return entry
    const real = identity(filename)
    return real === filename ? null : relative(archive, real)
  }

  function inCache(filename) {
    const entry = entryIn(cacheRoots(), filename)
    if (entry !== null)
      return entry
    const real = identity(filename)
    return real === filename ? null : entryIn(cacheRoots(), real)
  }

  // 提升依赖复制进物化目录后，路径不再与归档一一对应（cache/<pkg>/node_modules/a 来自
  // 归档根 node_modules/a）。这里记录副本 → 真实来源，才能让 resolve hook 还原到存在的文件。
  const sources = new Map()

  // 命中提升副本时优先返回归档里的真实来源。别名写法和真实写法都要查：inCache() 会把
  // 别名解析成真实路径，先走它就会返回一个归档里不存在的路径。
  function original(filename) {
    const real = identity(filename)
    const mapped = sourceOf(filename) ?? (real === filename ? null : sourceOf(real))
    if (mapped !== null)
      return mapped
    const entry = inCache(filename)
    if (entry === null)
      return filename
    // 复用已完成缓存时本进程没有 sources（物化阶段才登记），提升副本在归档里没有
    // 对应文件，映射过去会让解析器拿到不存在的路径。归档里找不到就留在缓存副本上。
    const source = path.join(archive, entry)
    return fs.existsSync(source) ? source : filename
  }

  function sourceOf(filename) {
    let best
    for (const [copy, source] of sources) {
      const entry = relative(copy, filename)
      if (entry !== null && (best === undefined || copy.length > best.copy.length))
        best = { copy, source, entry }
    }
    return best ? path.join(best.source, best.entry) : null
  }

  function packageRoot(entry) {
    const parts = entry.split(path.sep)
    const index = parts.lastIndexOf('node_modules')
    if (index < 0 || !parts[index + 1])
      return null
    const end = index + (parts[index + 1].startsWith('@') ? 3 : 2)
    if (parts.length < end)
      return null
    return path.join(archive, ...parts.slice(0, end))
  }

  function hasNativeResources(directory) {
    const entries = fs.readdirSync(directory, { withFileTypes: true })
    entries.sort((a, b) => Number(/^(?:bin|build|prebuilds|lib)$/.test(b.name)) - Number(/^(?:bin|build|prebuilds|lib)$/.test(a.name)))
    for (const entry of entries) {
      if (entry.name === 'node_modules')
        continue
      const filename = path.join(directory, entry.name)
      if (entry.isDirectory()) {
        if (hasNativeResources(filename))
          return true
      }
      else if (/\.(?:node|dll|dylib|exe)$|\.so(?:\.|$)/i.test(entry.name) || (path.basename(directory) === 'bin' && !path.extname(entry.name))) {
        return true
      }
    }
    return false
  }

  function isNative(root) {
    if (packages.has(root))
      return packages.get(root)
    const name = path.basename(root)
    const native = name === 'node-pty' || name === 'sharp' || name === 'koffi' || hasNativeResources(root) || cuaAnimatorFor(root) !== null
    packages.set(root, native)
    return native
  }

  function refuseElectronLinuxSharp(root) {
    if (process.platform !== 'linux' || process.versions.electron === undefined)
      return
    const base = path.basename(root)
    if (base === 'sharp') {
      if (!fs.existsSync(path.join(archive, 'node_modules', '@img', 'sharp-wasm32'))) {
        refuse(
          'sharp',
          `sharp is disabled under Electron on Linux: its prebuilt native decoders conflict with Electron's bundled glibc and terminate the Harness process (issue #1504). Reinstalling or rebuilding sharp cannot fix this: image features are unavailable, and every other feature keeps working.`,
          `[asar-native] refusing sharp: the archive carries no @img/sharp-wasm32 fallback, so image decoding stays unavailable under Electron on Linux and reinstalling sharp cannot help (issue #1504)`,
        )
      }
      return
    }
    if (path.basename(path.dirname(root)) !== '@img' || !/^sharp-(?:libvips-)?linux/.test(base))
      return
    const name = `@img/${base}`
    refuse(
      name,
      `${name} is disabled under Electron on Linux: its prebuilt binaries conflict with Electron's bundled glibc and terminate the Harness process (issue #1490)`,
      `[asar-native] refusing ${name}: Electron's bundled glibc conflicts with sharp's prebuilt Linux binaries and terminates the Harness process, so image decoders stay unavailable (issue #1490)`,
    )
  }

  function copy(source, destination, excludeNodeModules = true) {
    const stat = fs.lstatSync(source)
    if (stat.isSymbolicLink()) {
      if (archived) {
        copy(fs.realpathSync(source), destination, excludeNodeModules)
        return
      }
      let target = fs.readlinkSync(source)
      const directory = fs.statSync(source).isDirectory()
      if (directory && process.platform === 'win32' && !path.isAbsolute(target)) {
        target = path.resolve(path.dirname(path.join(cache, path.relative(archive, source))), target)
      }
      fs.symlinkSync(target, destination, directory ? process.platform === 'win32' ? 'junction' : 'dir' : 'file')
    }
    else if (stat.isDirectory()) {
      fs.mkdirSync(destination, { recursive: true })
      for (const entry of fs.readdirSync(source)) {
        if (entry !== 'node_modules' || !excludeNodeModules)
          copy(path.join(source, entry), path.join(destination, entry), excludeNodeModules)
      }
      fs.chmodSync(destination, stat.mode)
    }
    else {
      fs.writeFileSync(destination, fs.readFileSync(source), { mode: stat.mode })
      fs.chmodSync(destination, stat.mode)
    }
  }

  function declarations(root) {
    const declared = new Map()
    const filename = path.join(root, 'package.json')
    if (fs.existsSync(filename)) {
      try {
        const manifest = JSON.parse(fs.readFileSync(filename, 'utf8'))
        for (const field of [manifest.dependencies, manifest.optionalDependencies]) {
          if (field && typeof field === 'object') {
            for (const name of Object.keys(field)) declared.set(name, name.split('/'))
          }
        }
      }
      catch {}
    }
    const nested = path.join(root, 'node_modules')
    if (fs.existsSync(nested)) {
      for (const entry of fs.readdirSync(nested)) {
        if (entry.startsWith('.'))
          continue
        if (!entry.startsWith('@')) {
          if (!declared.has(entry))
            declared.set(entry, [entry])
          continue
        }
        const scope = path.join(nested, entry)
        for (const name of fs.readdirSync(scope)) {
          if (!name.startsWith('.'))
            declared.set(`${entry}/${name}`, [entry, name])
        }
      }
    }
    return declared
  }

  function locate(root, segments) {
    const inside = path.join(root, 'node_modules', ...segments)
    if (fs.existsSync(inside))
      return inside
    const entry = relative(archive, root)
    if (entry === null)
      return null
    const parts = entry === '' ? [] : entry.split(path.sep)
    for (let index = parts.length - 1; index >= 0; index--) {
      const candidate = path.join(archive, ...parts.slice(0, index), 'node_modules', ...segments)
      if (fs.existsSync(candidate))
        return candidate
    }
    return null
  }

  /// 依赖按「解析到它的那个包」的私有目录落地：owner 的目录相对归档的路径 P 对应
  /// staging/P，于是依赖落 staging/P/node_modules/<name>，与 node 在归档里的查找顺序
  /// 完全一致。按来源目录而不是包名区分，两个版本因此各留一份，不会互相顶掉。
  ///
  /// node 只向上查找：沿所有者的祖先链找最近的同名副本，同源就直接复用；整条链上都
  /// 没有这个名字时放到 staging 顶层，所有后代都看得见，共享依赖因此只落一份，菱形
  /// 依赖图不会按路径数展开；被不同来源遮住时才落到所有者自己目录下，保留最近遮蔽。
  ///
  /// 返回「相对 staging 的副本路径 → 归档内真实来源」，物化完成后由调用方登记到 sources。
  function hoist(root, staging) {
    const copies = []
    const top = { names: new Map(), parent: null, target: staging }
    const pending = [{ directory: root, scope: top, chain: new Set() }]
    while (pending.length > 0) {
      const { directory, scope, chain } = pending.shift()
      for (const [name, segments] of declarations(directory)) {
        const source = locate(directory, segments)
        if (!source)
          continue
        let nearest = scope
        while (nearest && !nearest.names.has(name))
          nearest = nearest.parent
        const visible = nearest?.names.get(name)
        if (visible === source)
          continue
        // 同一来源在同一遮蔽下重新出现只会无限展开（版本交替的循环依赖），到此为止。
        const state = `${source}\0${visible ?? ''}`
        if (chain.has(state))
          continue
        const owner = nearest || source === path.join(directory, 'node_modules', ...segments) ? scope : top
        const destination = path.join(owner.target, 'node_modules', ...segments)
        // 包自身的 node_modules 已由 copy(root, staging, false) 原样带入，这里只补
        // 被提升到归档根、因此不在私有目录里的那些；重复写同一目标会让 publish 的
        // rename 撞上仍被打开的文件（Windows 上表现为 EPERM）。
        if (!fs.existsSync(destination)) {
          fs.mkdirSync(path.dirname(destination), { recursive: true })
          copy(source, destination, false)
          copies.push({ relative: path.relative(staging, destination), source })
        }
        owner.names.set(name, source)
        pending.push({ directory: source, scope: { names: new Map(), parent: owner, target: destination }, chain: new Set(chain).add(state) })
      }
    }
    return copies
  }

  /// `parent` 是否等于 `target` 或位于它的祖先链上：Node 的查找顺序就是这条链。
  function isAncestor(parent, target) {
    const relative = path.relative(parent, target)
    return relative === '' || (!relative.startsWith('..') && !path.isAbsolute(relative))
  }

  function complete(destination) {
    const marker = path.join(destination, '.dsh-native-complete')
    if (!fs.existsSync(marker))
      return false
    try {
      return fs.readFileSync(marker, 'utf8') === CACHE_VERSION
    }
    catch {
      return false
    }
  }

  function publish(staging, destination) {
    if (fs.existsSync(destination) && !complete(destination))
      fs.rmSync(destination, { recursive: true, force: true })
    try {
      fs.renameSync(staging, destination)
    }
    catch (error) {
      if (!complete(destination))
        throw error
    }
  }

  function materialize(root, allowAnimator = true) {
    const entry = path.relative(archive, root)
    const animator = allowAnimator ? cuaAnimatorFor(root) : null
    const destination = animator ? cuaAnimatorCache(entry, animator) : path.join(cache, entry)
    if (completed.has(root)) {
      if (animator)
        sources.set(destination, root)
      return destination
    }
    if (!complete(destination)) {
      const parts = entry.split(path.sep)
      for (let index = 0; index < parts.length; index++) {
        if (parts[index] !== 'node_modules')
          continue
        const ancestor = packageRoot(parts.slice(0, index).join(path.sep))
        if (ancestor && isNative(ancestor))
          materialize(ancestor)
      }
      fs.mkdirSync(path.dirname(destination), { recursive: true })
      const staging = fs.mkdtempSync(`${destination}.stage-`)
      try {
        copy(root, staging, false)
        const copies = hoist(root, staging)
        if (animator) {
          const target = path.join(staging, 'native', 'bin', animator.target)
          try {
            fs.mkdirSync(path.dirname(target), { recursive: true })
            copy(animator.dir, target, false)
          }
          catch (error) {
            reportOnce(`cua-animator-materialize:${root}`, `CUA_ANIMATOR_MATERIALIZATION_FAILED: cannot install the bundled animator for ${entry}: ${error instanceof Error ? error.message : String(error)}; loading the plugin without the CUA overlay`)
            return materialize(root, false)
          }
        }
        fs.writeFileSync(path.join(staging, '.dsh-native-complete'), CACHE_VERSION)
        publish(staging, destination)
        for (const copy of copies)
          sources.set(path.join(destination, copy.relative), copy.source)
      }
      finally {
        fs.rmSync(staging, { recursive: true, force: true })
      }
    }
    if (animator)
      sources.set(destination, root)
    completed.add(root)
    return destination
  }

  function cuaAnimatorCache(entry, animator) {
    const stamp = fs.statSync(archive)
    const key = crypto.createHash('sha256')
      .update(JSON.stringify([
        'cua-animations', CUA_ANIMATOR_CACHE_VERSION, archive, stamp.size, stamp.mtimeMs,
        entry, animator.version, animator.sha256, animator.digest, process.versions.electron ?? '', process.arch,
      ]))
      .digest('hex')
      .slice(0, 16)
    return path.join(path.dirname(cache), `cua-animations-${key}`)
  }

  // HMR 会在同步 resolve hook 之前预解析 require，必须先还原缓存模块的依赖查找位置。
  const resolveFilename = Module._resolveFilename
  function resolveFromArchive(request, parent, ...options) {
    if (parent?.filename) {
      const filename = original(parent.filename)
      if (filename !== parent.filename)
        parent = Object.assign(Object.create(parent), { filename, paths: parent.paths?.map(original) })
    }
    return resolveFilename.call(this, request, parent, ...options)
  }
  Module._resolveFilename = resolveFromArchive

  const hook = registerHooks({
    resolve(specifier, context, nextResolve) {
      let parentURL = context.parentURL
      if (parentURL?.startsWith('file:')) {
        const parent = fileURLToPath(parentURL)
        const sourceParent = original(parent)
        parentURL = pathToFileURL(sourceParent).href
        if (parent !== sourceParent && context.conditions.includes('require'))
          specifier = createRequire(parentURL).resolve(specifier)
      }
      if (specifier.startsWith('file:'))
        specifier = pathToFileURL(original(fileURLToPath(specifier))).href
      else if (path.isAbsolute(specifier))
        specifier = original(specifier)
      const result = nextResolve(specifier, { ...context, parentURL })
      if (!result.url.startsWith('file:'))
        return result
      const entry = inArchive(fileURLToPath(result.url))
      const root = entry === null ? null : packageRoot(entry)
      if (!root || !isNative(root))
        return result
      refuseElectronLinuxSharp(root)
      return { ...result, url: pathToFileURL(path.join(materialize(root), path.relative(root, path.join(archive, entry)))).href }
    },
    load(url, context, nextLoad) {
      const result = nextLoad(url, context)
      if (result.format != null && result.format !== 'commonjs')
        return result
      if (!url.startsWith('file:'))
        return result
      if (typeof result.source !== 'string' && !Buffer.isBuffer(result.source))
        return result
      const filename = fileURLToPath(url)
      const cacheEntry = inCache(filename)
      const entry = cacheEntry ?? inArchive(filename)
      if (entry === null || !isNodePtyEntry(cacheEntry === null ? archive : cache, entry))
        return result
      const source = typeof result.source === 'string' ? result.source : result.source.toString('utf8')
      if (source.includes(NODE_PTY_MARKER))
        return result
      return {
        ...result,
        source: `${source}\n;require(${JSON.stringify(__filename)}).wrapNodePty(module.exports, ${JSON.stringify(archive)}, ${JSON.stringify(cache)}); // ${NODE_PTY_MARKER}\n`,
      }
    },
  })

  function inside(filename) {
    const resolved = path.resolve(filename)
    if (relative(archive, resolved) !== null || inCache(resolved) !== null)
      return true
    const real = identity(resolved)
    return real !== resolved && (relative(archive, real) !== null || inCache(real) !== null)
  }

  function entrypoint(filename, candidates) {
    const source = filename instanceof URL ? (filename.protocol === 'file:' ? fileURLToPath(filename) : null) : filename
    if (typeof source === 'string' && inside(source))
      return true
    return candidates.some(arg => typeof arg === 'string' && /\.[cm]?js$/.test(arg) && inside(arg))
  }

  function environment(options) {
    return { ...options, env: { ...(options.env || process.env), DSH_CORE_ARCHIVE: archive, DSH_CORE_NATIVE_CACHE: cache } }
  }

  const nodePtyMains = new Map()
  function isNodePtyEntry(root, entry) {
    const parts = entry.split(path.sep)
    for (let index = parts.length - 2; index >= 0; index--) {
      if (parts[index] !== 'node_modules' || parts[index + 1] !== 'node-pty')
        continue
      const rest = parts.slice(index + 2)
      if (rest.length === 0)
        return false
      const packagePath = path.join(...parts.slice(0, index + 2))
      const manifestKey = `${root}\0${packagePath}`
      let main = nodePtyMains.get(manifestKey)
      if (main === undefined) {
        main = 'index.js'
        try {
          const manifest = JSON.parse(fs.readFileSync(path.join(root, packagePath, 'package.json'), 'utf8'))
          if (typeof manifest.main === 'string')
            main = manifest.main
        }
        catch {}
        nodePtyMains.set(manifestKey, main)
      }
      const normalized = path.normalize(main).replace(/^[\\/]+/, '').replace(/^\.[\\/]/, '')
      const relative = rest.join(path.sep)
      return relative === normalized || relative === `${normalized}.js` || relative === path.join(normalized, 'index.js')
    }
    return false
  }

  function wrapChildProcess(name, method) {
    return function nativeChildProcess(filename, args, ...rest) {
      if (name === 'fork' && !Array.isArray(args)) {
        rest.unshift(args)
        args = []
      }
      if (name === 'fork') {
        if (entrypoint(filename, []) && (!rest[0]?.execPath || path.resolve(rest[0].execPath) === process.execPath)) {
          const options = rest[0] || {}
          rest[0] = environment({ ...options, execArgv: [...(options.execArgv || process.execArgv)] })
          if (!rest[0].execArgv.includes(__filename))
            rest[0].execArgv.push('--require', __filename)
        }
      }
      else if (path.resolve(filename) === process.execPath && Array.isArray(args) && entrypoint(null, args)) {
        args = [...args]
        if (!args.includes(__filename))
          args.unshift('--require', __filename)
        if (typeof rest[0] === 'function')
          rest.unshift({})
        rest[0] = environment(rest[0] || {})
      }
      else {
        const rewritten = Array.isArray(args) ? rewriteLinuxScopeArguments(filename, args, inside) : null
        if (rewritten !== null) {
          args = rewritten
          if (typeof rest[0] === 'function')
            rest.unshift({})
          rest[0] = environment(rest[0] || {})
        }
        else {
          const entry = inArchive(filename)
          const root = entry === null ? null : packageRoot(entry)
          if (root)
            filename = path.join(materialize(root), path.relative(root, path.join(archive, entry)))
        }
      }
      return Reflect.apply(method, this, [filename, args, ...rest])
    }
  }
  const methods = new Map()
  for (const name of ['spawn', 'spawnSync', 'execFile', 'execFileSync', 'fork']) {
    const method = childProcess[name]
    methods.set(name, method)
    childProcess[name] = wrapChildProcess(name, method)
    if (method[promisify.custom]) {
      Object.defineProperty(childProcess[name], promisify.custom, {
        value: wrapChildProcess(name, method[promisify.custom]),
      })
    }
  }
  const Worker = workerThreads.Worker
  workerThreads.Worker = class extends Worker {
    constructor(filename, options = {}) {
      if (!options.eval && entrypoint(filename, [])) {
        const execArgv = [...(options.execArgv || [])]
        if (!execArgv.includes(__filename))
          execArgv.push('--require', __filename)
        options = { ...options, execArgv }
      }
      super(filename, options)
    }
  }
  syncBuiltinESMExports()
  const execArgv = [...process.execArgv]
  for (let index = 0; index < process.execArgv.length; index++) {
    const arg = process.execArgv[index]
    if (arg === '-e' || arg === '--eval' || arg === '-p' || arg === '--print' || arg === '--input-type')
      process.execArgv.splice(index--, 2)
    else if (arg.startsWith('--input-type=') || arg.startsWith('--eval='))
      process.execArgv.splice(index--, 1)
  }
  if (!process.execArgv.includes(__filename))
    process.execArgv.push('--require', __filename)
  function handOffWindowsRunner() {
    if (process.env.DSH_SUBPROCESS_RUNNER !== 'windows')
      return
    const delimiter = process.argv.indexOf('--', 1)
    const program = delimiter < 0 ? undefined : process.argv[delimiter + 1]
    if (program === undefined || path.resolve(program) !== process.execPath)
      return
    const target = process.argv.slice(delimiter + 2)
    if (target.includes(__filename))
      return
    if (!entrypoint(null, target))
      return
    process.argv.splice(delimiter + 2, 0, '--require', __filename)
  }
  const previousArchive = process.env.DSH_CORE_ARCHIVE
  const previousCache = process.env.DSH_CORE_NATIVE_CACHE
  process.env.DSH_CORE_ARCHIVE = archive
  process.env.DSH_CORE_NATIVE_CACHE = cache
  handOffWindowsRunner()
  const registration = {
    archive,
    cache,
    deregister() {
      if (!registrations.has(key) && !registrations.has(requested))
        return
      hook.deregister()
      if (Module._resolveFilename === resolveFromArchive)
        Module._resolveFilename = resolveFilename
      for (const [name, method] of methods) childProcess[name] = method
      workerThreads.Worker = Worker
      syncBuiltinESMExports()
      process.execArgv.splice(0, process.execArgv.length, ...execArgv)
      if (previousArchive === undefined)
        delete process.env.DSH_CORE_ARCHIVE
      else process.env.DSH_CORE_ARCHIVE = previousArchive
      if (previousCache === undefined)
        delete process.env.DSH_CORE_NATIVE_CACHE
      else process.env.DSH_CORE_NATIVE_CACHE = previousCache
      deactivateNodePty(archive, cache)
      // 联接可能已经改指向，缓存下来的真实路径不能跨注册沿用。
      realpaths.clear()
      for (const [name, value] of registrations) {
        if (value === registration)
          registrations.delete(name)
      }
    },
  }
  activateNodePty(archive, cache)
  registrations.set(key, registration)
  registrations.set(requested, registration)
  return registration
}
module.exports.guardElectronLinuxSharp = guardElectronLinuxSharp
module.exports.wrapNodePty = wrapNodePty

if (process.env.DSH_CORE_ARCHIVE && process.env.DSH_CORE_NATIVE_CACHE) {
  module.exports(process.env.DSH_CORE_ARCHIVE, process.env.DSH_CORE_NATIVE_CACHE)
}
else {
  module.exports.guardElectronLinuxSharp()
}
