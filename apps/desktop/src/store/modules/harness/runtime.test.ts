import { describe, expect, it } from 'vitest'
import { runtimeExitMessageKey, shouldAcceptRuntimeExit } from './runtime'

function acceptance(overrides: Partial<Parameters<typeof shouldAcceptRuntimeExit>[0]> = {}) {
  return {
    serviceHealthy: false,
    serviceRunning: false,
    launching: false,
    readinessCommitPending: false,
    busyAction: null,
    observedToken: 1,
    currentToken: 1,
    notOwned: true,
    ...overrides,
  }
}

describe('shouldAcceptRuntimeExit', () => {
  it('accepts exit events from a healthy running service', () => {
    expect(shouldAcceptRuntimeExit(acceptance({ serviceHealthy: true, serviceRunning: true }))).toBe(true)
  })

  it('accepts exit events while the launch invoke is still in flight', () => {
    expect(shouldAcceptRuntimeExit(acceptance({ launching: true }))).toBe(true)
  })

  it('accepts exit events after launch returned but before readiness is committed', () => {
    expect(shouldAcceptRuntimeExit(acceptance({ serviceRunning: true }))).toBe(true)
  })

  it('accepts exit events while readiness commit is pending', () => {
    expect(shouldAcceptRuntimeExit(acceptance({ serviceRunning: true, readinessCommitPending: true }))).toBe(true)
  })

  it('rejects exit events before any launch or while shutting down', () => {
    expect(shouldAcceptRuntimeExit(acceptance())).toBe(false)
    expect(shouldAcceptRuntimeExit(acceptance({ serviceHealthy: true, serviceRunning: true, busyAction: 'shutdown' }))).toBe(false)
  })

  it('rejects exit events from a stale boot generation or when ownership is retained', () => {
    expect(shouldAcceptRuntimeExit(acceptance({ serviceRunning: true, observedToken: 1, currentToken: 2 }))).toBe(false)
    expect(shouldAcceptRuntimeExit(acceptance({ serviceHealthy: true, serviceRunning: true, notOwned: false }))).toBe(false)
  })
})

describe('runtimeExitMessageKey', () => {
  it('distinguishes known exit codes, unknown exits and Windows native crashes', () => {
    expect(runtimeExitMessageKey(0)).toBe('errors.process_exited_with_code')
    expect(runtimeExitMessageKey(1)).toBe('errors.process_exited_with_code')
    expect(runtimeExitMessageKey(null)).toBe('errors.process_exited_without_code')
    expect(runtimeExitMessageKey(-1073741819)).toBe('errors.process_exited_native_crash')
  })
})
