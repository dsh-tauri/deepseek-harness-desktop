/// <reference types="vite/client" />

/**
 * `<webview>` 标签（tauri-plugin-cef-webview 的 Electron 兼容元素）。
 *
 * dev 形态下壳层页用它在页面里承载 DSH，从而保留 Vite dev 的 HMR：壳层本身是普通
 * 组件树、由 Vite 直接提供模块热更新；DSH 在独立 webview 里单独加载，不受壳层 HMR 影响。
 * React 19 的内置类型不含该元素，这里补最小声明；能力矩阵由插件在文档开始前注入并冻结。
 */
/** `<webview>` 的能力矩阵；插件在文档开始前注入并冻结，不会逐次重探。 */
interface WebviewCapability {
  status: 'supported' | 'degraded' | 'unsupported'
  source: 'platform' | 'runtime' | 'build' | 'config'
  detail: string
}

interface WebviewCapabilities {
  detected: boolean
  error?: string
  runtime: { name: string, module: string, pluginVersion: string } & WebviewCapability
  platform: { os: string, arch: string } & WebviewCapability
  renderer: { mode: 'native-child' | 'offscreen' | 'unsupported' } & WebviewCapability
  features: Record<
    'multipleWindows' | 'popups' | 'zoom' | 'visualZoom' | 'devtools' | 'scripts'
    | 'preload' | 'downloads' | 'storagePartition' | 'printing' | 'pdf' | 'capture'
    | 'findInPage' | 'input' | 'ipc' | 'crashReporting',
    WebviewCapability
  >
}

interface WebviewElement extends HTMLElement {
  readonly label: string
  readonly ready: Promise<WebviewElement>
  readonly capabilities: WebviewCapabilities | null
  detect: () => Promise<WebviewCapabilities>
}

interface HTMLElementTagNameMap {
  webview: WebviewElement
}

declare namespace JSX {
  interface IntrinsicElements {
    webview: React.DetailedHTMLProps<React.HTMLAttributes<WebviewElement>, WebviewElement> & {
      src?: string
      js?: string
      css?: string
      preload?: string
      partition?: string
      allowpopups?: string
      webpreferences?: string
      useragent?: string
    }
  }
}
