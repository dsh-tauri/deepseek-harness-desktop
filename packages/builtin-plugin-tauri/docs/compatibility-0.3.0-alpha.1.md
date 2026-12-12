# Harness 0.3.0-alpha.1 兼容记录

推荐核心与开发依赖为 `0.3.0-alpha.1`，最低支持同步为 `0.3.0-alpha.1`。源码对照固定到 `dsh-v0.3.0-alpha.1`（`741a7ae1a55f760398cf93ae3fd9dbd97cb07e90`），区间 744 commits。打包发行已核实：pkg 仓库正式发行 `dsh-0.3.0-alpha.1-48890505497`（release 未标记 Pre-release，六平台 asar 资产齐备）。

## 本轮变更范围

- `pnpm-workspace.yaml`：`catalogs.dsh` 的 35 条 `@deepseek-ai/dsh-*` 钉版本推进到 `0.3.0-alpha.1`；`minimumReleaseAgeExclude` 的 `@deepseek-ai/dsh-*` 条目同步（共 99 条）。随上游 vendored 发行，`cordis-plugin-loader` / `cosmokit` / `schemastery` 的排除条目由 `1.1.0` / `1.9.0` / `3.19.0` 原地推进到 `1.2.0-alpha.4` / `1.10.0-alpha.4` / `3.20.0-alpha.4`：该配置「首个同名条目胜出」，保留旧版本条目会让新条目失效并触发 `ERR_PNPM_MINIMUM_RELEASE_AGE_VIOLATION`。
- `pnpm-lock.yaml`：内核闭包整体抬到 `0.3.0-alpha.1`；闭包新增 `@deepseek-ai/dsh-error`、`@deepseek-ai/dsh-fs-exec-host`，vendored `cordis-plugin-loader` / `cosmokit` / `schemastery` 到 `*-alpha.4`。
- `source/deepseek-harness` 子模块指针由 `da0d98425`（`dsh-v0.2.3-alpha.4`）推进到 `741a7ae1a`（`dsh-v0.3.0-alpha.1`）。
- 根 `THIRD_PARTY_NOTICES.md`、五个包内同名文件、README 五语言徽章与基线表、`apps/desktop/src-tauri/resources/manifest.jsonc` 与同名 README 同步到 `0.3.0-alpha.1`。
- 版本号 `0.36.0-beta.2` → `0.37.0-alpha.1`。

## 内核兼容与回退

- 载体契约零改动：`packages/host/frontend-static`、`packages/host/open-in-app`、`packages/client/connection`、`packages/host/webserver`、`packages/api/remotes` 的 `src/` 在区间内无 diff（只有 `package.json` 版本串与上游自带测试变动）。`dshDesktop` 标记、index 注入行、两道鉴权闸门与 `__DSH_BOOT__` 均未变 → `src/host/service/gate.ts`、`src/host/types/harness.ts` 无需改动。
- 桌面端消费的 Remote 命名空间（`remote.models`、`remote.desktopFiles`）未变，`dsh-tauri-model` 沿用 alpha.4 的适配。
- 类型面：`pnpm typecheck` 在 `0.3.0-alpha.1` 下零错误，未改一行 TS。上游新增能力（CUA、session panel activity、DropZone、HoverCard 扩展等）均为加法，不采用；`ui-primitives` / `ui-slots` / `ui-settings` / `session` 的消费面保持兼容。
- `@deepseek-ai/dsh-skill-filesystem` 新增 `discover.ts` 与 exec host 包（`dsh-fs-exec-host`），`FileSystemSkillProvider` 构造签名未变，`builtin-plugin-extension` 的 skills 接线无需调整。
- 最低支持基线移动到 `0.3.0-alpha.1`：`manifest.jsonc` 的 `engines.dsh.minimum` 与 `dependencies.dsh.engine.minimum`、7 个内置插件 `package.json` 的 `"dsh": ">=0.3.0-alpha.1"`、由 manifest 派生的 `__REMOTE_DSH_MINIMUM__` 一起更新；Rust `core_supports_bundled_plugins` 改为只认 0.3 系列且下限 `0.3.0-alpha.1`，`PROMOTED_PREVIEW_VERSIONS` 与 `bundle-metadata.mjs` 的 `isSupportedDshVersion` 同步。0.2 系列内核整体退出支持范围。
- 回退 tag：`FALLBACK_DSH_TAGS` 指向 pkg 正式发行 `dsh-0.3.0-alpha.1-48890505497`；release 列表不可达时按该 tag 规划下载，候选资产缺失时按既有候选探测流程回退到确定性 URL。
- 发行判定：`0.3.0-alpha.1` 加入 `PROMOTED_PREVIEW_VERSIONS`（远端 `version.ts` 与 Rust 两侧一致），打包发行一旦出现即按稳定内核对待，不参与预览版过滤。

## 验证范围

- 本地通过：`pnpm typecheck`、`pnpm lint`。
- 本地 unit：114 个文件 / 1130 个用例，1110 通过、7 skipped、13 失败；失败全部落在 `builtin-plugin-remote` 的 `plugins-sync`、`instance`（停实例）与槽位锁并发用例，属 Windows 缺少 `sh`/`pkill`/符号链接语义的既有本地限制（CI 在 ubuntu 执行）。版本、回退与打包解析相关用例（`version.test.ts`、`core.test.ts`、`bootstrap.utils.test.ts`、`bundle-metadata.test.mjs`）全部通过。
- 本机未执行：`cargo test --lib` 与桌面 CDP E2E（Windows 冷编译与真实内核链路），交由 PR 的 CI 矩阵验证。
