// @vitest-environment jsdom
import { expect, it } from 'vitest'
import globalStyle, { EXTERNAL_LINK_MENU_ICON_SELECTOR } from './global.cssr'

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

function menuRow(label: string, hasIcon: boolean, hash: string): string {
  return `<div class="${hash}_itemWrap"><button type="button" role="menuitem" class="${hash}_item"><span aria-hidden="true" class="${hash}_itemIcon">${hasIcon ? '<svg></svg>' : ''}</span><span class="${hash}_itemLabel">${label}</span></button></div>`
}

function contextMenu(rows: readonly (readonly [label: string, hasIcon: boolean])[], hash: string): string {
  return `<div role="menu" data-context-menu="" class="${hash}_list"><div class="${hash}_viewport" role="presentation">${rows.map(([label, hasIcon]) => menuRow(label, hasIcon, hash)).join('')}</div></div>`
}

it('链接右键菜单只为夹在两个带图标项之间的外部浏览器项补齐图标', () => {
  const fixture = document.createElement('div')
  const style = document.createElement('style')
  style.textContent = globalStyle.render()
  document.head.append(style)
  fixture.innerHTML = [
    contextMenu([['在侧边栏打开', true], ['外部浏览器打开', false], ['复制链接地址', true]], 'a1'),
    contextMenu([['关闭标签页', true], ['关闭其他标签页', false], ['关闭右侧标签页', false]], 'b2'),
    contextMenu([['复制 Markdown', true], ['下载', true]], 'c3'),
  ].join('')
  document.body.append(fixture)
  try {
    const matched = [...fixture.querySelectorAll(EXTERNAL_LINK_MENU_ICON_SELECTOR)]
    expect(matched).toHaveLength(1)
    expect(matched[0]?.closest('button')?.textContent).toBe('外部浏览器打开')
    const rule = [...style.sheet!.cssRules].find((item): item is CSSStyleRule =>
      'selectorText' in item && item.selectorText === `${EXTERNAL_LINK_MENU_ICON_SELECTOR}::before`)
    expect(rule?.style.getPropertyValue('mask-image')).toContain('data:image/svg+xml')
    expect(rule?.style.getPropertyValue('width')).toBe('14px')
  }
  finally {
    style.remove()
    fixture.remove()
  }
})
