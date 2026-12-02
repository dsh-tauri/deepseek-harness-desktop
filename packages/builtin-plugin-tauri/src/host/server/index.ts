import type { HostContext } from '../types'
import { defineWebServer } from 'dsh-h3'
import { ARCHIVE_STREAM_PATH } from '../../shared/constants'
import { createGuard } from '../service/request'
import archiveEvents from './routes/archive.events.get'

export function server(ctx: HostContext) {
  return defineWebServer((app) => {
    app.use(createGuard(ctx.connection))
    app.get(ARCHIVE_STREAM_PATH, archiveEvents)
  })(ctx)
}
