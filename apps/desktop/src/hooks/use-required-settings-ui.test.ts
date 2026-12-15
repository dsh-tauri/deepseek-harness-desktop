// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest'
import { isRequiredSettingsUiMissing, readSettingsUiState } from './use-required-settings-ui'

afterEach(() => {
  document.body.innerHTML = ''
})

describe('required settings UI detection', () => {
  it('treats an empty or fallback-only sidebar settings seat as missing', () => {
    document.body.innerHTML = `
      <div class="_frame"><div></div></div>
      <div data-slot="sidebar">
        <div data-slot="sidebar.settings" data-plugin="dsh-tauri-ui"><button>fallback</button></div>
      </div>`
    expect(readSettingsUiState()).toBe('fallback-only')
    expect(isRequiredSettingsUiMissing(readSettingsUiState())).toBe(true)

    document.body.innerHTML = `
      <div class="_frame"><div></div></div>
      <div data-slot="sidebar"><div data-slot="sidebar.settings"></div></div>`
    expect(readSettingsUiState()).toBe('missing')
    expect(isRequiredSettingsUiMissing(readSettingsUiState())).toBe(true)
  })

  it('treats an official settings occupant as ready', () => {
    document.body.innerHTML = `
      <div class="_frame"><div></div></div>
      <div data-slot="sidebar">
        <div data-slot="sidebar.settings" data-plugin="@deepseek-ai/dsh-client-ui-settings-general">
          <div class="settingsArea"><div class="triggerRow"><button>settings</button></div></div>
        </div>
      </div>`
    expect(readSettingsUiState()).toBe('ready')
    expect(isRequiredSettingsUiMissing(readSettingsUiState())).toBe(false)
  })

  it('does not guess while the DSH frame or sidebar has not rendered', () => {
    document.body.innerHTML = '<div class="_frame"></div>'
    expect(readSettingsUiState()).toBe('unknown')
    document.body.innerHTML = '<div class="_frame"><div></div></div>'
    expect(readSettingsUiState()).toBe('unknown')
    expect(isRequiredSettingsUiMissing(readSettingsUiState())).toBe(false)
  })
})
