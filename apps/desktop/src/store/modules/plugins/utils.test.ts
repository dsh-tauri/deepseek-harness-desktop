import type { DshPlugin } from '@/types'
import { describe, expect, it } from 'vitest'
import { enrichInstalled } from './utils'

describe('plugin store mapping', () => {
  it('keeps the backend camelCase repoUrl field', () => {
    const raw: DshPlugin = {
      id: 'dsh-demo',
      path: 'C:\\Users\\me\\.dsh\\profiles\\desktop\\node_modules\\dsh-demo',
      name: 'dsh-demo',
      version: '1.0.0',
      description: '',
      repoUrl: 'https://github.com/acme/dsh-demo',
      bundled: false,
      disabled: false,
      recommended: false,
      fix: false,
      internal: false,
      updateAvailable: false,
    }
    expect(enrichInstalled([raw])[0]?.repoUrl).toBe('https://github.com/acme/dsh-demo')
    expect(enrichInstalled([raw])[0]?.path).toBe(raw.path)
  })
})
