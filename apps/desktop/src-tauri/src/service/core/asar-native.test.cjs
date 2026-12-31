'use strict'

const assert = require('node:assert/strict')
const { Buffer } = require('node:buffer')
const childProcess = require('node:child_process')
const { once } = require('node:events')
const fs = require('node:fs')
const { createRequire, Module, syncBuiltinESMExports } = require('node:module')
const path = require('node:path')
const { test } = require('node:test')
const { fileURLToPath, pathToFileURL } = require('node:url')
const { promisify } = require('node:util')
const { Worker } = require('node:worker_threads')
const register = require('./asar-native.cjs')

const scratch = path.resolve('.temp/native-probe')
fs.mkdirSync(scratch, { recursive: true })

function animatorFixture(t, { platform = 'win32', pluginVersion = '0.3.0-rc.4', resourceVersion = '0.3.0-rc.5', compatiblePluginVersions = ['0.3.0-rc.4', '0.3.0-rc.5'], corrupt = false, missing = false } = {}) {
  runtimeVariant(t, platform, '44.7.0')
  const root = fs.mkdtempSync(path.join(scratch, 'animator-'))
  const archive = path.join(root, 'core')
  const cache = path.join(root, 'cache')
  const resources = path.join(root, 'resources')
  const target = `${platform}-${process.arch}`
  const executableName = platform === 'win32' ? 'dsh-cua-animator.exe' : 'dsh-cua-animator'
  const animatorDir = path.join(resources, target)
  fs.mkdirSync(archive)
  fs.mkdirSync(animatorDir, { recursive: true })
  const binary = Buffer.from('official animator fixture')
  const binaryPath = path.join(animatorDir, executableName)
  fs.writeFileSync(binaryPath, binary)
  fs.writeFileSync(path.join(animatorDir, `${executableName}.config`), 'config')
  fs.writeFileSync(path.join(animatorDir, 'WindowBorder.metal'), 'shader')
  fs.writeFileSync(path.join(animatorDir, 'dsh-cua-animator.json'), JSON.stringify({
    platform: target,
    sha256: require('node:crypto').createHash('sha256').update(binary).digest('hex'),
  }))
  if (missing)
    fs.rmSync(resources, { recursive: true, force: true })
  else {
    fs.writeFileSync(path.join(resources, 'manifest.json'), JSON.stringify({
      schema: 1,
      package: '@deepseek-ai/dsh-cua-animations',
      version: resourceVersion,
      upstreamTag: 'dsh-v0.3.0-rc.5',
      upstreamCommit: '42235f1263a2e7bd2e07617d27f498dcbb77a261',
      compatiblePluginVersions,
      targets: { [target]: { platform, arch: process.arch, entry: executableName } },
    }))
  }
  if (corrupt)
    fs.writeFileSync(binaryPath, 'tampered')
  const previous = process.env.DSH_CUA_ANIMATOR_DIR
  process.env.DSH_CUA_ANIMATOR_DIR = resources
  const hook = register(archive, cache)
  function write(filename, content) {
    const destination = path.join(archive, filename)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.writeFileSync(destination, content)
    return destination
  }
  const f = { archive, cache, hook, write, target, executableName, resources, load: createRequire(path.join(archive, 'entry.cjs')) }
  t.after(() => {
    f.hook.deregister()
    if (previous === undefined)
      delete process.env.DSH_CUA_ANIMATOR_DIR
    else
      process.env.DSH_CUA_ANIMATOR_DIR = previous
    fs.rmSync(root, { recursive: true, force: true })
  })
  return f
}

function writeAnimationPlugin(f, version = '0.3.0-rc.4', type = 'commonjs') {
  const main = type === 'module' ? 'lib/index.js' : 'lib/index.cjs'
  f.write('node_modules/@deepseek-ai/dsh-cua-animations/package.json', JSON.stringify({
    name: '@deepseek-ai/dsh-cua-animations',
    version,
    type,
    main,
  }))
  f.write(`node_modules/@deepseek-ai/dsh-cua-animations/${main}`,
    type === 'module' ? 'export const directory = import.meta.url' : 'module.exports = __dirname')
}

for (const pluginVersion of ['0.3.0-rc.4', '0.3.0-rc.5']) {
  test(`official animation package ${pluginVersion} is materialized with the bundled rc.5 animator beside it`, (t) => {
    const f = animatorFixture(t, { pluginVersion })
    writeAnimationPlugin(f, pluginVersion)
    const directory = f.load('@deepseek-ai/dsh-cua-animations')
    const packageRoot = path.dirname(directory)
    assert.match(packageRoot, /cua-animations-[0-9a-f]{16}$/)
    assert.equal(path.basename(directory), 'lib')
    const copied = path.join(packageRoot, 'native/bin', f.target)
    assert.equal(fs.readFileSync(path.join(copied, f.executableName), 'utf8'), 'official animator fixture')
    assert.equal(fs.readFileSync(path.join(copied, `${f.executableName}.config`), 'utf8'), 'config')
    assert.equal(fs.readFileSync(path.join(copied, 'WindowBorder.metal'), 'utf8'), 'shader')
  })
}

test('ESM animation package resolves its executable relative to the materialized package', async (t) => {
  const f = animatorFixture(t, { platform: 'darwin' })
  writeAnimationPlugin(f, '0.3.0-rc.4', 'module')
  const archiveEntry = path.join(f.archive, 'node_modules/@deepseek-ai/dsh-cua-animations/lib/index.js')
  const loaded = await import(`${pathToFileURL(archiveEntry).href}?animator-esm`)
  assert.match(loaded.directory, /cua-animations-[0-9a-f]{16}\/lib\/index\.js$/)
  const executable = path.resolve(path.dirname(fileURLToPath(loaded.directory)), '../native/bin', f.target, f.executableName)
  assert.equal(fs.existsSync(executable), true)
})

test('animator copy failure logs a diagnostic and falls back to the plugin without the overlay', (t) => {
  const errors = []
  const originalError = console.error
  console.error = (...args) => { errors.push(args.join(' ')) }
  const f = animatorFixture(t)
  writeAnimationPlugin(f, '0.3.0-rc.4')
  const blocked = path.join(f.resources, f.target, `${f.executableName}.config`)
  const originalRead = fs.readFileSync
  let denied = 0
  fs.readFileSync = function (filename, ...args) {
    if (typeof filename === 'string' && path.resolve(filename) === blocked) {
      denied++
      throw Object.assign(new Error(`simulated EACCES for ${blocked}`), { code: 'EACCES' })
    }
    return originalRead.call(this, filename, ...args)
  }
  try {
    const directory = f.load('@deepseek-ai/dsh-cua-animations')
    assert.equal(denied, 1)
    assert.equal(directory, path.join(f.cache, 'node_modules/@deepseek-ai/dsh-cua-animations/lib'))
    assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/@deepseek-ai/dsh-cua-animations/native')), false)
    assert.equal(errors.filter(line => /CUA_ANIMATOR_MATERIALIZATION_FAILED/.test(line)).length, 1)
    assert.equal(fs.readdirSync(path.dirname(f.cache)).some(name => name.startsWith('cua-animations-')), false)
  }
  finally {
    fs.readFileSync = originalRead
    console.error = originalError
  }
})

test('animation plugins at different archive paths receive separate animator caches', (t) => {
  const f = animatorFixture(t)
  const copies = [
    ['node_modules/@deepseek-ai/dsh-cua-animations', '0.3.0-rc.4'],
    ['node_modules/wrapper/node_modules/@deepseek-ai/dsh-cua-animations', '0.3.0-rc.5'],
  ]
  for (const [location, version] of copies) {
    f.write(`${location}/package.json`, JSON.stringify({
      name: '@deepseek-ai/dsh-cua-animations',
      version,
      main: 'lib/index.cjs',
    }))
    f.write(`${location}/lib/index.cjs`, 'module.exports = __dirname')
  }
  const top = f.load('@deepseek-ai/dsh-cua-animations')
  const nested = f.load('./node_modules/wrapper/node_modules/@deepseek-ai/dsh-cua-animations')
  assert.notEqual(path.dirname(top), path.dirname(nested))
  for (const [directory, version] of [[top, '0.3.0-rc.4'], [nested, '0.3.0-rc.5']]) {
    const packageRoot = path.dirname(directory)
    assert.equal(JSON.parse(fs.readFileSync(path.join(packageRoot, 'package.json'), 'utf8')).version, version)
    assert.equal(fs.readFileSync(path.join(packageRoot, 'native/bin', f.target, f.executableName), 'utf8'), 'official animator fixture')
  }
})

test('animator cache is invalidated when a companion resource changes without changing the executable', (t) => {
  const f = animatorFixture(t)
  writeAnimationPlugin(f, '0.3.0-rc.4')
  const first = path.dirname(f.load('@deepseek-ai/dsh-cua-animations'))
  const firstConfig = path.join(first, 'native/bin', f.target, `${f.executableName}.config`)
  assert.equal(fs.readFileSync(firstConfig, 'utf8'), 'config')
  fs.writeFileSync(path.join(f.resources, f.target, `${f.executableName}.config`), 'config-v2')
  f.hook.deregister()
  const secondHook = register(f.archive, f.cache)
  t.after(() => secondHook.deregister())
  const secondRequire = createRequire(path.join(f.archive, 'entry-second.cjs'))
  for (const filename of Object.keys(secondRequire.cache)) {
    if (filename.startsWith(first))
      delete secondRequire.cache[filename]
  }
  Module._pathCache = Object.create(null)
  const second = path.dirname(secondRequire('@deepseek-ai/dsh-cua-animations'))
  assert.notEqual(second, first)
  assert.equal(fs.readFileSync(path.join(second, 'native/bin', f.target, `${f.executableName}.config`), 'utf8'), 'config-v2')
})

test('Linux ignores animator resources and leaves the animation plugin in the archive without overlay injection', (t) => {
  const f = animatorFixture(t, { platform: 'linux' })
  writeAnimationPlugin(f, '0.3.0-rc.4')
  const directory = f.load('@deepseek-ai/dsh-cua-animations')
  assert.equal(directory, path.join(f.archive, 'node_modules/@deepseek-ai/dsh-cua-animations/lib'))
  assert.equal(fs.existsSync(path.join(f.archive, 'node_modules/@deepseek-ai/dsh-cua-animations/native')), false)
  assert.equal(fs.readdirSync(path.dirname(f.cache)).some(name => name.startsWith('cua-animations-')), false)
})

for (const [label, options, pattern] of [
  ['missing resources', { missing: true }, /CUA_ANIMATOR_RESOURCE_INVALID/],
  ['corrupted executable', { corrupt: true }, /CUA_ANIMATOR_RESOURCE_INVALID/],
  ['invalid compatibility manifest', { compatiblePluginVersions: null }, /CUA_ANIMATOR_RESOURCE_INVALID/],
  ['plugin version 0.3.0-rc.6 mismatch', { pluginVersion: '0.3.0-rc.6' }, /CUA_ANIMATOR_VERSION_MISMATCH/],
  ['plugin version 0.4.0-rc.1 mismatch', { pluginVersion: '0.4.0-rc.1' }, /CUA_ANIMATOR_VERSION_MISMATCH/],
]) {
  test(`${label} logs a diagnostic and leaves the plugin loadable without overlays`, (t) => {
    const errors = []
    const original = console.error
    console.error = (...args) => { errors.push(args.join(' ')) }
    t.after(() => { console.error = original })
    const f = animatorFixture(t, options)
    writeAnimationPlugin(f, options.pluginVersion)
    const directory = f.load('@deepseek-ai/dsh-cua-animations')
    assert.equal(directory, path.join(f.archive, 'node_modules/@deepseek-ai/dsh-cua-animations/lib'))
    assert.equal(errors.filter(line => pattern.test(line)).length, 1)
    assert.equal(fs.readdirSync(path.dirname(f.cache)).some(name => name.startsWith('cua-animations-')), false)
  })
}

function fixture(t) {
  const root = fs.mkdtempSync(path.join(scratch, 'unit-'))
  const archive = path.join(root, 'core')
  const cache = path.join(root, 'cache')
  fs.mkdirSync(archive)
  const hook = register(archive, cache)
  function write(filename, content) {
    const destination = path.join(archive, filename)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.writeFileSync(destination, content)
    return destination
  }
  const f = { archive, cache, hook, write, load: createRequire(path.join(archive, 'entry.cjs')) }
  t.after(() => {
    f.hook.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  return f
}

test('native wrapper and complete scoped package resources use the same cache path', (t) => {
  const f = fixture(t)
  f.write('node_modules/@scope/native/package.json', JSON.stringify({ main: 'lib/index.cjs' }))
  f.write('node_modules/@scope/native/lib/index.cjs', 'module.exports = __dirname')
  const helper = f.write('node_modules/@scope/native/bin/helper', 'native helper')
  fs.chmodSync(helper, 0o755)
  f.write('node_modules/@scope/native/lib/native.node', 'not loaded')
  assert.equal(f.load('@scope/native'), path.join(f.cache, 'node_modules/@scope/native/lib'))
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/@scope/native/bin/helper'), 'utf8'), 'native helper')
  assert.equal(fs.statSync(path.join(f.cache, 'node_modules/@scope/native/bin/helper')).mode, fs.statSync(helper).mode)
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/@scope/native/.dsh-native-complete'), 'utf8'), '2')
})

test('cache wrapper resolves nested JavaScript dependencies from its original archive parent', (t) => {
  const f = fixture(t)
  f.write('node_modules/dep/index.js', 'module.exports = "root"')
  f.write('node_modules/native/index.js', 'module.exports = require("dep")')
  f.write('node_modules/native/binding.node', 'not loaded')
  f.write('node_modules/native/node_modules/dep/index.js', 'module.exports = "nested"')
  f.write('node_modules/dep/binding.node', 'not loaded')
  assert.equal(f.load('dep'), 'root')
  assert.equal(f.load('native'), 'nested')
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/native/node_modules/dep/index.js'), 'utf8'), 'module.exports = "nested"')
})

test('missing cache dependency falls back to archive without mixing a hoisted version', (t) => {
  const f = fixture(t)
  f.write('node_modules/dep/index.js', 'module.exports = "root"')
  f.write('node_modules/dep/binding.node', 'not loaded')
  f.write('node_modules/outer/index.js', 'module.exports = require("native")')
  f.write('node_modules/outer/node_modules/dep/index.js', 'module.exports = "outer"')
  f.write('node_modules/outer/node_modules/native/index.js', 'module.exports = require("dep")')
  f.write('node_modules/outer/node_modules/native/binding.node', 'not loaded')
  assert.equal(f.load('dep'), 'root')
  assert.equal(f.load('outer'), 'outer')
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/outer/index.js')), false)
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/outer/node_modules/dep/index.js')), false)
})

test('deregister restores the CommonJS resolver and remains idempotent', (t) => {
  const resolveFilename = Module._resolveFilename
  const f = fixture(t)
  assert.notEqual(Module._resolveFilename, resolveFilename)
  assert.equal(f.load('node:fs'), fs)
  f.hook.deregister()
  assert.equal(Module._resolveFilename, resolveFilename)
  f.hook.deregister()
  assert.equal(Module._resolveFilename, resolveFilename)
})

for (const nested of [false, true]) {
  test(`HMR pre-resolution keeps ${nested ? 'nested' : 'hoisted'} dependencies on their archive parent`, (t) => {
    const f = fixture(t)
    f.write('node_modules/dep/index.js', 'module.exports = "root"')
    f.write('node_modules/dep/binding.node', 'not loaded')
    f.write('node_modules/outer/index.js', 'module.exports = require("native")')
    f.write('node_modules/outer/node_modules/native/index.js', 'module.exports = require("dep")')
    f.write('node_modules/outer/node_modules/native/binding.node', 'not loaded')
    if (nested)
      f.write('node_modules/outer/node_modules/dep/index.js', 'module.exports = "nested"')
    const load = Module._load
    Module._load = function (request, parent, isMain, ...options) {
      const filename = Module.isBuiltin(request) ? request : Module._resolveFilename(request, parent, isMain)
      return load.call(this, filename, parent, isMain, ...options)
    }
    try {
      if (nested)
        assert.equal(f.load('dep'), 'root')
      assert.equal(f.load('outer'), nested ? 'nested' : 'root')
      assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/outer/index.js')), false)
      assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/outer/node_modules/dep/index.js')), false)
    }
    finally {
      Module._load = load
    }
  })
}

test('node-pty wrapper is materialized before it calculates helper directories', (t) => {
  const f = fixture(t)
  f.write('node_modules/node-pty/index.js', 'module.exports = __dirname')
  f.write('node_modules/node-pty/helpers/agent.js', 'helper')
  assert.equal(f.load('node-pty'), path.join(f.cache, 'node_modules/node-pty'))
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/node-pty/helpers/agent.js'), 'utf8'), 'helper')
})

function runtimeVariant(t, platform, electron) {
  const descriptor = Object.getOwnPropertyDescriptor(process, 'platform')
  const version = Object.getOwnPropertyDescriptor(process.versions, 'electron')
  Object.defineProperty(process, 'platform', { value: platform, configurable: true })
  if (electron === undefined)
    delete process.versions.electron
  else
    Object.defineProperty(process.versions, 'electron', { value: electron, configurable: true })
  t.after(() => {
    Object.defineProperty(process, 'platform', descriptor)
    if (version === undefined)
      delete process.versions.electron
    else
      Object.defineProperty(process.versions, 'electron', version)
  })
}

test('Electron on Linux refuses sharp prebuilt Linux binaries before they load', (t) => {
  const f = fixture(t)
  f.write('node_modules/@img/sharp-linux-x64/sharp.node', 'prebuilt binary')
  f.write('node_modules/@img/sharp-libvips-linux-x64/package.json', JSON.stringify({ name: '@img/sharp-libvips-linux-x64' }))
  f.write('node_modules/@img/sharp-libvips-linux-x64/lib/libvips-cpp.so.42', 'prebuilt library')
  runtimeVariant(t, 'linux', '44.7.0')
  assert.throws(() => f.load('@img/sharp-linux-x64/sharp.node'), { code: 'ERR_DSH_SHARP_ELECTRON_LINUX', message: /issue #1490/ })
  assert.throws(() => f.load('@img/sharp-libvips-linux-x64/package.json'), { code: 'ERR_DSH_SHARP_ELECTRON_LINUX' })
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/@img')), false)
})

test('Electron on Linux keeps sharp WebAssembly fallback resolvable', (t) => {
  const f = fixture(t)
  f.write('node_modules/@img/sharp-wasm32/sharp.node', 'wasm binary')
  runtimeVariant(t, 'linux', '44.7.0')
  assert.throws(() => f.load('@img/sharp-wasm32/sharp.node'), { code: 'ERR_DLOPEN_FAILED' })
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/@img/sharp-wasm32/sharp.node')), true)
})

test('Electron on Linux keeps other native packages loadable', (t) => {
  const f = fixture(t)
  f.write('node_modules/node-pty/index.js', 'module.exports = __dirname')
  f.write('node_modules/node-pty/build/Release/pty.node', 'terminal binding')
  f.write('node_modules/koffi/index.js', 'module.exports = __dirname')
  f.write('node_modules/koffi/build/koffi.node', 'ffi binding')
  runtimeVariant(t, 'linux', '44.7.0')
  assert.equal(f.load('node-pty'), path.join(f.cache, 'node_modules/node-pty'))
  assert.equal(f.load('koffi'), path.join(f.cache, 'node_modules/koffi'))
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/koffi/build/koffi.node'), 'utf8'), 'ffi binding')
})

for (const [runtime, platform, electron] of [
  ['plain Node on Linux', 'linux', undefined],
  ['Electron on Windows', 'win32', '44.7.0'],
]) {
  test(`${runtime} still materializes sharp prebuilt binaries from the archive`, (t) => {
    const f = fixture(t)
    f.write('node_modules/@img/sharp-linux-x64/sharp.node', 'prebuilt binary')
    runtimeVariant(t, platform, electron)
    assert.throws(() => f.load('@img/sharp-linux-x64/sharp.node'), { code: 'ERR_DLOPEN_FAILED' })
    assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/@img/sharp-linux-x64/sharp.node')), true)
  })
}

test('Electron on Linux refuses the sharp entry point when the archive has no WebAssembly fallback', (t) => {
  const f = fixture(t)
  const entry = f.write('node_modules/sharp/index.js', 'require("node:fs").writeFileSync(require("node:path").join(__dirname, "executed.txt"), "1")')
  runtimeVariant(t, 'linux', '44.7.0')
  let error
  try {
    f.load('sharp')
  }
  catch (thrown) {
    error = thrown
  }
  assert.ok(error, 'sharp entry must be refused')
  assert.equal(error.code, 'ERR_DSH_SHARP_ELECTRON_LINUX')
  assert.match(error.message, /issue #1504/)
  assert.doesNotMatch(error.message, /Possible solutions|npm install/)
  assert.equal(fs.existsSync(path.join(path.dirname(entry), 'executed.txt')), false)
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/sharp')), false)
})

test('Electron on Linux keeps the sharp entry point when the archive contains the WebAssembly fallback', (t) => {
  const f = fixture(t)
  f.write('node_modules/sharp/index.js', 'module.exports = "sharp entry"')
  f.write('node_modules/@img/sharp-wasm32/sharp.node', 'wasm binary')
  runtimeVariant(t, 'linux', '44.7.0')
  assert.equal(f.load('sharp'), 'sharp entry')
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/sharp/index.js'), 'utf8'), 'module.exports = "sharp entry"')
})

for (const [runtime, platform, electron] of [
  ['plain Node on Linux', 'linux', undefined],
  ['Electron on Windows', 'win32', '44.7.0'],
]) {
  test(`${runtime} keeps the sharp entry point loadable without a WebAssembly fallback`, (t) => {
    const f = fixture(t)
    f.write('node_modules/sharp/index.js', 'module.exports = "sharp entry"')
    runtimeVariant(t, platform, electron)
    assert.equal(f.load('sharp'), 'sharp entry')
  })
}

function directoryFixture(t) {
  const root = fs.mkdtempSync(path.join(scratch, 'directory-'))
  function write(filename, content) {
    const destination = path.join(root, filename)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.writeFileSync(destination, content)
    return destination
  }
  const load = createRequire(path.join(root, 'entry.cjs'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  return { root, write, load }
}

test('Electron on Linux refuses sharp prebuilt binaries for a directory core', (t) => {
  const f = directoryFixture(t)
  f.write('node_modules/@img/sharp-linux-x64/sharp.node', 'prebuilt binary')
  f.write('node_modules/@img/sharp-libvips-linux-x64/package.json', JSON.stringify({ name: '@img/sharp-libvips-linux-x64' }))
  f.write('node_modules/@img/sharp-wasm32/package.json', JSON.stringify({ name: '@img/sharp-wasm32' }))
  f.write('node_modules/@scope/plain/index.js', 'module.exports = "plain"')
  runtimeVariant(t, 'linux', '44.7.0')
  const guard = register.guardElectronLinuxSharp()
  t.after(() => guard.deregister())
  assert.throws(() => f.load('@img/sharp-linux-x64/sharp.node'), { code: 'ERR_DSH_SHARP_ELECTRON_LINUX', message: /issues #1490, #1641/ })
  assert.throws(() => f.load('@img/sharp-libvips-linux-x64/package.json'), { code: 'ERR_DSH_SHARP_ELECTRON_LINUX' })
  assert.equal(f.load('@img/sharp-wasm32/package.json').name, '@img/sharp-wasm32')
  assert.equal(f.load('@scope/plain'), 'plain')
})

test('plain Node keeps sharp prebuilt binaries loadable for a directory core', (t) => {
  const f = directoryFixture(t)
  f.write('node_modules/@img/sharp-linux-x64/sharp.node', 'prebuilt binary')
  runtimeVariant(t, 'linux', undefined)
  const guard = register.guardElectronLinuxSharp()
  t.after(() => guard.deregister())
  assert.throws(() => f.load('@img/sharp-linux-x64/sharp.node'), { code: 'ERR_DLOPEN_FAILED' })
})

test('directory core guard stops refusing once deregistered', (t) => {
  const f = directoryFixture(t)
  f.write('node_modules/@img/sharp-linux-x64/package.json', JSON.stringify({ name: '@img/sharp-linux-x64' }))
  runtimeVariant(t, 'linux', '44.7.0')
  const guard = register.guardElectronLinuxSharp()
  assert.throws(() => f.load('@img/sharp-linux-x64/package.json'), { code: 'ERR_DSH_SHARP_ELECTRON_LINUX' })
  guard.deregister()
  assert.equal(f.load('@img/sharp-linux-x64/package.json').name, '@img/sharp-linux-x64')
})

test('pure JavaScript parent remains archived when only a nested dependency is native', (t) => {
  const f = fixture(t)
  f.write('node_modules/outer/index.js', 'module.exports = __dirname')
  f.write('node_modules/outer/node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/outer/node_modules/native/binding.node', 'not loaded')
  assert.equal(f.load('outer'), path.join(f.archive, 'node_modules/outer'))
  assert.equal(fs.existsSync(f.cache), false)
})

test('completed package cache is reused without rewriting content', (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  f.load('native')
  const filename = path.join(f.cache, 'node_modules/native/binding.node')
  const before = fs.statSync(filename).mtimeMs
  const second = register(f.archive, f.cache)
  assert.equal(second, f.hook)
  assert.equal(f.load('native'), path.join(f.cache, 'node_modules/native'))
  assert.equal(fs.statSync(filename).mtimeMs, before)
  f.hook.deregister()
  f.hook = register(f.archive, f.cache)
  delete require.cache[path.join(f.cache, 'node_modules/native/index.js')]
  assert.equal(f.load('native'), path.join(f.cache, 'node_modules/native'))
  assert.equal(fs.statSync(filename).mtimeMs, before)
})

test('materialized package carries its hoisted dependency beside the entry so a bare child process can resolve it', (t) => {
  const f = fixture(t)
  f.write('node_modules/@scope/pkg/package.json', JSON.stringify({ main: 'lib/index.js', dependencies: { fflate: '^0.8.2' } }))
  f.write('node_modules/@scope/pkg/lib/index.js', 'const fflate = require("fflate"); if (require.main === module) process.stdout.write(fflate); module.exports = fflate')
  f.write('node_modules/@scope/pkg/lib/pkg.node', 'not loaded')
  f.write('node_modules/fflate/package.json', JSON.stringify({ main: 'lib/index.cjs', dependencies: { saxes: '^6.0.0' } }))
  f.write('node_modules/fflate/lib/index.cjs', 'module.exports = "fflate"')
  f.write('node_modules/saxes/package.json', JSON.stringify({ main: 'lib/saxes.js' }))
  f.write('node_modules/saxes/lib/saxes.js', 'module.exports = "saxes"')
  assert.equal(f.load('@scope/pkg'), 'fflate')
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/@scope/pkg/lib/pkg.node')), true)
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/@scope/pkg/node_modules/fflate/lib/index.cjs'), 'utf8'), 'module.exports = "fflate"')
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/@scope/pkg/node_modules/saxes/lib/saxes.js'), 'utf8'), 'module.exports = "saxes"')
  const entry = path.join(f.cache, 'node_modules/@scope/pkg/lib/index.js')
  const script = 'process.stdout.write(require.resolve("fflate", { paths: [require("node:path").dirname(process.env.DSH_PROBE_ENTRY)] }))'
  const bare = childProcess.spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 10000, env: { ...process.env, DSH_PROBE_ENTRY: entry } })
  assert.equal(bare.status, 0, bare.stderr)
  assert.equal(bare.stdout, path.join(f.cache, 'node_modules/@scope/pkg/node_modules/fflate/lib/index.cjs'))
})

test('materialized package keeps its private node_modules copy of a hoisted dependency', (t) => {
  const f = fixture(t)
  f.write('node_modules/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { koffi: '^3.1.1' } }))
  f.write('node_modules/pkg/index.js', 'module.exports = require("koffi")')
  f.write('node_modules/pkg/binding.node', 'not loaded')
  f.write('node_modules/pkg/node_modules/koffi/index.js', 'module.exports = "private koffi"')
  f.write('node_modules/koffi/index.js', 'module.exports = "hoisted koffi"')
  f.write('node_modules/koffi/build/koffi.node', 'ffi binding')
  assert.equal(f.load('pkg'), 'private koffi')
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/pkg/node_modules/koffi/index.js'), 'utf8'), 'module.exports = "private koffi"')
})

test('hoisted dependency keeps the private node_modules tree it needs at runtime', (t) => {
  const f = fixture(t)
  f.write('node_modules/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { fflate: '^0.8.2' } }))
  f.write('node_modules/pkg/index.js', 'module.exports = require("fflate")')
  f.write('node_modules/pkg/binding.node', 'not loaded')
  f.write('node_modules/fflate/index.js', 'module.exports = require("vendor-only")')
  f.write('node_modules/fflate/node_modules/vendor-only/index.js', 'module.exports = "vendor only"')
  assert.equal(f.load('pkg'), 'vendor only')
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/pkg/node_modules/fflate/node_modules/vendor-only/index.js'), 'utf8'), 'module.exports = "vendor only"')
})

test('two different versions of the same dependency keep their own copies instead of merging by name', (t) => {
  const f = fixture(t)
  f.write('node_modules/@scope/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { a: '^1.0.0' } }))
  f.write('node_modules/@scope/pkg/index.js', 'module.exports = [require("a"), require("x")]')
  f.write('node_modules/@scope/pkg/binding.node', 'not loaded')
  f.write('node_modules/@scope/pkg/node_modules/x/package.json', JSON.stringify({ main: 'index.js', version: '1.0.0' }))
  f.write('node_modules/@scope/pkg/node_modules/x/index.js', 'module.exports = "x@1"')
  f.write('node_modules/a/package.json', JSON.stringify({ main: 'index.js', dependencies: { x: '^2.0.0' } }))
  f.write('node_modules/a/index.js', 'module.exports = require("x")')
  f.write('node_modules/x/package.json', JSON.stringify({ main: 'index.js', version: '2.0.0' }))
  f.write('node_modules/x/index.js', 'module.exports = "x@2"')
  assert.deepEqual(f.load('@scope/pkg'), ['x@2', 'x@1'])
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/@scope/pkg/node_modules/a/node_modules/x/index.js'), 'utf8'), 'module.exports = "x@2"')
  assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/@scope/pkg/node_modules/x/index.js'), 'utf8'), 'module.exports = "x@1"')
})

test('sibling packages sharing a hoisted dependency see one shared copy a bare child process can resolve', (t) => {
  const f = fixture(t)
  f.write('node_modules/@scope/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { a: '^1.0.0', b: '^1.0.0' } }))
  f.write('node_modules/@scope/pkg/index.js', 'module.exports = [require("a"), require("b")]')
  f.write('node_modules/@scope/pkg/binding.node', 'not loaded')
  f.write('node_modules/a/package.json', JSON.stringify({ main: 'index.js', dependencies: { x: '^1.0.0' } }))
  f.write('node_modules/a/index.js', 'module.exports = require("x")')
  f.write('node_modules/b/package.json', JSON.stringify({ main: 'index.js', dependencies: { x: '^1.0.0' } }))
  f.write('node_modules/b/index.js', 'module.exports = require("x")')
  f.write('node_modules/x/package.json', JSON.stringify({ main: 'index.js' }))
  f.write('node_modules/x/index.js', 'module.exports = "shared x"')
  assert.deepEqual(f.load('@scope/pkg'), ['shared x', 'shared x'])
  const owner = path.join(f.cache, 'node_modules/@scope/pkg/node_modules')
  assert.equal(fs.readFileSync(path.join(owner, 'x/index.js'), 'utf8'), 'module.exports = "shared x"')
  assert.equal(fs.existsSync(path.join(owner, 'a/node_modules')), false)
  assert.equal(fs.existsSync(path.join(owner, 'b/node_modules')), false)
  const script = 'process.stdout.write(JSON.stringify([require(process.env.DSH_PROBE_OWNER + "/a"), require(process.env.DSH_PROBE_OWNER + "/b")]))'
  const bare = childProcess.spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 10000, env: { ...process.env, DSH_PROBE_OWNER: owner } })
  assert.equal(bare.status, 0, bare.stderr)
  assert.deepEqual(JSON.parse(bare.stdout), ['shared x', 'shared x'])
})

test('a diamond dependency graph does not multiply copies by path count', { timeout: 20000 }, (t) => {
  const f = fixture(t)
  const layers = 5
  const deps = (name) => {
    const next = Number(name.slice(1)) + 1
    return next < layers ? { [`a${next}`]: '^1.0.0', [`b${next}`]: '^1.0.0' } : {}
  }
  f.write('node_modules/@scope/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { a0: '^1.0.0', b0: '^1.0.0' } }))
  f.write('node_modules/@scope/pkg/index.js', 'module.exports = "ok"')
  f.write('node_modules/@scope/pkg/binding.node', 'not loaded')
  for (let level = 0; level < layers; level++) {
    for (const name of [`a${level}`, `b${level}`]) {
      f.write(`node_modules/${name}/package.json`, JSON.stringify({ main: 'index.js', dependencies: deps(name) }))
      f.write(`node_modules/${name}/index.js`, 'module.exports = "ok"')
    }
  }
  assert.equal(f.load('@scope/pkg'), 'ok')
  const owner = path.join(f.cache, 'node_modules/@scope/pkg/node_modules')
  const script = 'process.stdout.write(JSON.stringify(require(process.env.DSH_PROBE_ENTRY + "/a0")))'
  const bare = childProcess.spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 15000, env: { ...process.env, DSH_PROBE_ENTRY: owner } })
  assert.equal(bare.status, 0, bare.stderr)
  const copies = fs.readdirSync(owner).filter(name => name !== 'a0' && name !== 'b0').length
  assert.ok(copies <= layers * 2, `expected at most ${layers * 2} extra copies, found ${copies}`)
})

test('a dependency cycle stops nesting and keeps every owner resolvable', { timeout: 20000 }, (t) => {
  const f = fixture(t)
  f.write('node_modules/@scope/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { a: '^1.0.0' } }))
  f.write('node_modules/@scope/pkg/index.js', 'module.exports = require("a")')
  f.write('node_modules/@scope/pkg/binding.node', 'not loaded')
  f.write('node_modules/a/package.json', JSON.stringify({ main: 'index.js', dependencies: { b: '^1.0.0' } }))
  f.write('node_modules/a/index.js', 'module.exports = "a->" + require("b")')
  f.write('node_modules/b/package.json', JSON.stringify({ main: 'index.js', dependencies: { a: '^1.0.0' } }))
  f.write('node_modules/b/index.js', 'module.exports = "b"')
  assert.equal(f.load('@scope/pkg'), 'a->b')
  const owner = path.join(f.cache, 'node_modules/@scope/pkg/node_modules')
  assert.equal(fs.readFileSync(path.join(owner, 'b/index.js'), 'utf8'), 'module.exports = "b"')
  assert.equal(fs.existsSync(path.join(owner, 'a/node_modules')), false)
  const script = 'process.stdout.write(require(process.env.DSH_PROBE_OWNER + "/a"))'
  const bare = childProcess.spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 10000, env: { ...process.env, DSH_PROBE_OWNER: owner } })
  assert.equal(bare.status, 0, bare.stderr)
  assert.equal(bare.stdout, 'a->b')
})

test('a cycle back to a package keeps the nearest same-name version a bare child process resolves', (t) => {
  const f = fixture(t)
  f.write('node_modules/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { a: '^1.0.0' } }))
  f.write('node_modules/pkg/index.js', 'module.exports = require("a").b.c')
  f.write('node_modules/pkg/binding.node', 'not loaded')
  f.write('node_modules/a/package.json', JSON.stringify({ main: 'index.js', version: '1.0.0', dependencies: { b: '^1.0.0' } }))
  f.write('node_modules/a/index.js', 'exports.version = "a@1"; exports.b = require("b")')
  f.write('node_modules/b/package.json', JSON.stringify({ main: 'index.js', dependencies: { c: '^1.0.0' } }))
  f.write('node_modules/b/index.js', 'exports.c = require("c")')
  f.write('node_modules/b/node_modules/a/package.json', JSON.stringify({ main: 'index.js', version: '2.0.0' }))
  f.write('node_modules/b/node_modules/a/index.js', 'exports.version = "a@2"')
  f.write('node_modules/c/package.json', JSON.stringify({ main: 'index.js', dependencies: { a: '^1.0.0' } }))
  f.write('node_modules/c/index.js', 'module.exports = require("a").version')
  assert.equal(f.load('pkg'), 'a@1')
  const entry = path.join(f.cache, 'node_modules/pkg/index.js')
  const script = 'process.stdout.write(require(process.env.DSH_PROBE_ENTRY))'
  const bare = childProcess.spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 10000, env: { ...process.env, DSH_PROBE_ENTRY: entry } })
  assert.equal(bare.status, 0, bare.stderr)
  assert.equal(bare.stdout, 'a@1')
})

test('a dependency already placed beside an ancestor is not copied again', (t) => {
  const f = fixture(t)
  f.write('node_modules/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { a: '^1.0.0', x: '^1.0.0' } }))
  f.write('node_modules/pkg/index.js', 'module.exports = require("a")')
  f.write('node_modules/pkg/binding.node', 'not loaded')
  f.write('node_modules/a/package.json', JSON.stringify({ main: 'index.js', dependencies: { x: '^1.0.0' } }))
  f.write('node_modules/a/index.js', 'module.exports = require("x")')
  f.write('node_modules/x/package.json', JSON.stringify({ main: 'index.js' }))
  f.write('node_modules/x/index.js', 'module.exports = "x"')
  assert.equal(f.load('pkg'), 'x')
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/pkg/node_modules/x/index.js')), true)
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/pkg/node_modules/a/node_modules/x')), false)
})

test('a hoisted copy outside the archive resolves its own dependencies through the real archive source', (t) => {
  const f = fixture(t)
  f.write('node_modules/@scope/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { fflate: '^0.8.2' } }))
  f.write('node_modules/@scope/pkg/index.js', 'module.exports = require("fflate")')
  f.write('node_modules/@scope/pkg/binding.node', 'not loaded')
  f.write('node_modules/fflate/package.json', JSON.stringify({ main: 'lib/index.cjs', dependencies: { saxes: '^6.0.0' } }))
  f.write('node_modules/fflate/lib/index.cjs', 'module.exports = require("saxes")')
  f.write('node_modules/saxes/package.json', JSON.stringify({ main: 'lib/saxes.js' }))
  f.write('node_modules/saxes/lib/saxes.js', 'module.exports = "saxes"')
  assert.equal(f.load('@scope/pkg'), 'saxes')
  const entry = path.join(f.cache, 'node_modules/@scope/pkg/node_modules/fflate/lib/index.cjs')
  const script = 'process.stdout.write(require(process.env.DSH_PROBE_ENTRY))'
  const bare = childProcess.spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 10000, env: { ...process.env, DSH_PROBE_ENTRY: entry } })
  assert.equal(bare.status, 0, bare.stderr)
  assert.equal(bare.stdout, 'saxes')
})

test('cache marker without the current version rebuilds the materialized package', (t) => {
  const f = fixture(t)
  f.write('node_modules/native/package.json', JSON.stringify({ main: 'index.js', dependencies: { fflate: '^0.8.2' } }))
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  f.write('node_modules/fflate/index.js', 'module.exports = "fflate"')
  const stale = path.join(f.cache, 'node_modules/native')
  fs.mkdirSync(stale, { recursive: true })
  fs.writeFileSync(path.join(stale, 'index.js'), 'module.exports = "stale"')
  fs.writeFileSync(path.join(stale, '.dsh-native-complete'), '1')
  assert.equal(f.load('native'), path.join(f.cache, 'node_modules/native'))
  assert.equal(fs.readFileSync(path.join(stale, 'index.js'), 'utf8'), 'module.exports = __dirname')
  assert.equal(fs.readFileSync(path.join(stale, 'node_modules/fflate/index.js'), 'utf8'), 'module.exports = "fflate"')
  assert.equal(fs.readFileSync(path.join(stale, '.dsh-native-complete'), 'utf8'), '2')
})

test('cache marker with the current version keeps the materialized package untouched', (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  const stale = path.join(f.cache, 'node_modules/native')
  fs.mkdirSync(stale, { recursive: true })
  fs.writeFileSync(path.join(stale, 'index.js'), 'module.exports = "kept"')
  fs.writeFileSync(path.join(stale, '.dsh-native-complete'), '2')
  assert.equal(f.load('native'), 'kept')
  assert.equal(fs.readFileSync(path.join(stale, 'index.js'), 'utf8'), 'module.exports = "kept"')
  assert.equal(fs.existsSync(path.join(stale, 'binding.node')), false)
})

function cacheEntryFixture(t) {
  const f = fixture(t)
  f.write('node_modules/koffi/index.js', 'module.exports = __dirname')
  f.write('node_modules/koffi/build/koffi.node', 'ffi binding')
  f.write('node_modules/@scope/pkg/package.json', JSON.stringify({ main: 'index.js', dependencies: { fflate: '^0.8.2' } }))
  f.write('node_modules/@scope/pkg/index.js', `const result = [require("fflate"), require(require("node:path").join(process.env.DSH_CORE_ARCHIVE, "node_modules", "koffi", "index.js"))]; if (require.main === module) { if (process.send) process.send(result); else process.stdout.write(JSON.stringify(result)) } module.exports = result`)
  f.write('node_modules/@scope/pkg/pkg.node', 'not loaded')
  f.write('node_modules/fflate/index.js', 'module.exports = "fflate"')
  f.load('@scope/pkg')
  return { f, entry: path.join(f.cache, 'node_modules/@scope/pkg/index.js') }
}

test('materialized entry outside the archive receives the preload and resolves sibling native packages through the cache', (t) => {
  const { f, entry } = cacheEntryFixture(t)
  const result = childProcess.spawnSync(process.execPath, [entry], { encoding: 'utf8', timeout: 10000 })
  assert.equal(result.status, 0, result.stderr)
  assert.deepEqual(JSON.parse(result.stdout), ['fflate', path.join(f.cache, 'node_modules/koffi')])
})

test('fork on a materialized entry injects the preload without any script argument to inspect', { timeout: 15000 }, async (t) => {
  const { f } = cacheEntryFixture(t)
  const child = childProcess.fork(path.join(f.cache, 'node_modules/@scope/pkg/index.js'), [], { execArgv: [], stdio: ['ignore', 'ignore', 'pipe', 'ipc'] })
  const [[message], [code]] = await Promise.all([once(child, 'message'), once(child, 'exit')])
  assert.deepEqual(message, ['fflate', path.join(f.cache, 'node_modules/koffi')])
  assert.equal(code, 0)
})

test('promisified execFile on a materialized entry injects the same preload', { timeout: 15000 }, async (t) => {
  const { f, entry } = cacheEntryFixture(t)
  const output = await promisify(childProcess.execFile)(process.execPath, ['--eval', 'process.stdout.write(JSON.stringify(require(process.argv[1])))', entry], { timeout: 10000 })
  assert.deepEqual(JSON.parse(output.stdout), ['fflate', path.join(f.cache, 'node_modules/koffi')])
  assert.equal(output.stderr, '')
})

test('ESM native package resolves its missing JavaScript dependency from archive', async (t) => {
  const f = fixture(t)
  f.write('node_modules/dep/package.json', JSON.stringify({ type: 'module', main: 'index.js' }))
  f.write('node_modules/dep/index.js', 'export default "archived"')
  const entry = f.write('node_modules/native/index.mjs', 'import dep from "dep"; export default dep')
  f.write('node_modules/native/binding.node', 'not loaded')
  const loaded = await import(pathToFileURL(entry).href)
  assert.equal(loaded.default, 'archived')
  assert.equal(fs.existsSync(path.join(f.cache, 'node_modules/dep')), false)
})

test('native package missing dependency reports MODULE_NOT_FOUND', (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = require("missing-native-dependency")')
  f.write('node_modules/native/binding.node', 'not loaded')
  assert.throws(() => f.load('native'), { code: 'MODULE_NOT_FOUND' })
})

test('materialization preserves symbolic directory links', (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  const resource = f.write('node_modules/native/resources/data.txt', 'linked data')
  const link = path.join(f.archive, 'node_modules/native/linked')
  fs.symlinkSync(process.platform === 'win32' ? path.dirname(resource) : 'resources', link, process.platform === 'win32' ? 'junction' : 'dir')
  f.load('native')
  const copied = path.join(f.cache, 'node_modules/native/linked')
  assert.equal(fs.lstatSync(copied).isSymbolicLink(), true)
  assert.equal(fs.readlinkSync(copied), fs.readlinkSync(link))
  assert.equal(fs.readFileSync(path.join(copied, 'data.txt'), 'utf8'), 'linked data')
})

test('materialization keeps relative directory links valid after staging is renamed', (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  f.write('node_modules/native/resources/data.txt', 'relative link data')
  const link = path.join(f.archive, 'node_modules/native/linked')
  fs.symlinkSync(process.platform === 'win32' ? path.join(f.archive, 'node_modules/native/resources') : 'resources', link, process.platform === 'win32' ? 'junction' : 'dir')
  if (process.platform === 'win32') {
    const readlink = fs.readlinkSync
    t.mock.method(fs, 'readlinkSync', function readlinkSync(filename, ...args) {
      return filename === link ? 'resources' : Reflect.apply(readlink, this, [filename, ...args])
    })
  }
  f.load('native')
  const copied = path.join(f.cache, 'node_modules/native/linked')
  assert.equal(fs.realpathSync(copied), path.join(f.cache, 'node_modules/native/resources'))
  assert.equal(fs.readFileSync(path.join(copied, 'data.txt'), 'utf8'), 'relative link data')
})

test('archive JavaScript child receives preload when launched without inherited execArgv', (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  const entry = f.write('child.cjs', 'process.stdout.write(require("native"))')
  const result = childProcess.spawnSync(process.execPath, [entry], { encoding: 'utf8', timeout: 10000 })
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stdout, path.join(f.cache, 'node_modules/native'))
})

test('forked archive JavaScript receives preload with explicit empty execArgv', { timeout: 15000 }, async (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  const entry = f.write('fork.cjs', 'process.send(require("native"))')
  const child = childProcess.fork(entry, [], { execArgv: [], stdio: ['ignore', 'ignore', 'pipe', 'ipc'] })
  const result = await new Promise((resolve, reject) => {
    child.once('error', reject)
    child.once('message', resolve)
    child.once('exit', (code) => {
      if (code !== 0)
        reject(new Error(`fork exit=${code}`))
    })
  })
  assert.equal(result, path.join(f.cache, 'node_modules/native'))
})

test('worker inherits preload and resolves its native package in cache', { timeout: 15000 }, async (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  const entry = f.write('worker.cjs', 'require("node:worker_threads").parentPort.postMessage(require("native"))')
  const worker = new (require('node:worker_threads').Worker)(entry)
  const result = await new Promise((resolve, reject) => {
    worker.once('message', resolve)
    worker.once('error', reject)
  })
  assert.equal(result, path.join(f.cache, 'node_modules/native'))
  await worker.terminate()
})

test('file URL fork returns IPC from an ordinary script without changing global APIs after deregistration', { timeout: 15000 }, async (t) => {
  const workerThreads = require('node:worker_threads')
  const before = { ...childProcess, Worker: workerThreads.Worker }
  const f = fixture(t)
  const entry = path.join(path.dirname(f.archive), 'ordinary child.cjs')
  fs.writeFileSync(entry, 'process.send("DSH_FILE_FORK_OK")')
  const child = childProcess.fork(pathToFileURL(entry), { execArgv: [], stdio: ['ignore', 'ignore', 'ignore', 'ipc'] })
  try {
    const [message, exit] = await Promise.all([once(child, 'message'), once(child, 'exit')])
    assert.deepEqual(message, ['DSH_FILE_FORK_OK', undefined])
    assert.deepEqual(exit, [0, null])
  }
  finally {
    if (child.exitCode === null)
      child.kill()
    f.hook.deregister()
  }
  assert.deepEqual({ ...childProcess, Worker: workerThreads.Worker }, before)
})

test('data URL worker returns its message without changing global APIs after deregistration', { timeout: 15000 }, async (t) => {
  const workerThreads = require('node:worker_threads')
  const before = { ...childProcess, Worker: workerThreads.Worker }
  const f = fixture(t)
  const entry = new URL('data:text/javascript,import { parentPort } from "node:worker_threads"; parentPort.postMessage("DSH_DATA_WORKER_OK")')
  const worker = new workerThreads.Worker(entry)
  try {
    assert.deepEqual(await once(worker, 'message'), ['DSH_DATA_WORKER_OK'])
  }
  finally {
    await worker.terminate()
    f.hook.deregister()
  }
  assert.deepEqual({ ...childProcess, Worker: workerThreads.Worker }, before)
})

function concurrentMaterializer() {
  const fs = require('node:fs')
  const path = require('node:path')
  const { parentPort, workerData } = require('node:worker_threads')
  const exists = fs.existsSync
  let paused = false
  fs.existsSync = function existsSync(filename) {
    const result = exists(filename)
    if (!paused && filename === path.join(workerData.cache, 'node_modules', workerData.specifier, '.dsh-native-complete')) {
      paused = true
      parentPort.postMessage('ready')
      Atomics.wait(new Int32Array(workerData.gate), workerData.index, 0)
    }
    return result
  }
  require(workerData.preload)(workerData.archive, workerData.cache)
  const load = require('node:module').createRequire(path.join(workerData.archive, 'entry.cjs'))
  const loaded = load(workerData.specifier)
  let directory = loaded
  if (workerData.specifier === 'koffi') {
    const pid = loaded.load('kernel32.dll').func('uint32_t __stdcall GetCurrentProcessId()')()
    require('node:assert/strict').equal(pid, require('node:process').pid)
    directory = path.dirname(Object.values(require.cache).find(entry => entry.exports === loaded).filename)
  }
  parentPort.postMessage(directory)
}

async function raceMaterializers(t, archive, cache, specifier) {
  const gate = new SharedArrayBuffer(8)
  const workers = [0, 1].map(index => new Worker(`(${concurrentMaterializer.toString()})()`, {
    eval: true,
    execArgv: [],
    env: { ...process.env, DSH_CORE_ARCHIVE: archive, DSH_CORE_NATIVE_CACHE: cache },
    workerData: { index, gate, specifier, preload: require.resolve('./asar-native.cjs'), archive, cache },
  }))
  t.after(async () => {
    await Promise.all(workers.map(worker => worker.terminate()))
  })
  await Promise.all(workers.map(worker => once(worker, 'message').then(([message]) => assert.equal(message, 'ready'))))
  const loaded = once(workers[0], 'message')
  Atomics.store(new Int32Array(gate), 0, 1)
  Atomics.notify(new Int32Array(gate), 0)
  const [destination] = await loaded
  assert.equal(destination, path.join(cache, 'node_modules', specifier))
  const sentinel = path.join(destination, 'loaded.txt')
  fs.writeFileSync(sentinel, 'already loaded')
  const second = once(workers[1], 'message')
  Atomics.store(new Int32Array(gate), 1, 1)
  Atomics.notify(new Int32Array(gate), 1)
  assert.deepEqual(await second, [destination])
  assert.equal(fs.readFileSync(sentinel, 'utf8'), 'already loaded')
  assert.deepEqual(fs.readdirSync(path.dirname(destination)), [specifier])
}

test('concurrent first materializers reuse the published package without removing loaded files', { timeout: 15000 }, async (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  await raceMaterializers(t, f.archive, f.cache, 'native')
})

test('nested native package loaded before its native parent survives parent publication', (t) => {
  const f = fixture(t)
  f.write('node_modules/koffi/index.js', 'module.exports = __dirname')
  f.write('node_modules/koffi/node_modules/nested/index.js', 'module.exports = __dirname')
  f.write('node_modules/koffi/node_modules/nested/binding.node', 'not loaded')
  const nested = createRequire(path.join(f.archive, 'node_modules/koffi/entry.cjs'))('nested')
  const sentinel = path.join(nested, 'loaded.txt')
  fs.writeFileSync(sentinel, 'nested already loaded')
  assert.equal(f.load('koffi'), path.join(f.cache, 'node_modules/koffi'))
  assert.equal(fs.readFileSync(sentinel, 'utf8'), 'nested already loaded')
  assert.equal(fs.readFileSync(path.join(nested, 'binding.node'), 'utf8'), 'not loaded')
})

test('ordinary Node eval child receives no preload argument', (t) => {
  fixture(t)
  const result = childProcess.spawnSync(process.execPath, ['-e', 'process.stdout.write(JSON.stringify(process.execArgv))'], { encoding: 'utf8', timeout: 10000 })
  assert.equal(result.status, 0, result.stderr)
  assert.deepEqual(JSON.parse(result.stdout), ['-e', 'process.stdout.write(JSON.stringify(process.execArgv))'])
})

test('promisified execFile retains stdout, stderr and the child process', async (t) => {
  fixture(t)
  const pending = promisify(childProcess.execFile)(process.execPath, ['-e', 'process.stdout.write("cloudflared version 2026.10.7\\n"); process.stderr.write("diagnostic")'], { timeout: 5000 })
  assert.equal(typeof pending.child.pid, 'number')
  assert.deepEqual(await pending, { stdout: 'cloudflared version 2026.10.7\n', stderr: 'diagnostic' })
})

test('promisified execFile preserves failure output and exit status', async (t) => {
  fixture(t)
  const pending = promisify(childProcess.execFile)(process.execPath, ['-e', 'process.stdout.write("out"); process.stderr.write("err"); process.exitCode = 7'], { timeout: 5000 })
  await assert.rejects(pending, { code: 7, stdout: 'out', stderr: 'err' })
})

test('promisified execFile redirects archived Node children through the bridge', async (t) => {
  const f = fixture(t)
  f.write('node_modules/native/index.js', 'module.exports = __dirname')
  f.write('node_modules/native/binding.node', 'not loaded')
  const entry = f.write('child.cjs', 'process.stdout.write(require("native"))')
  const result = await promisify(childProcess.execFile)(process.execPath, [entry], { timeout: 5000 })
  assert.equal(result.stdout, path.join(f.cache, 'node_modules/native'))
  assert.equal(result.stderr, '')
})

if (process.env.DSH_ASAR_NATIVE_INTEGRATION === '1') {
  const archive = path.resolve(process.env.DSH_ASAR_TEST_ARCHIVE || '.temp/pkg/core.asar')
  const cache = fs.mkdtempSync(path.join(scratch, 'integration-'))
  const load = createRequire(path.join(archive, 'native-test.cjs'))
  const hook = register(archive, cache)
  require('node:test').after(() => hook.deregister())

  for (const target of ['session koffi', 'sharp']) {
    test(`HMR pre-resolution loads real archived ${target} from a cold cache`, { timeout: 30000 }, () => {
      const coldCache = fs.mkdtempSync(path.join(scratch, 'hmr-real-'))
      const result = childProcess.spawnSync(process.execPath, ['--require', require.resolve('./asar-native.cjs'), '-e', `
        const assert = require('node:assert/strict')
        const { createRequire, Module } = require('node:module')
        const path = require('node:path')
        const archive = process.env.DSH_CORE_ARCHIVE
        const load = createRequire(path.join(archive, 'probe.cjs'))
        const nativeLoad = Module._load
        Module._load = function (request, parent, isMain, ...options) {
          const filename = Module.isBuiltin(request) ? request : Module._resolveFilename(request, parent, isMain)
          return nativeLoad.call(this, filename, parent, isMain, ...options)
        }
        ;(async () => {
          if (process.env.DSH_ASAR_TEST_TARGET === 'session koffi') {
            const sessionLoad = createRequire(path.join(archive, 'node_modules/@deepseek-ai/dsh-session-persistence-jsonl/lib/probe.cjs'))
            const koffi = sessionLoad('koffi')
            const library = koffi.load(process.platform === 'win32' ? 'kernel32.dll' : process.platform === 'darwin' ? 'libSystem.B.dylib' : 'libc.so.6')
            assert.equal(library.func(process.platform === 'win32' ? 'uint32_t __stdcall GetCurrentProcessId()' : 'int getpid()')(), process.pid)
            return
          }
          if (process.platform === 'linux' && process.versions.electron !== undefined) {
            assert.throws(() => load('sharp'), { code: 'ERR_DSH_SHARP_ELECTRON_LINUX', message: /issue #1504/ })
            return
          }
          const sharp = load('sharp')
          const png = await sharp({ create: { width: 3, height: 2, channels: 4, background: '#ff0000' } }).png().toBuffer()
          assert.equal(png.subarray(1, 4).toString(), 'PNG')
          const { data, info } = await sharp(png).raw().toBuffer({ resolveWithObject: true })
          assert.equal(info.width, 3)
          assert.equal(info.height, 2)
          assert.deepEqual([...data.subarray(0, 4)], [255, 0, 0, 255])
        })().catch(error => { console.error(error); process.exitCode = 1 })
      `], { encoding: 'utf8', timeout: 25000, env: { ...process.env, DSH_CORE_ARCHIVE: archive, DSH_CORE_NATIVE_CACHE: coldCache, DSH_ASAR_TEST_TARGET: target } })
      assert.equal(result.status, 0, result.stderr)
    })
  }

  test('real asar directory links retain their resource target during materialization', (t) => {
    const f = fixture(t)
    const linkedArchive = path.join(fs.mkdtempSync(path.join(scratch, 'asar-link-')), 'linked.asar')
    const index = Buffer.from('module.exports = __dirname')
    const binding = Buffer.from('not loaded')
    const data = Buffer.from('linked asar data')
    const native = { files: {
      'index.js': { size: index.length, offset: '0' },
      'binding.node': { size: binding.length, offset: String(index.length) },
      'resources': { files: { 'data.txt': { size: data.length, offset: String(index.length + binding.length) } } },
      'linked': { link: 'node_modules/native/resources' },
    } }
    const json = Buffer.from(JSON.stringify({ files: { node_modules: { files: { native } } } }))
    const padded = Math.ceil(json.length / 4) * 4
    const header = Buffer.alloc(16)
    header.writeUInt32LE(4, 0)
    header.writeUInt32LE(padded + 8, 4)
    header.writeUInt32LE(padded + 4, 8)
    header.writeUInt32LE(json.length, 12)
    require('original-fs').writeFileSync(linkedArchive, Buffer.concat([header, json, Buffer.alloc(padded - json.length), index, binding, data]))
    const hook = register(linkedArchive, f.cache)
    t.after(() => hook.deregister())
    const load = createRequire(path.join(linkedArchive, 'entry.cjs'))
    assert.equal(load('native'), path.join(f.cache, 'node_modules/native'))
    assert.equal(fs.readFileSync(path.join(f.cache, 'node_modules/native/linked/data.txt'), 'utf8'), 'linked asar data')
  })

  test('concurrent real archived koffi loaders keep the published DLL package intact', { timeout: 15000 }, async (t) => {
    const concurrentCache = fs.mkdtempSync(path.join(scratch, 'concurrent-real-'))
    await raceMaterializers(t, archive, concurrentCache, 'koffi')
  })

  test('real archived sharp generates PNG pixels through the physical native package', async () => {
    const sharp = load('sharp')
    const png = await sharp({ create: { width: 3, height: 2, channels: 4, background: '#ff0000' } }).png().toBuffer()
    assert.equal(png.subarray(1, 4).toString(), 'PNG')
    const { data, info } = await sharp(png).raw().toBuffer({ resolveWithObject: true })
    assert.equal(info.width, 3)
    assert.equal(info.height, 2)
    assert.deepEqual([...data.subarray(0, 4)], [255, 0, 0, 255])
    assert.equal(fs.existsSync(path.join(cache, 'node_modules/@deepseek-ai/dsh')), false)
  })

  test('real archived koffi calls the operating system process ID function', () => {
    const koffi = load('koffi')
    const library = koffi.load(process.platform === 'win32' ? 'kernel32.dll' : process.platform === 'darwin' ? 'libSystem.B.dylib' : 'libc.so.6')
    const pid = library.func(process.platform === 'win32' ? 'uint32_t __stdcall GetCurrentProcessId()' : 'int getpid()')()
    assert.equal(pid, process.pid)
  })

  test('real nested koffi keeps its own native version beside the root package', () => {
    const nestedRoot = path.join(archive, 'node_modules/@deepseek-ai/dsh-fs-local/node_modules')
    const nested = createRequire(path.join(nestedRoot, 'probe.cjs'))('koffi')
    assert.equal(load('koffi').version, JSON.parse(fs.readFileSync(path.join(archive, 'node_modules/koffi/package.json'), 'utf8')).version)
    assert.equal(nested.version, JSON.parse(fs.readFileSync(path.join(nestedRoot, 'koffi/package.json'), 'utf8')).version)
    const library = nested.load(process.platform === 'win32' ? 'kernel32.dll' : process.platform === 'darwin' ? 'libSystem.B.dylib' : 'libc.so.6')
    assert.equal(library.func(process.platform === 'win32' ? 'uint32_t __stdcall GetCurrentProcessId()' : 'int getpid()')(), process.pid)
  })

  test('archived ripgrep executable runs from a complete physical package', () => {
    const executable = path.join(archive, `node_modules/@vscode/ripgrep-${process.platform}-${process.arch}`, 'bin', process.platform === 'win32' ? 'rg.exe' : 'rg')
    const result = childProcess.spawnSync(executable, ['--version'], { encoding: 'utf8', timeout: 10000 })
    assert.equal(result.status, 0, result.stderr)
    assert.match(result.stdout, /^ripgrep 15\./)
    assert.equal(fs.existsSync(path.join(cache, path.relative(archive, executable))), true)
  })

  test('real archived node-pty produces command output with a real process and successful exit', { timeout: 15000 }, async (t) => {
    const pty = load('node-pty')
    const windows = process.platform === 'win32'
    const term = pty.spawn(windows ? process.env.ComSpec : '/bin/sh', windows ? ['/d', '/q', '/c', 'echo DSH_NATIVE_PTY_OK'] : ['-c', 'printf DSH_NATIVE_PTY_OK'], { cwd: path.resolve('.temp/native-home'), env: process.env, cols: 80, rows: 24 })
    t.after(() => term.kill())
    let output = ''
    term.onData((data) => {
      output += data
    })
    const exitCode = await new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        term.kill()
        reject(new Error(`terminal timed out: ${output}`))
      }, 10000)
      term.onExit((event) => {
        clearTimeout(timer)
        resolve(event.exitCode)
      })
    })
    assert.ok(term.pid > 0)
    assert.equal(exitCode, 0, output)
    assert.match(output, /DSH_NATIVE_PTY_OK/)
  })
}

function runnerFixture(t, buildArgv) {
  const root = fs.mkdtempSync(path.join(scratch, 'runner-'))
  const archive = path.join(root, 'core')
  const cache = path.join(root, 'cache')
  fs.mkdirSync(archive)
  const entry = path.join(archive, 'worker.js')
  fs.writeFileSync(entry, '')
  const selection = process.env.DSH_SUBPROCESS_RUNNER
  const originalArgv = process.argv
  const hooks = []
  process.env.DSH_SUBPROCESS_RUNNER = 'windows'
  process.argv = buildArgv(entry, archive)
  t.after(() => {
    for (const hook of hooks)
      hook.deregister()
    process.argv = originalArgv
    if (selection === undefined)
      delete process.env.DSH_SUBPROCESS_RUNNER
    else process.env.DSH_SUBPROCESS_RUNNER = selection
    fs.rmSync(root, { recursive: true, force: true })
  })
  return {
    archive,
    cache,
    entry,
    register(targetCache = cache) {
      const hook = register(archive, targetCache)
      hooks.push(hook)
      return hook
    },
  }
}

test('windows subprocess runner hands its preload to an archived Node target', (t) => {
  const f = runnerFixture(t, (entry, archive) => [process.execPath, path.join(archive, 'runner.js'), '--', process.execPath, entry])
  f.register()
  assert.deepEqual(process.argv, [
    process.execPath,
    path.join(f.archive, 'runner.js'),
    '--',
    process.execPath,
    '--require',
    require.resolve('./asar-native.cjs'),
    f.entry,
  ])
  assert.equal(process.env.DSH_CORE_ARCHIVE, f.archive)
  assert.equal(process.env.DSH_CORE_NATIVE_CACHE, f.cache)
})

test('windows subprocess runner leaves a non-Node target argv untouched', (t) => {
  const f = runnerFixture(t, (entry, archive) => [process.execPath, path.join(archive, 'runner.js'), '--', 'tool.exe', entry])
  const before = [...process.argv]
  f.register()
  assert.deepEqual(process.argv, before)
})

test('windows subprocess runner inserts its preload once across registrations', (t) => {
  const f = runnerFixture(t, (entry, archive) => [process.execPath, path.join(archive, 'runner.js'), '--', process.execPath, entry])
  f.register()
  const inserted = [...process.argv]
  assert.equal(inserted.filter(arg => arg === '--require').length, 1)
  f.register(path.join(path.dirname(f.cache), 'second-cache'))
  assert.deepEqual(process.argv, inserted)
})

test('ordinary process without the runner selection keeps its argv', (t) => {
  const f = runnerFixture(t, (entry, archive) => [process.execPath, path.join(archive, 'runner.js'), '--', process.execPath, entry])
  delete process.env.DSH_SUBPROCESS_RUNNER
  const before = [...process.argv]
  f.register()
  assert.deepEqual(process.argv, before)
})

function linuxScopeFixture(t) {
  const root = fs.mkdtempSync(path.join(scratch, 'scope-'))
  const archive = path.join(root, 'core')
  const cache = path.join(root, 'cache')
  const runner = path.join(archive, 'node_modules/@deepseek-ai/dsh-subprocess-local/lib/runner.js')
  fs.mkdirSync(path.dirname(runner), { recursive: true })
  fs.mkdirSync(archive, { recursive: true })
  fs.writeFileSync(runner, '')
  const entry = path.join(archive, 'worker.js')
  fs.writeFileSync(entry, '')
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  return { root, archive, cache, runner, entry }
}

function linuxScopeArguments(f, { unit = 'dsh-subprocess-4242-a1b2c3', runner = f.runner, target = [process.execPath, f.entry, '--keep', 'literal'] } = {}) {
  return [
    '--user',
    '--scope',
    '--quiet',
    '--collect',
    '--expand-environment=no',
    `--unit=${unit}`,
    '--',
    process.execPath,
    runner,
    '--',
    ...target,
  ]
}

function captureChildSpawn(t, archive, cache) {
  const originalSpawn = childProcess.spawn
  const calls = []
  childProcess.spawn = function captureSpawn(filename, args, options) {
    calls.push({ filename, args, options })
    return { pid: 4242 }
  }
  const hook = register(archive, cache)
  t.after(() => {
    hook.deregister()
    childProcess.spawn = originalSpawn
    syncBuiltinESMExports()
  })
  return calls
}

test('linux systemd-run scope hands its preload to the archived Node runner', async (t) => {
  const f = linuxScopeFixture(t)
  const calls = captureChildSpawn(t, f.archive, f.cache)
  const { spawn } = await import('node:child_process')
  const args = linuxScopeArguments(f)
  const before = [...args]
  const options = {
    env: {
      PATH: process.env.PATH,
      ELECTRON_RUN_AS_NODE: '1',
      DSH_SUBPROCESS_RUNNER: path.join(path.dirname(f.archive), 'request.json'),
    },
    detached: true,
  }
  assert.deepEqual(spawn('systemd-run', args, options), { pid: 4242 })
  assert.equal(calls.length, 1)
  const call = calls[0]
  assert.equal(call.filename, 'systemd-run')
  assert.deepEqual(args, before)
  const delimiter = args.indexOf('--')
  assert.deepEqual(call.args, [
    ...args.slice(0, delimiter + 2),
    '--require',
    require.resolve('./asar-native.cjs'),
    ...args.slice(delimiter + 2),
  ])
  assert.equal(call.options.detached, true)
  assert.equal(call.options.env.DSH_CORE_ARCHIVE, f.archive)
  assert.equal(call.options.env.DSH_CORE_NATIVE_CACHE, f.cache)
  assert.equal(call.options.env.DSH_SUBPROCESS_RUNNER, path.join(f.root, 'request.json'))
  assert.equal(call.options.env.ELECTRON_RUN_AS_NODE, '1')
  assert.equal(call.options.env.NODE_OPTIONS, undefined)
  assert.equal(options.env.DSH_CORE_ARCHIVE, undefined)
  assert.equal(options.env.DSH_CORE_NATIVE_CACHE, undefined)
})

test('linux systemd-run leaves probes, service mode and non-Node targets untouched', (t) => {
  const f = linuxScopeFixture(t)
  const calls = captureChildSpawn(t, f.archive, f.cache)
  const env = { PATH: process.env.PATH, DSH_SUBPROCESS_RUNNER: '/run/request.json' }
  const options = { env }
  const probeArgs = [
    '--user',
    '--scope',
    '--quiet',
    '--collect',
    '--expand-environment=no',
    '--unit=dsh-subprocess-probe-1-a',
    '--',
    'systemctl',
    '--user',
    'show',
    'dsh-subprocess-probe-1-a.scope',
    '--property=ActiveState',
    '--value',
  ]
  const serviceArgs = linuxScopeArguments(f)
  serviceArgs.splice(serviceArgs.indexOf('--scope'), 1)
  const otherProgramArgs = linuxScopeArguments(f, { target: ['/usr/bin/true'] })
  const foreignProgram = path.join(f.root, 'foreign-node')
  assert.notEqual(path.resolve(foreignProgram), path.resolve(process.execPath))
  otherProgramArgs[otherProgramArgs.indexOf('--') + 1] = foreignProgram
  childProcess.spawn('systemd-run', probeArgs, options)
  childProcess.spawn('systemd-run', serviceArgs, options)
  childProcess.spawn('systemd-run', otherProgramArgs, options)
  assert.equal(calls.length, 3)
  assert.deepEqual(calls[0].args, probeArgs)
  assert.deepEqual(calls[1].args, serviceArgs)
  assert.deepEqual(calls[2].args, otherProgramArgs)
  for (const call of calls) {
    assert.equal(call.options, options)
    assert.equal(call.options.env, env)
    assert.equal(call.options.env.DSH_CORE_ARCHIVE, undefined)
    assert.equal(call.options.env.DSH_CORE_NATIVE_CACHE, undefined)
  }
})

test('linux systemd-run keeps an existing runner preload and still restores the cache environment', (t) => {
  const f = linuxScopeFixture(t)
  const calls = captureChildSpawn(t, f.archive, f.cache)
  const args = linuxScopeArguments(f)
  args.splice(args.indexOf('--') + 2, 0, '--require', require.resolve('./asar-native.cjs'))
  const before = [...args]
  childProcess.spawn('systemd-run', args, { env: { PATH: process.env.PATH } })
  assert.deepEqual(calls[0].args, before)
  assert.equal(calls[0].args.filter(arg => arg === '--require').length, 1)
  assert.equal(calls[0].options.env.DSH_CORE_ARCHIVE, f.archive)
  assert.equal(calls[0].options.env.DSH_CORE_NATIVE_CACHE, f.cache)
})

test('fake systemd-run runner receives the preload and resolves archived koffi from the native cache', { skip: process.platform === 'win32', timeout: 15000 }, (t) => {
  const f = linuxScopeFixture(t)
  fs.mkdirSync(path.join(f.archive, 'node_modules/koffi/build'), { recursive: true })
  fs.writeFileSync(path.join(f.archive, 'node_modules/koffi/package.json'), JSON.stringify({ name: 'koffi', main: 'index.js' }))
  fs.writeFileSync(path.join(f.archive, 'node_modules/koffi/index.js'), 'module.exports = __dirname')
  fs.writeFileSync(path.join(f.archive, 'node_modules/koffi/build/koffi.node'), 'fake native binding')
  fs.writeFileSync(f.runner, [
    'const koffi = require("koffi")',
    'process.stdout.write(JSON.stringify({',
    '  execArgv: process.execArgv,',
    '  argv: process.argv.slice(2),',
    '  archive: process.env.DSH_CORE_ARCHIVE,',
    '  cache: process.env.DSH_CORE_NATIVE_CACHE,',
    '  nodeOptions: process.env.NODE_OPTIONS,',
    '  koffi,',
    '}))',
  ].join('\n'))
  const bin = path.join(f.root, 'bin')
  const fake = path.join(bin, 'systemd-run')
  fs.mkdirSync(bin)
  fs.writeFileSync(fake, '#!/bin/sh\nwhile [ "$#" -gt 0 ]; do\n  if [ "$1" = "--" ]; then\n    shift\n    break\n  fi\n  shift\ndone\nexec "$@"\n', { mode: 0o755 })
  const hook = register(f.archive, f.cache)
  t.after(() => hook.deregister())
  const result = childProcess.spawnSync(fake, linuxScopeArguments(f), {
    encoding: 'utf8',
    timeout: 10000,
    env: {
      PATH: process.env.PATH,
      ELECTRON_RUN_AS_NODE: '1',
      DSH_SUBPROCESS_RUNNER: path.join(f.root, 'request.json'),
    },
  })
  assert.equal(result.status, 0, result.stderr)
  const output = JSON.parse(result.stdout)
  const bridge = require.resolve('./asar-native.cjs')
  const preload = output.execArgv.indexOf('--require')
  assert.ok(preload >= 0)
  assert.equal(output.execArgv[preload + 1], bridge)
  assert.deepEqual(output.argv, ['--', process.execPath, f.entry, '--keep', 'literal'])
  assert.equal(output.archive, f.archive)
  assert.equal(output.cache, f.cache)
  assert.equal(output.nodeOptions, undefined)
  assert.equal(fs.realpathSync(output.koffi), fs.realpathSync(path.join(f.cache, 'node_modules/koffi')))
  assert.notEqual(fs.realpathSync(output.koffi), fs.realpathSync(path.join(f.archive, 'node_modules/koffi')))
})

function terminalScopeFixture(t) {
  const f = fixture(t)
  f.write('node_modules/node-pty/package.json', JSON.stringify({ name: 'node-pty', main: './lib/index.js' }))
  f.write('node_modules/node-pty/lib/index.js', [
    'exports.spawn = function spawn(file, args, options) { return { kind: "spawn", file, args, options } }',
    'exports.fork = function fork(file, args, options) { return { kind: "fork", file, args, options } }',
    'exports.createTerminal = function createTerminal(file, args, options) { return { kind: "createTerminal", file, args, options } }',
    'exports.native = "native"',
  ].join('\n'))
  f.runner = path.join(f.archive, 'node_modules/@deepseek-ai/dsh-subprocess-local/lib/runner.js')
  f.entry = path.join(f.archive, 'worker.js')
  return f
}

test('linux terminal scope through node-pty receives the preload and cache environment', (t) => {
  const f = terminalScopeFixture(t)
  const pty = f.load('node-pty')
  const args = linuxScopeArguments(f, { unit: 'dsh-terminal-4242-a1b2c3' })
  const before = [...args]
  const options = {
    name: 'xterm-256color',
    cols: 120,
    rows: 40,
    cwd: path.join(path.dirname(f.archive), 'scope-cwd'),
    env: {
      PATH: process.env.PATH,
      ELECTRON_RUN_AS_NODE: '1',
      DSH_SUBPROCESS_RUNNER: path.join(path.dirname(f.archive), 'request.json'),
    },
  }
  const result = pty.spawn('systemd-run', args, options)
  assert.equal(result.kind, 'spawn')
  assert.equal(result.file, 'systemd-run')
  assert.deepEqual(args, before)
  const delimiter = args.indexOf('--')
  assert.deepEqual(result.args, [
    ...args.slice(0, delimiter + 2),
    '--require',
    require.resolve('./asar-native.cjs'),
    ...args.slice(delimiter + 2),
  ])
  assert.equal(result.options.name, 'xterm-256color')
  assert.equal(result.options.cols, 120)
  assert.equal(result.options.rows, 40)
  assert.equal(result.options.cwd, options.cwd)
  assert.equal(result.options.env.DSH_CORE_ARCHIVE, f.archive)
  assert.equal(result.options.env.DSH_CORE_NATIVE_CACHE, f.cache)
  assert.equal(result.options.env.DSH_SUBPROCESS_RUNNER, options.env.DSH_SUBPROCESS_RUNNER)
  assert.equal(result.options.env.ELECTRON_RUN_AS_NODE, '1')
  assert.equal(options.env.DSH_CORE_ARCHIVE, undefined)
  assert.equal(options.env.DSH_CORE_NATIVE_CACHE, undefined)
  assert.equal(pty.native, 'native')
})

test('ordinary node-pty commands and non-Node scope targets keep their arguments and options', (t) => {
  const f = terminalScopeFixture(t)
  const pty = f.load('node-pty')
  const options = { cols: 80, rows: 24, cwd: f.archive, env: { PATH: process.env.PATH, TERM: 'xterm-256color' } }
  const args = ['-l', '--noprofile']
  const shell = pty.spawn('/bin/sh', args, options)
  assert.equal(shell.kind, 'spawn')
  assert.equal(shell.file, '/bin/sh')
  assert.strictEqual(shell.args, args)
  assert.strictEqual(shell.options, options)
  assert.equal(options.env.DSH_CORE_ARCHIVE, undefined)
  const scopeArgs = ['--user', '--scope', '--quiet', '--collect', '--', '/usr/bin/true']
  const command = pty.spawn('systemd-run', scopeArgs, options)
  assert.strictEqual(command.args, scopeArgs)
  assert.strictEqual(command.options, options)
  assert.equal(options.env.DSH_CORE_ARCHIVE, undefined)
  assert.equal(options.env.DSH_CORE_NATIVE_CACHE, undefined)
})

test('terminal scope drops the old node-pty registration after deregister and follows the new cache', (t) => {
  const f = terminalScopeFixture(t)
  const pty = f.load('node-pty')
  const cacheA = f.cache
  const cacheB = path.join(path.dirname(cacheA), 'cache-b')
  const options = { cols: 80, rows: 24, cwd: f.archive, env: { PATH: process.env.PATH } }
  const argsA = linuxScopeArguments(f, { unit: 'dsh-terminal-4242-cache-a' })
  const first = pty.spawn('systemd-run', argsA, options)
  assert.equal(first.options.env.DSH_CORE_ARCHIVE, f.archive)
  assert.equal(first.options.env.DSH_CORE_NATIVE_CACHE, cacheA)
  f.hook.deregister()
  const argsDeregistered = linuxScopeArguments(f, { unit: 'dsh-terminal-4242-deregistered' })
  const deregisteredOptions = { cols: 80, rows: 24, cwd: f.archive, env: { PATH: process.env.PATH } }
  const deregistered = pty.spawn('systemd-run', argsDeregistered, deregisteredOptions)
  assert.strictEqual(deregistered.args, argsDeregistered)
  assert.strictEqual(deregistered.options, deregisteredOptions)
  assert.equal(deregistered.options.env.DSH_CORE_ARCHIVE, undefined)
  assert.equal(deregistered.options.env.DSH_CORE_NATIVE_CACHE, undefined)
  const hookB = register(f.archive, cacheB)
  t.after(() => hookB.deregister())
  const argsB = linuxScopeArguments(f, { unit: 'dsh-terminal-4242-cache-b' })
  const optionsB = { cols: 80, rows: 24, cwd: f.archive, env: { PATH: process.env.PATH } }
  const second = pty.spawn('systemd-run', argsB, optionsB)
  const delimiter = argsB.indexOf('--')
  assert.deepEqual(second.args, [
    ...argsB.slice(0, delimiter + 2),
    '--require',
    require.resolve('./asar-native.cjs'),
    ...argsB.slice(delimiter + 2),
  ])
  assert.equal(second.options.env.DSH_CORE_ARCHIVE, f.archive)
  assert.equal(second.options.env.DSH_CORE_NATIVE_CACHE, cacheB)
  assert.notEqual(second.options.env.DSH_CORE_NATIVE_CACHE, cacheA)
  hookB.deregister()
  const argsFinal = linuxScopeArguments(f, { unit: 'dsh-terminal-4242-final' })
  const finalOptions = { cols: 80, rows: 24, cwd: f.archive, env: { PATH: process.env.PATH } }
  const final = pty.spawn('systemd-run', argsFinal, finalOptions)
  assert.strictEqual(final.args, argsFinal)
  assert.strictEqual(final.options, finalOptions)
  assert.equal(final.options.env.DSH_CORE_NATIVE_CACHE, undefined)
})

test('hoisted node-pty cache entry without an archive counterpart receives the terminal preload', { timeout: 15000 }, (t) => {
  const f = terminalScopeFixture(t)
  f.write('node_modules/owner/package.json', JSON.stringify({ name: 'owner', main: 'index.js', dependencies: { 'node-pty': '1' } }))
  f.write('node_modules/owner/index.js', 'module.exports = require("node-pty")')
  f.write('node_modules/owner/binding.node', 'not loaded')
  f.load('owner')
  assert.equal(fs.existsSync(path.join(f.archive, 'node_modules/owner/node_modules/node-pty/package.json')), false)
  const nested = path.join(f.cache, 'node_modules/owner/node_modules/node-pty/lib/index.js')
  assert.equal(fs.existsSync(nested), true)
  const args = linuxScopeArguments(f, { unit: 'dsh-terminal-4242-hoisted' })
  const script = [
    'const pty = require(process.env.DSH_PROBE_NESTED)',
    'const result = pty.spawn("systemd-run", JSON.parse(process.env.DSH_PROBE_ARGS), { env: { PATH: process.env.PATH } })',
    'process.stdout.write(JSON.stringify({ args: result.args, env: result.options.env }))',
  ].join('\n')
  const child = childProcess.spawnSync(process.execPath, ['--require', require.resolve('./asar-native.cjs'), '-e', script], {
    encoding: 'utf8',
    timeout: 10000,
    env: {
      ...process.env,
      DSH_CORE_ARCHIVE: f.archive,
      DSH_CORE_NATIVE_CACHE: f.cache,
      DSH_PROBE_NESTED: nested,
      DSH_PROBE_ARGS: JSON.stringify(args),
    },
  })
  assert.equal(child.status, 0, child.stderr)
  const output = JSON.parse(child.stdout)
  const delimiter = args.indexOf('--')
  assert.deepEqual(output.args, [
    ...args.slice(0, delimiter + 2),
    '--require',
    require.resolve('./asar-native.cjs'),
    ...args.slice(delimiter + 2),
  ])
  assert.equal(output.env.DSH_CORE_ARCHIVE, f.archive)
  assert.equal(output.env.DSH_CORE_NATIVE_CACHE, f.cache)
})

test('terminal scope matches a real cache path after registering through a symlink alias', (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'pty-alias-'))
  const archive = path.join(root, 'core')
  const real = path.join(root, 'real')
  const alias = path.join(root, 'alias')
  fs.mkdirSync(real)
  fs.mkdirSync(path.join(archive, 'node_modules/node-pty/lib'), { recursive: true })
  fs.symlinkSync(real, alias, process.platform === 'win32' ? 'junction' : 'dir')
  fs.writeFileSync(path.join(archive, 'node_modules/node-pty/package.json'), JSON.stringify({ name: 'node-pty', main: './lib/index.js' }))
  fs.writeFileSync(path.join(archive, 'node_modules/node-pty/lib/index.js'), 'exports.spawn = function spawn(file, args, options) { return { file, args, options } }')
  const cache = path.join(alias, 'cache')
  const hook = register(archive, cache)
  t.after(() => {
    hook.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  const pty = createRequire(path.join(archive, 'entry.cjs'))('node-pty')
  const realCache = path.join(real, 'cache')
  const scope = {
    runner: path.join(realCache, 'node_modules/@deepseek-ai/dsh-subprocess-local/lib/runner.js'),
    entry: path.join(archive, 'worker.js'),
  }
  const args = linuxScopeArguments(scope)
  const options = { cols: 80, rows: 24, cwd: archive, env: { PATH: process.env.PATH } }
  const result = pty.spawn('systemd-run', args, options)
  const delimiter = args.indexOf('--')
  assert.deepEqual(result.args, [
    ...args.slice(0, delimiter + 2),
    '--require',
    require.resolve('./asar-native.cjs'),
    ...args.slice(delimiter + 2),
  ])
  assert.equal(result.options.env.DSH_CORE_ARCHIVE, archive)
  assert.equal(result.options.env.DSH_CORE_NATIVE_CACHE, cache)
  assert.equal(fs.existsSync(path.join(realCache, 'node_modules/node-pty/lib/index.js')), true)
})

test('junction alias of the archive keeps modules resolved from its real path materialized', { skip: process.platform !== 'win32' }, (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'junction-'))
  const archive = path.join(root, 'core')
  const alias = path.join(root, 'alias')
  const cache = path.join(root, 'cache')
  fs.mkdirSync(archive)
  fs.symlinkSync(archive, alias, 'junction')
  const hook = register(alias, cache)
  t.after(() => {
    hook.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(archive, 'node_modules/native/lib'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/native/package.json'), JSON.stringify({ main: 'lib/index.cjs' }))
  fs.writeFileSync(path.join(archive, 'node_modules/native/lib/index.cjs'), 'module.exports = __dirname')
  fs.writeFileSync(path.join(archive, 'node_modules/native/lib/binding.node'), 'not loaded')
  const load = createRequire(path.join(archive, 'entry.cjs'))
  assert.equal(load('native'), path.join(cache, 'node_modules/native/lib'))
})

test('hoisted copy loaded through a junction alias resolves to its archive source', { skip: process.platform !== 'win32' }, (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'junction-cache-'))
  const archive = path.join(root, 'core')
  const cache = path.join(root, 'cache')
  const alias = path.join(root, 'alias')
  fs.mkdirSync(archive)
  fs.mkdirSync(cache)
  fs.symlinkSync(cache, alias, 'junction')
  const hook = register(archive, alias)
  t.after(() => {
    hook.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(archive, 'node_modules/pkg'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/package.json'), JSON.stringify({ main: 'index.js', dependencies: { koffi: '^3.1.1' } }))
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/index.js'), 'module.exports = require("koffi")')
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/binding.node'), 'not loaded')
  fs.mkdirSync(path.join(archive, 'node_modules/koffi/build'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/koffi/package.json'), JSON.stringify({ main: 'index.js' }))
  fs.writeFileSync(path.join(archive, 'node_modules/koffi/index.js'), 'module.exports = "hoisted koffi"')
  fs.writeFileSync(path.join(archive, 'node_modules/koffi/build/koffi.node'), 'ffi binding')
  assert.equal(createRequire(path.join(archive, 'entry.cjs'))('pkg'), 'hoisted koffi')
  const copy = path.join(alias, 'node_modules/pkg/node_modules/koffi/index.js')
  assert.equal(fs.existsSync(copy), true)
  assert.equal(createRequire(path.join(alias, 'entry.cjs'))(copy), 'hoisted koffi')
})
test('cache created after registration through a junction still receives the preload', { skip: process.platform !== 'win32' }, (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'junction-late-cache-'))
  const archive = path.join(root, 'core')
  const real = path.join(root, 'real')
  const alias = path.join(root, 'alias')
  const cache = path.join(alias, 'cache')
  fs.mkdirSync(archive)
  fs.mkdirSync(real)
  fs.symlinkSync(real, alias, 'junction')
  const hook = register(archive, cache)
  t.after(() => {
    hook.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(archive, 'node_modules/pkg'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/package.json'), JSON.stringify({ main: 'index.js' }))
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/index.js'), 'module.exports = "pkg"')
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/binding.node'), 'not loaded')
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/runner.js'), 'process.stdout.write(process.execArgv.join("|"))')
  assert.equal(createRequire(path.join(archive, 'entry.cjs'))('pkg'), 'pkg')
  const realEntry = path.join(real, 'cache', 'node_modules/pkg/runner.js')
  assert.equal(fs.existsSync(realEntry), true)
  const child = childProcess.spawnSync(process.execPath, [realEntry], { encoding: 'utf8' })
  assert.equal(child.status, 0, child.stderr)
  assert.match(child.stdout, /asar-native\.cjs/)
})
test('fresh process reusing a completed cache resolves an aliased hoisted copy', { skip: process.platform !== 'win32' }, (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'junction-reuse-'))
  const archive = path.join(root, 'core')
  const cache = path.join(root, 'cache')
  const alias = path.join(root, 'alias')
  fs.mkdirSync(archive)
  fs.mkdirSync(cache)
  fs.symlinkSync(cache, alias, 'junction')
  const hook = register(archive, alias)
  t.after(() => {
    hook.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(archive, 'node_modules/pkg'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/package.json'), JSON.stringify({ main: 'index.js', dependencies: { koffi: '^3.1.1' } }))
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/index.js'), 'module.exports = require("koffi")')
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/binding.node'), 'not loaded')
  fs.mkdirSync(path.join(archive, 'node_modules/koffi/build'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/koffi/package.json'), JSON.stringify({ main: 'index.js' }))
  fs.writeFileSync(path.join(archive, 'node_modules/koffi/index.js'), 'module.exports = "hoisted koffi"')
  fs.writeFileSync(path.join(archive, 'node_modules/koffi/build/koffi.node'), 'ffi binding')
  assert.equal(createRequire(path.join(archive, 'entry.cjs'))('pkg'), 'hoisted koffi')
  const target = path.join(alias, 'node_modules/pkg/node_modules/koffi/index.js')
  assert.equal(fs.existsSync(target), true)
  const script = 'const register = require(process.env.PROBE_BRIDGE); register(process.env.PROBE_ARCHIVE, process.env.PROBE_CACHE); process.stdout.write(require(process.env.PROBE_TARGET))'
  const child = childProcess.spawnSync(process.execPath, ['-e', script], {
    encoding: 'utf8',
    env: { ...process.env, PROBE_BRIDGE: require.resolve('./asar-native.cjs'), PROBE_ARCHIVE: archive, PROBE_CACHE: alias, PROBE_TARGET: target },
  })
  assert.equal(child.status, 0, child.stderr)
  assert.equal(child.stdout, 'hoisted koffi')
})
test('registration keeps one identity before and after the cache directory appears', { skip: process.platform !== 'win32' }, (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'junction-identity-'))
  const archive = path.join(root, 'core')
  const real = path.join(root, 'real')
  const alias = path.join(root, 'alias')
  const cache = path.join(alias, 'cache')
  fs.mkdirSync(archive)
  fs.mkdirSync(real)
  fs.symlinkSync(real, alias, 'junction')
  const first = register(archive, cache)
  t.after(() => {
    first.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(archive, 'node_modules/pkg'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/package.json'), JSON.stringify({ main: 'index.js' }))
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/index.js'), 'module.exports = "pkg"')
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/binding.node'), 'not loaded')
  assert.equal(createRequire(path.join(archive, 'entry.cjs'))('pkg'), 'pkg')
  assert.equal(fs.existsSync(path.join(real, 'cache')), true)
  assert.equal(register(archive, cache), first)
})
test('registration by real path reuses the earlier literal registration', { skip: process.platform !== 'win32' }, (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'junction-reuse-registration-'))
  const archive = path.join(root, 'core')
  const real = path.join(root, 'real')
  const alias = path.join(root, 'alias')
  const cache = path.join(alias, 'cache')
  fs.mkdirSync(archive)
  fs.mkdirSync(real)
  fs.symlinkSync(real, alias, 'junction')
  const first = register(archive, cache)
  t.after(() => {
    first.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(archive, 'node_modules/pkg'), { recursive: true })
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/package.json'), JSON.stringify({ main: 'index.js' }))
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/index.js'), 'module.exports = "pkg"')
  fs.writeFileSync(path.join(archive, 'node_modules/pkg/binding.node'), 'not loaded')
  assert.equal(createRequire(path.join(archive, 'entry.cjs'))('pkg'), 'pkg')
  const realCache = path.join(real, 'cache')
  assert.equal(fs.existsSync(realCache), true)
  assert.equal(register(archive, realCache), first)
})

test('re-registering after a junction retarget resolves the new target', { skip: process.platform !== 'win32' }, (t) => {
  const root = fs.mkdtempSync(path.join(scratch, 'junction-retarget-'))
  const first = path.join(root, 'first')
  const second = path.join(root, 'second')
  const junction = path.join(root, 'core')
  const cache = path.join(root, 'cache')
  fs.mkdirSync(first)
  fs.mkdirSync(second)
  fs.symlinkSync(first, junction, 'junction')
  const initial = register(junction, path.join(cache, 'one'))
  let retargeted
  t.after(() => {
    retargeted?.deregister()
    initial.deregister()
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(first, 'node_modules/pkg'), { recursive: true })
  fs.writeFileSync(path.join(first, 'node_modules/pkg/package.json'), JSON.stringify({ main: 'index.js' }))
  fs.writeFileSync(path.join(first, 'node_modules/pkg/index.js'), 'module.exports = "one"')
  fs.writeFileSync(path.join(first, 'node_modules/pkg/binding.node'), 'not loaded')
  initial.deregister()
  fs.rmdirSync(junction)
  fs.symlinkSync(second, junction, 'junction')
  fs.mkdirSync(path.join(second, 'node_modules/pkg'), { recursive: true })
  fs.writeFileSync(path.join(second, 'node_modules/pkg/package.json'), JSON.stringify({ main: 'index.js' }))
  fs.writeFileSync(path.join(second, 'node_modules/pkg/index.js'), 'module.exports = "two"')
  fs.writeFileSync(path.join(second, 'node_modules/pkg/binding.node'), 'not loaded')
  const cacheTwo = path.join(cache, 'two')
  retargeted = register(junction, cacheTwo)
  assert.equal(createRequire(path.join(junction, 'entry.cjs'))('pkg'), 'two')
  assert.equal(fs.existsSync(path.join(cacheTwo, 'node_modules/pkg/index.js')), true)
})

const patchedPkgSharp = `'use strict'
let sharp
const errors = []
if (!sharp && Boolean(process.versions.electron) && process.platform === 'linux') {
  try {
    sharp = require("@img/sharp-wasm32/sharp.node")
  } catch (err) {
    errors.push(err)
  }
}
if (!sharp) {
  try {
    sharp = require("@img/sharp-linux-x64/sharp.node")
  } catch (err) {
    errors.push(err)
  }
}
if (!sharp) {
  const error = new Error('Could not load the "sharp" module using the linux-x64 runtime')
  error.errors = errors
  throw error
}
module.exports = sharp
`

function writePkgDirectoryCore(dir, { wasm }) {
  const files = {
    'package.json': JSON.stringify({ name: 'deepseek-harness-pkg', private: true, dependencies: { '@deepseek-ai/dsh': '0.3.0-rc.5' } }),
    'node_modules/@deepseek-ai/dsh/package.json': JSON.stringify({ name: '@deepseek-ai/dsh', version: '0.3.0-rc.5', bin: { dsh: 'lib/bin.js' } }),
    'node_modules/@deepseek-ai/dsh/lib/bin.js': '// dsh cli\n',
    'node_modules/sharp/package.json': JSON.stringify({ name: 'sharp', version: '0.35.5', main: 'dist/sharp.cjs' }),
    'node_modules/sharp/dist/sharp.cjs': patchedPkgSharp,
    'node_modules/@img/sharp-linux-x64/package.json': JSON.stringify({ name: '@img/sharp-linux-x64', version: '0.35.5' }),
    'node_modules/@img/sharp-linux-x64/sharp.node': 'native-trap',
    'node_modules/@emnapi/runtime/package.json': JSON.stringify({ name: '@emnapi/runtime', version: '1.11.3', main: 'index.js' }),
    'node_modules/@emnapi/runtime/index.js': 'module.exports = {}\n',
    'node_modules/tslib/package.json': JSON.stringify({ name: 'tslib', version: '2.8.1', main: 'tslib.js' }),
    'node_modules/tslib/tslib.js': 'module.exports = {}\n',
  }
  if (wasm) {
    files['node_modules/@img/sharp-wasm32/package.json'] = JSON.stringify({
      name: '@img/sharp-wasm32',
      version: '0.35.5',
      main: 'index.cjs',
      exports: { './sharp.node': './index.cjs', './package': './package.json' },
    })
    files['node_modules/@img/sharp-wasm32/index.cjs'] = 'module.exports = { runtime: "wasm", sharpVersion: "0.35.5", vips: "wasm-stub" }\n'
  }
  for (const [file, content] of Object.entries(files)) {
    const full = path.join(dir, ...file.split('/'))
    fs.mkdirSync(path.dirname(full), { recursive: true })
    fs.writeFileSync(full, content)
  }
}

function runPkgDirectoryProbe(t, options) {
  const dir = fs.mkdtempSync(path.join(scratch, 'pkg-core-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  writePkgDirectoryCore(dir, options)
  const result = childProcess.spawnSync(process.execPath, [path.join(__dirname, 'pkg-directory-core.probe.cjs'), dir], { encoding: 'utf8', timeout: 30000 })
  assert.equal(result.status, 0, `probe failed: ${result.stderr}`)
  return { output: JSON.parse(result.stdout), stderr: result.stderr }
}

test('Electron Linux loads a pkg directory core from wasm without touching native sharp', (t) => {
  const { output, stderr } = runPkgDirectoryProbe(t, { wasm: true })
  assert.equal(output.runtime, 'wasm')
  assert.equal(output.sharpVersion, '0.35.5')
  assert.equal(output.loadError, null)
  assert.equal(output.refusedNativeCode, 'ERR_DSH_SHARP_ELECTRON_LINUX')
  assert.deepEqual(output.dlopens, [])
  assert.ok(output.loaded.some(file => file.includes('/@img/sharp-wasm32/index.cjs')), `未加载 wasm: ${output.loaded.join(', ')}`)
  assert.ok(output.loaded.every(file => !file.includes('/@img/sharp-linux-x64/sharp.node')), '原生 sharp 不应进入模块缓存')
  assert.match(stderr, /\[asar-native\] refusing @img\/sharp-linux-x64/)
})

test('a raw npm-installed directory core fails under the Electron Linux sharp guard', (t) => {
  const { output, stderr } = runPkgDirectoryProbe(t, { wasm: false })
  assert.equal(output.runtime, null)
  assert.match(output.loadError?.message ?? '', /Could not load the "sharp" module using the linux-x64 runtime/)
  assert.ok(output.loadError?.codes.includes('ERR_DSH_SHARP_ELECTRON_LINUX'), `缺少 guard 拒绝原因: ${JSON.stringify(output.loadError)}`)
  assert.deepEqual(output.dlopens, [])
  assert.match(stderr, /\[asar-native\] refusing @img\/sharp-linux-x64/)
})
