import type { HostContext } from '../types'
import { defineWebServer } from 'dsh-h3'
import { createGuard } from 'dsh-tauri'
import openPath from './routes/path.open.post'

export function server(ctx: HostContext) {
  return defineWebServer((app) => {
    app.use(createGuard(ctx))
    app.post('/api/tauri/ui/path/open', openPath)
  })(ctx)
}
