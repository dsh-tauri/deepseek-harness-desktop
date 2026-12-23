import { OverlaysProvider, useOverlay } from '@overlastic/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { mockIPC } from '@tauri-apps/api/mocks'
import i18n from 'i18next'
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import { initReactI18next } from 'react-i18next'
import messages from './src/i18n/locales/zh-CN.json'
import { TaskManagerDialog } from './src/ui/dialog/task-manager'
import './src/styles/main.css'

const rows = [
  [10, null, 'desktop', 'desktop', 100],
  [20, 10, 'harness', 'harness', 200],
  [30, 20, 'worker', 'child', 50],
  [40, 20, 'helper', 'child', 300],
]
window.calls = []
mockIPC((command) => {
  window.calls.push(command)
  if (command !== 'get_task_manager_processes')
    throw new Error(`意外 IPC: ${command}`)
  return rows.map(([pid, parent_pid, name, kind, mb]) => ({
    pid,
    parent_pid,
    name,
    kind,
    cpu_percent: 1,
    memory_bytes: mb * 1048576,
    run_time: 180,
    start_time: 100,
    can_end: kind === 'child',
  }))
})

export function Launcher() {
  const open = useOverlay(TaskManagerDialog)
  const [launched, setLaunched] = useState(false)
  function launch() {
    setLaunched(true)
    open().catch(console.error)
  }
  return <button hidden={launched} data-testid="preview-open" onClick={launch}>Open</button>
}

await i18n.use(initReactI18next).init({
  lng: 'zh-CN',
  keySeparator: false,
  resources: { 'zh-CN': { translation: messages } },
})
createRoot(document.getElementById('root')).render(
  <QueryClientProvider client={new QueryClient()}>
    <OverlaysProvider><Launcher /></OverlaysProvider>
  </QueryClientProvider>,
)
