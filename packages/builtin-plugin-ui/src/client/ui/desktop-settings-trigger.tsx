import type { ReactElement } from 'react'
import { emit } from 'dsh-tauri/client'
import { useState } from 'react'
import { Button } from '../components/button'
import { Gear } from '../components/icons'
import { locale } from '../locales'

export function DesktopSettingsTrigger({ wide }: { wide: boolean }): ReactElement {
  locale.useLocale()
  const [failed, setFailed] = useState(false)
  const label = locale.text('desktopSettingsAndPlugins')

  function openPlugins(): void {
    setFailed(false)
    emit('dsh://desktop-settings:open', { tab: 'plugins' }).catch(() => setFailed(true))
  }

  return (
    <>
      <Button
        aria-label={label}
        aria-haspopup="dialog"
        title={label}
        className={wide ? 'w-full justify-start! px-[12px]! my-[4px]' : 'w-[36px] p-0! my-[4px]'}
        icon={<Gear width={16} height={16} />}
        onClick={openPlugins}
      >
        {wide && label}
      </Button>
      {failed && <span className="text-[12px] text-error" role="alert">{locale.text('openDesktopSettingsFailed')}</span>}
    </>
  )
}
