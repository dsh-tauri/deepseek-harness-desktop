import type { Context } from '@deepseek-ai/cordis'
import type { GuardHost } from 'dsh-tauri'
import { defineWebServer } from 'dsh-h3'
import { createGuard } from 'dsh-tauri'
import openConfig from './routes/config.open.post'
import endpointModels from './routes/endpoint.models.get'
import presets from './routes/presets.get'

export function server(ctx: Context) {
  return defineWebServer((app) => {
    app.use(createGuard(ctx as unknown as GuardHost))
    app.post('/api/tauri/model/config/open', openConfig)
    app.get('/api/tauri/model/endpoint/models', endpointModels)
    app.get('/api/tauri/model/presets', presets)
  })(ctx as unknown as Context)
}
