/*
 * @title index
 * @swagger 2.0
 * @version 0.0.0
 */

import type { FetchOptions } from 'dsh-ti/client'
import type * as Types from './index.type'
import { ofetch } from 'dsh-ti/client'

/** @method post */
export function postPathOpen(body: Types.PostApiTauriUiPathOpenBody, options?: FetchOptions) {
  return ofetch<Types.PostApiTauriUiPathOpenResponse>('/api/tauri/ui/path/open', { method: 'post', body, ...options })
}
