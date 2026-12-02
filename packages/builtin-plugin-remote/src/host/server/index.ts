import { defineWebServer } from 'dsh-h3'
import { guard } from 'dsh-tauri'
import { remoteSourceGuard } from './panel.utils'
import accessGet from './routes/access.get'
import accessPost from './routes/access.post'
import accessTunnelDelete from './routes/access.tunnel.delete'
import accessTunnelPost from './routes/access.tunnel.post'
import coreCurrentGet from './routes/core.current.get'
import coreInstallPost from './routes/core.install.post'
import coreInstanceGet from './routes/core.instance.get'
import coreProfilesGet from './routes/core.profiles.get'
import coreSwitchPost from './routes/core.switch.post'
import coreTasksEventsGet from './routes/core.tasks.events.get'
import coreVersionsGet from './routes/core.versions.get'
import machinesConnect from './routes/machines.connect.post'
import machinesDelete from './routes/machines.delete'
import machinesDisconnect from './routes/machines.disconnect.post'
import machinesEvents from './routes/machines.events.get'
import machinesGet from './routes/machines.get'
import machinesInstall from './routes/machines.install.post'
import machinesPost from './routes/machines.post'
import machinesRestart from './routes/machines.restart.post'
import machinesTest from './routes/machines.test.post'
import sessionRole from './routes/session.role.get'
import settingsGet from './routes/settings.get'
import settingsPost from './routes/settings.post'
import syncApply from './routes/sync.apply.post'
import syncPreview from './routes/sync.preview.get'

export const server = defineWebServer((app) => {
  app.use(guard)
  app.use(remoteSourceGuard)
  app.get('/api/tauri/remote/settings', settingsGet)
  app.post('/api/tauri/remote/settings', settingsPost)
  app.get('/api/tauri/remote/session/role', sessionRole)
  app.get('/api/tauri/remote/machines', machinesGet)
  app.post('/api/tauri/remote/machines', machinesPost)
  app.delete('/api/tauri/remote/machines', machinesDelete)
  app.post('/api/tauri/remote/machines/test', machinesTest)
  app.post('/api/tauri/remote/machines/connect', machinesConnect)
  app.post('/api/tauri/remote/machines/disconnect', machinesDisconnect)
  app.post('/api/tauri/remote/machines/install', machinesInstall)
  app.post('/api/tauri/remote/machines/restart', machinesRestart)
  app.get('/api/tauri/remote/machines/events', machinesEvents)
  app.get('/api/tauri/remote/core/current', coreCurrentGet)
  app.get('/api/tauri/remote/core/instance', coreInstanceGet)
  app.get('/api/tauri/remote/core/profiles', coreProfilesGet)
  app.get('/api/tauri/remote/core/versions', coreVersionsGet)
  app.post('/api/tauri/remote/core/install', coreInstallPost)
  app.post('/api/tauri/remote/core/switch', coreSwitchPost)
  app.get('/api/tauri/remote/core/tasks/events', coreTasksEventsGet)
  app.get('/api/tauri/remote/sync/preview', syncPreview)
  app.post('/api/tauri/remote/sync/apply', syncApply)
  app.get('/api/tauri/remote/access', accessGet)
  app.post('/api/tauri/remote/access', accessPost)
  app.post('/api/tauri/remote/access/tunnel', accessTunnelPost)
  app.delete('/api/tauri/remote/access/tunnel', accessTunnelDelete)
})
