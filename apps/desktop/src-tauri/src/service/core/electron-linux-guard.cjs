'use strict'

const { registerHooks } = require('node:module')
const process = require('node:process')

const SHARP_PREBUILT = /@img[\\/](sharp-(?:libvips-)?linux[^\\/]*)/

function sharpPrebuiltName(specifier) {
  if (typeof specifier !== 'string')
    return null
  const match = SHARP_PREBUILT.exec(specifier)
  return match ? `@img/${match[1]}` : null
}

const refused = new Set()

function guardElectronLinuxSharp() {
  if (process.platform !== 'linux' || process.versions.electron === undefined)
    return
  registerHooks({
    resolve(specifier, context, nextResolve) {
      const name = sharpPrebuiltName(specifier)
      if (name) {
        if (!refused.has(name)) {
          refused.add(name)
          console.error(`[electron-linux-guard] refusing ${name}: Electron's bundled glibc conflicts with sharp's prebuilt Linux binaries and terminates the Harness process, so image decoders stay unavailable (issues #1490, #1641)`)
        }
        throw Object.assign(
          new Error(`${name} is disabled under Electron on Linux: its prebuilt binaries conflict with Electron's bundled glibc and terminate the Harness process (issues #1490, #1641)`),
          { code: 'ERR_DSH_SHARP_ELECTRON_LINUX' },
        )
      }
      return nextResolve(specifier, context)
    },
  })
}

guardElectronLinuxSharp()
