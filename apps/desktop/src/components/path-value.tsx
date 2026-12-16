import type { PathValueProps as SharedPathValueProps } from '../../../../packages/builtin-plugin-ui/src/client/components/path-value'
import { writeClipboardText } from '@/utils/clipboard'
import { PathValue as SharedPathValue } from '../../../../packages/builtin-plugin-ui/src/client/components/path-value'

export type PathValueProps = Omit<SharedPathValueProps, 'onCopy'>

export function PathValue(props: PathValueProps) {
  return <SharedPathValue {...props} onCopy={path => writeClipboardText(path)} />
}
