import { PLUGIN_ID } from '../../shared/constants'
import { CssRender } from '../modules/css-render'
import { reportPluginError } from '../utils/error'
import { defineRegister } from './index'

const COLLAPSE_SIDEBAR_SELECTOR = 'button[aria-label="收起侧边栏"],button[aria-label="Collapse sidebar"]'

const SIDEBAR_TOGGLE_SELECTOR = '[data-sidebar-toggle="true"]'

// 壳层导航栏已经占住左上角：官方的侧栏开关与 brand 行留在那里会和壳层控件叠在一起。
const SIDEBAR_LEFT_TOP_SELECTOR = '[class*="hHd-Xa_toggle"],[class*="hHd-Xa_brand"]'

// 侧栏收起后内容区贴到左边缘，官方保留的左上圆角会在窗口直角里露出一道弧。
const CENTER_COL_COLLAPSED_SELECTOR = '[data-sidebar-collapsed] [class*="pI_x6G_centerCol"]'

const SIDEBAR_TWEAKS_STYLE_ID = 'dsh-tauri:sidebar-tweaks'
const DARWIN_PLATFORM = 'darwin'

export const sidebarTweaksFeature = defineRegister((controller) => {
  if (document.documentElement.dataset.platform === DARWIN_PLATFORM)
    return
  try {
    const { c } = CssRender()
    const style = c([
      c(COLLAPSE_SIDEBAR_SELECTOR, { display: 'none !important' }),
      c(SIDEBAR_TOGGLE_SELECTOR, { display: 'none !important' }),
      c(SIDEBAR_LEFT_TOP_SELECTOR, { display: 'none !important' }),
      c(CENTER_COL_COLLAPSED_SELECTOR, { borderRadius: '0 !important' }),
    ])
    style.mount({ id: SIDEBAR_TWEAKS_STYLE_ID, head: true }).setAttribute('data-plugin', PLUGIN_ID)
    controller.add(() => style.unmount({ id: SIDEBAR_TWEAKS_STYLE_ID }))
  }
  catch (error) {
    reportPluginError(error)
  }
})
