import { defineDshConfig, dshExternal } from '../builtin-plugin-config/src/index.ts'

// @deepseek-ai/dsh-util-text-search 是普通库、不是 client 插件：模块表里没有它的行，
// 而 dshExternal 的 /^@deepseek-ai\// 会先把它外置（rolldown 的 external 优先于
// noExternal），产物会留下 require 并在加载时抛 missed-table。这里把宽正则换成
// 「除它以外」的否定预查，让它跟 fuzzysort 一起内联进 client bundle。
const dshClientExternal = [
  ...dshExternal.filter(rule => !(rule instanceof RegExp && rule.source === '^@deepseek-ai\\/')),
  /^@deepseek-ai\/(?!dsh-util-text-search(?:\/|$))/,
]

export default defineDshConfig({
  server: { external: [...dshExternal, /^@earendil-works\//] },
  client: {
    dts: true,
    external: dshClientExternal,
    noExternal: [/^@deepseek-ai\/dsh-util-text-search(?:\/|$)/],
  },
})
