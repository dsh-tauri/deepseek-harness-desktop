# Harness 0.3.0-rc.1 兼容记录

推荐核心、开发依赖与最低支持基线同步为 `0.3.0-rc.1`。源码对照固定到 `dsh-v0.3.0-rc.1`（`bb6cdc38265d7e445b9ae6e18ff025cc918a9b87`），相对上一基线 `dsh-v0.3.0-alpha.1`（`741a7ae1a55f760398cf93ae3fd9dbd97cb07e90`）为 21 个提交、300 个变更文件。打包发行已核实：pkg 仓库正式发行 `dsh-0.3.0-rc.1-48976353676`（release 未标记 Pre-release，发布时间 `2026-12-12T12:57:41Z`，六平台 asar 与 zip 共 12 个资产齐备）。

## 本轮同步

- `pnpm-workspace.yaml`：`catalogs.dsh` 的 35 条 `@deepseek-ai/dsh-*` 钉版本推进到 `0.3.0-rc.1`；`minimumReleaseAgeExclude` 的 88 条现存 `@deepseek-ai/dsh-*` 条目同步到 `0.3.0-rc.1`，移除上游不再发布 rc.1 的 `@deepseek-ai/dsh-fs-env` 条目。npm 上 88 个对应 `@deepseek-ai/dsh-*@0.3.0-rc.1` 均已逐一核验存在。
- `pnpm-lock.yaml`：工作区内核子集整体解析到 `0.3.0-rc.1`；外部内置插件为 `dsh-unified-model@0.8.1`、`dsh-unified-provider@0.1.4`（上游 v0.1.4 将 `@deepseek-ai/dsh-experimental-speech-to-text` 调整为可选 peer 并改为运行时按需动态导入，缺少该包时服务商页面仍可加载，仅语音输入降级；打包产物不再携带该可选包）。
- `scripts/build-plugins.ts`：发布闭包沿插件宿主入口追踪实际运行时导入，保留 `dsh-unified-model` 静态导入的 `@deepseek-ai/dsh-llm` 及其运行时依赖，同时不把可选动态导入或浏览器侧客户端包纳入 Node 资源；第三方包仅校验实际消费的子路径导出，缺失的被消费入口仍使构建失败。
- `apps/desktop/src-tauri/resources/manifest.jsonc`：`engines.dsh.minimum` 与 `dependencies.dsh.engine.minimum` 推进到 `0.3.0-rc.1`；六个随包内置插件 `package.json` 的 `"dsh": ">=0.3.0-rc.1"` 同步。
- `service/core/source.rs`：0.3 系列闸门的下限改读随包清单 `engines.dsh.minimum`，不再硬编码旧基线；`alpha.1` 及更早预览版本被拒绝，`rc.1` 及以上 0.3 系列通过。
- `service/download/github.rs`、`scripts/bundle-metadata.mjs` 与远端插件版本模块：promoted preview、离线包支持判定与错误提示统一引用清单基线，不再写死 `0.3.0-alpha.1`。
- `packages/builtin-plugin-remote`：`FALLBACK_DSH_TAGS` 推进到真实 pkg 正式发行 `dsh-0.3.0-rc.1-48976353676`；回退与升级测试夹具同步到 rc.1。
- `source/deepseek-harness` 子模块指针推进到 `bb6cdc38265d7e445b9ae6e18ff025cc918a9b87`（`dsh-v0.3.0-rc.1`）。
- 根 `THIRD_PARTY_NOTICES.md`、四个包内同名文件、五语言 README 徽章与基线表、资源 README 与 `sync-log.md` 当前状态同步；`compatibility-0.3.0-alpha.1.md` 作为历史记录保留。

## 验证边界

- 未臆造任何预览版或 build id：源码 tag SHA、pkg 发行 tag 与 npm 版本均取自上游公开元数据。
- 上游包 peer 仍声明 `@deepseek-ai/cordis ~4.2.0`；本轮沿用工作区现有 Cordis 4.1.0 与既有 peer 现状，未在基线升级中扩大 Cordis 迁移范围。
- `dsh-tauri-model` 的宿主上下文类型改用 `dsh-tauri` 导出的 `WebServerService`：rc.1 下多个 Cordis 4.1.0 peer 实例使 `Context['webServer']` 的模块增强不再可靠合并，改走显式导出类型后类型检查通过。
- 真实 Electron 应用中的内置插件与设置侧栏验证见 PR #1816 的截图与说明；本记录不将历史逐字节契约结论外推到 rc.1 区间。
