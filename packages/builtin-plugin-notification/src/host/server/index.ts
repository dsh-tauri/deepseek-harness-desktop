import type { HostContext } from 'dsh-tauri'
import { defineWebServer } from 'dsh-h3'
import { createGuard } from 'dsh-tauri'
import turnEnd from './routes/turn-end.get'

export function server(ctx: HostContext) {
  return defineWebServer((app) => {
    app.use(createGuard(ctx))
    app.get('/api/tauri/notification/turn-end', turnEnd)
  })(ctx)
}
