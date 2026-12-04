import { fileURLToPath } from 'node:url'
import { readManifest } from '../../scripts/bundle-metadata.mjs'
import { defineDshConfig } from '../builtin-plugin-config/src/index.ts'

export default async function () {
  const dshEngine = (readManifest(fileURLToPath(new URL('../../', import.meta.url))).engines as { dsh: { minimum: string } }).dsh
  return defineDshConfig({
    server: {
      define: {
        __REMOTE_DSH_MINIMUM__: JSON.stringify(dshEngine.minimum),
      },
    },
  })
}
