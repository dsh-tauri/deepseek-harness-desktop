import { describe, expect, it } from 'vitest'
import { rankByName } from './rank-by-name'

const items = [
  { name: 'beta' },
  { name: 'alpha' },
  { name: 'alphabet' },
  { name: 'my-alpha', label: '希腊字母' },
] as const

describe('rankByName', () => {
  it('returns the source list for an empty query', () => {
    expect(rankByName(items, '')).toBe(items)
  })

  it('keeps matching candidates and ranks prefix hits first', () => {
    expect(rankByName(items, 'ALP').map(item => item.name)).toEqual(['alpha', 'alphabet', 'my-alpha'])
  })

  it('matches an optional display label as a second key', () => {
    expect(rankByName(items, '希').map(item => item.name)).toEqual(['my-alpha'])
  })

  it('drops candidates that are not an ordered subsequence', () => {
    expect(rankByName(items, 'zz')).toEqual([])
    expect(rankByName([{ name: 'beta' }], 'bt').map(item => item.name)).toEqual(['beta'])
  })

  it('keeps source order when prefix and score tie', () => {
    expect(rankByName([{ name: 'aa' }, { name: 'ab' }], 'a').map(item => item.name)).toEqual(['aa', 'ab'])
  })
})
