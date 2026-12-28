'use strict'

const path = require('node:path')

const coreDir = path.resolve(process.argv[2])
delete process.env.DSH_CORE_ARCHIVE
delete process.env.DSH_CORE_NATIVE_CACHE

Object.defineProperty(process, 'platform', { value: 'linux', configurable: true })
Object.defineProperty(process.versions, 'electron', { value: '44.7.0', configurable: true })

const dlopens = []
process.dlopen = (module, filename) => {
  dlopens.push(String(filename))
  throw new Error('native addon must not be loaded')
}

require(path.join(__dirname, 'asar-native.cjs'))

const { createRequire } = require('node:module')
const req = createRequire(path.join(coreDir, 'package.json'))

let sharp = null
let loadError = null
try {
  sharp = req('sharp')
}
catch (error) {
  const errors = Array.isArray(error.errors) ? error.errors : [error]
  loadError = {
    message: error.message,
    codes: errors.map(item => item?.code ?? null),
  }
}

let refusedNativeCode = null
try {
  req('@img/sharp-linux-x64/sharp.node')
}
catch (error) {
  refusedNativeCode = error.code ?? null
}

process.stdout.write(`${JSON.stringify({
  runtime: sharp?.runtime ?? null,
  sharpVersion: sharp?.sharpVersion ?? null,
  loadError,
  refusedNativeCode,
  dlopens,
  loaded: Object.keys(req.cache).map(file => file.replaceAll('\\', '/')),
})}\n`)
