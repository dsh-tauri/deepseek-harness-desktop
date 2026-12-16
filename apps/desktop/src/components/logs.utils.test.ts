import { describe, expect, it } from 'vitest'
import { containsPortInUseError, formatLogLine, pickErrorLines } from './logs.utils'

describe('formatLogLine', () => {
  it('从真实 release tag 提取核心版本并去掉构建号', () => {
    expect(formatLogLine('Download https://github.com/dsh-tauri/deepseek-harness-pkg/releases/download/dsh-0.3.0-rc.2-49422904863/deepseek-harness-pkg-windows.asar.zip')).toBe('Download 0.3.0-rc.2 Core')
    expect(formatLogLine('Download https://gh-proxy.com/https://github.com/dsh-tauri/deepseek-harness-pkg/releases/download/dsh-0.4.1-beta.3-998877/deepseek-harness-pkg-macos-arm64.asar.zip')).toBe('Download 0.4.1-beta.3 Core')
    expect(formatLogLine('Download https://github.com/dsh-tauri/deepseek-harness-pkg/releases/download/dsh-0.3.0-123456/deepseek-harness-pkg-linux.zip')).toBe('Download 0.3.0 Core')
  })

  it('为 npm、pnpm 和 Git 下载提供简洁名称', () => {
    expect(formatLogLine('Download https://registry.npmjs.org/npm/-/npm-10.9.4.tgz')).toBe('Download npm 10.9.4')
    expect(formatLogLine('Download https://registry.npmmirror.com/npm/-/npm-10.9.4.tgz')).toBe('Download npm 10.9.4')
    expect(formatLogLine('Download https://registry.npmmirror.com/pnpm/-/pnpm-11.7.0.tgz')).toBe('Download pnpm 11.7.0')
    expect(formatLogLine('Download https://github.com/git-for-windows/git/releases/download/v2.53.0.windows.2/MinGit-2.53.0.2-64-bit.zip')).toBe('Download Git 2.53.0.2')
  })

  it('保留失败、解压、普通日志与未知下载地址的信息', () => {
    expect(formatLogLine('Download attempt 1/5 failed: timeout')).toBe('Download attempt 1/5 failed: timeout')
    expect(formatLogLine('Download completed, 1200 bytes total')).toBe('Download completed, 1200 bytes total')
    expect(formatLogLine('Downloaded 93.3 MB / 175.3 MB')).toBe('Downloaded 93.3 MB / 175.3 MB')
    expect(formatLogLine('Extract harness')).toBe('Extract harness')
    expect(formatLogLine('Download https://example.com/file.zip')).toBe('Download https://example.com/file.zip')
    expect(formatLogLine('Download 0.3.0-rc.2 Core')).toBe('Download 0.3.0-rc.2 Core')
  })

  it('切换源行保留原有说明并继续剥离发行版 URL 前缀', () => {
    expect(formatLogLine('Switch to fallback download source: https://github.com/dsh-tauri/deepseek-harness-pkg/releases/download/dsh-0.3.0-rc.2-49422904863/deepseek-harness-pkg-windows.asar.zip'))
      .toBe('Switch to fallback download source: dsh-0.3.0-rc.2-49422904863/deepseek-harness-pkg-windows.asar.zip')
  })
})

describe('containsPortInUseError', () => {
  it('命中 dsh 端口冲突的真实日志形态', () => {
    const lines = [
      'WARN dsh: dsh: startup failed: 1 required plugin did not activate',
      '  webserver (required)',
      '    Error: listen EADDRINUSE: address already in use 127.0.0.1:3080',
    ]
    expect(containsPortInUseError(lines)).toBe(true)
  })

  it('只有 EADDRINUSE 而无 address already in use 不算端口冲突', () => {
    expect(containsPortInUseError(['some other EADDRINUSE context'])).toBe(false)
  })

  it('其它崩溃不误判为端口冲突', () => {
    const lines = [
      'FATAL ERROR: Reached heap limit Allocation failed',
      'JavaScript heap out of memory',
    ]
    expect(containsPortInUseError(lines)).toBe(false)
  })

  it('空日志不命中', () => {
    expect(containsPortInUseError([])).toBe(false)
  })
})
describe('pickErrorLines', () => {
  it('保留 pending (waiting for service:) 行，即使错误行已占满预算', () => {
    const lines = [
      'ERROR dsh: startup failed',
      'ERROR dsh: 1 required plugin did not activate',
      'ERROR dsh: retry attempt 1 failed',
      'ERROR dsh: retry attempt 2 failed',
      'ERROR dsh: retry attempt 3 failed',
      'ERROR dsh: retry attempt 4 failed',
      'ERROR dsh: retry attempt 5 failed',
      'ERROR dsh: retry attempt 6 failed',
      'dsh-tauri-rightclick: pending (waiting for service: remote.session)',
    ]

    expect(pickErrorLines(lines)).toContain('dsh-tauri-rightclick: pending (waiting for service: remote.session)')
  })

  it('保留多服务等待与 mcp-client(<server>) 卡点行', () => {
    const lines = [
      'FATAL ERROR: Reached heap limit Allocation failed',
      '@scope/dsh-plugin-x: pending (waiting for services: uiRenderer, remote.session)',
      'mcp-client(github): server listed tool "search" more than once — invalid tool list',
    ]

    expect(pickErrorLines(lines)).toEqual([
      'FATAL ERROR: Reached heap limit Allocation failed',
      '@scope/dsh-plugin-x: pending (waiting for services: uiRenderer, remote.session)',
      'mcp-client(github): server listed tool "search" more than once — invalid tool list',
    ])
  })

  it('不把普通 pending / 裸 mcp-client 文本误当卡点行', () => {
    const lines = [
      'some package: pending without parentheses',
      'dsh-tauri-rightclick: pending (waiting for nothing)',
      'mcp-client: not a server label',
      'ERROR dsh: startup failed',
    ]

    expect(pickErrorLines(lines)).toEqual(['ERROR dsh: startup failed'])
  })

  it('结果总数封顶 8 行，卡点行优先于普通错误行占用预算', () => {
    const lines = [
      ...Array.from({ length: 8 }, (_, index) => `ERROR dsh: failure ${index}`),
      'a: pending (waiting for service: x)',
      'mcp-client(s): connection stalled',
    ]

    const picked = pickErrorLines(lines)

    expect(picked).toHaveLength(8)
    expect(picked).toEqual(expect.arrayContaining([
      'a: pending (waiting for service: x)',
      'mcp-client(s): connection stalled',
    ]))
  })

  it('保留被早期可恢复警告淹没的启动错误', () => {
    const warnings = Array.from({ length: 8 }, (_, index) => `WARN failed to refresh optional entry ${index}`)
    const terminal = 'ERROR cannot bind the main HTTP server: permission denied'
    expect(pickErrorLines([...warnings, terminal])).toEqual([...warnings.slice(1), terminal])
  })

  it('后续清理警告不会挤掉启动错误或服务卡点', () => {
    const terminal = 'ERROR cannot bind the main HTTP server: permission denied'
    const stall = 'mcp-client(local): connection stalled'
    const cleanup = Array.from({ length: 8 }, (_, index) => `WARN failed to clean up entry ${index}`)
    expect(pickErrorLines([terminal, stall, ...cleanup])).toEqual([terminal, ...cleanup.slice(-6), stall])
  })

  it('八条致命报告占满预算时不插入普通错误或卡点', () => {
    const reports = Array.from({ length: 9 }, (_, index) => `ERROR HARNESS_FATAL_REPORT: report ${index}`)
    const terminal = 'ERROR cannot bind the main HTTP server: permission denied'
    const stall = 'mcp-client(local): connection stalled'
    expect(pickErrorLines([...reports, terminal, stall])).toEqual(reports.slice(-8))
  })

  it('没有可定位证据时退回最后 8 行', () => {
    const lines = Array.from({ length: 10 }, (_, index) => `INFO line ${index}`)

    expect(pickErrorLines(lines)).toEqual(lines.slice(-8))
  })
})
