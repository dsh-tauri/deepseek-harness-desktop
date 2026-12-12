// @vitest-environment jsdom
import { expect, it } from 'vitest'
import globalStyle from './global.cssr'

it.each([['模型', 'div'], ['Agent 预设', 'section'], ['第三方插件', 'main']])('桌面设置解除%s页面宽度限制但保留嵌套插槽宽度', (_, tag) => {
  const fixture = document.createElement('div')
  fixture.innerHTML = `
    <style>.page { width: 720px; max-width: 720px } .field { max-width: 240px } ${globalStyle.render()}</style>
    <div data-slot-sidebar="dsh-tauri-ui">
      <div data-slot="settings.section" style="display:contents">
        <div data-slot-item style="display:contents">
          <${tag} class="page">
            <div data-slot="settings.general.group" style="display:contents">
              <div data-slot-item style="display:contents"><div class="field"></div></div>
            </div>
          </${tag}>
        </div>
      </div>
    </div>`
  document.body.append(fixture)
  try {
    const page = fixture.querySelector('.page')!
    expect(getComputedStyle(page).width).toBe('100%')
    expect(getComputedStyle(page).boxSizing).toBe('border-box')
    expect(getComputedStyle(page).maxWidth).toBe('none')
    expect(getComputedStyle(page.querySelector('.field')!).maxWidth).toBe('240px')
    page.closest('[data-slot-sidebar]')!.removeAttribute('data-slot-sidebar')
    expect(getComputedStyle(page).width).toBe('720px')
    expect(getComputedStyle(page).maxWidth).toBe('720px')
  }
  finally {
    fixture.remove()
  }
})
