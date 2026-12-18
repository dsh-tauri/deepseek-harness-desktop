import type { IconComponent } from './loadable'
import { ArrowUturnCcwLeft, Comments, Cpu, Cubes3Overlap, FaceRobot, FileText, Gear, Ghost, Globe, Layers, LayoutSideContentLeft, ShoppingCart, Sparkles } from '@gravity-ui/icons'

/** 预设插件标识 → 图标；清单新增预设时回落通用图标，不因缺映射而空白 */
export const PLUGIN_ICONS: Record<string, IconComponent | undefined> = {
  'dshmarket': ShoppingCart,
  'dsh-better-sidebar': LayoutSideContentLeft,
  'ds-bot': FaceRobot,
  'ds-harness-remote': Globe,
  'dsh-rewind-plugin': ArrowUturnCcwLeft,
  'billion-context': Cubes3Overlap,
  'dsh-office-kit': FileText,
  'dsh-niub': Gear,
  'dsh-third-kernel': Cpu,
  'dsh-pet-lite': Ghost,
  '@xmanrui/dsh-im': Comments,
  '@changfenhuang/dsh-genui': Sparkles,
  'dsh-context': Layers,
}
