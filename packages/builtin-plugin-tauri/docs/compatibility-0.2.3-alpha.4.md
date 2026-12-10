# Harness 0.2.3-alpha.4 兼容记录

推荐核心与开发依赖为 `0.2.3-alpha.4`，最低支持同步为 `0.2.3-alpha.4`。源码对照固定到 `dsh-v0.2.3-alpha.4`（`da0d9842537f4ce472691d53ad9467eaa5a0b0a8`），历史派生来源保留。打包发行已核实：pkg 仓库正式发行 `dsh-0.2.3-alpha.4-47535103983`（release 未标记 Pre-release）；同版本的较早构建 `dsh-0.2.3-alpha.4-47532824545` 仍在发行列表中，解析与回退按发布时间取最新。

## 本轮变更范围

- `pnpm-workspace.yaml`：`minimumReleaseAgeExclude` 的 `@deepseek-ai/dsh-*` 条目推进到 `0.2.3-alpha.4`（83 → 86 条，补齐闭包新增的 `dsh-fs-env`、`dsh-session-data`、`dsh-session-store`、`dsh-util-file-operations`，移除已退出闭包的 `dsh-file-reference`）；`catalogs.dsh` 的 34 条推进到 `0.2.3-alpha.4`；`dsh-taiwind` 保持 `^0.3.8`。
- `pnpm-lock.yaml`：内核闭包整体抬到 `0.2.3-alpha.4`；随上游 vendored 发行，`@deepseek-ai/cordis-plugin-loader` / `cosmokit` / `schemastery` 从 `*-alpha.2` 到 `*-alpha.3`；新增 `dsh-fs-env`、`dsh-session-data`、`dsh-session-store`、`dsh-util-file-operations` 与 `p-limit` / `yocto-queue`。
- `source/deepseek-harness` 子模块指针由 `841f76d3`（`dsh-v0.2.3-alpha.3`）推进到 `da0d98425`（`dsh-v0.2.3-alpha.4`）。
- 根 `THIRD_PARTY_NOTICES.md` 表格与各包 `THIRD_PARTY_NOTICES.md` 的 reference version / revision / support policy / catalog pin、README 系列徽章与基线表、`apps/desktop/src-tauri/resources/manifest.jsonc` 及同名 README 同步到 alpha.4。

## 内核兼容与回退

- 0.2.3-alpha.4 的破坏性改动已适配：
  - 模型目录与默认模型初始化改由 `models` Remote 命名空间提供：`dsh-tauri-model` 的 `modelCatalogOf` 改调 `remote.models.catalog()`；`dsh-tauri` 的账号登录后默认模型初始化改调 `remote.models.initializeDefaultModel()`。两处 inject 由 `remote.session` 改为 `remote.models`。
  - 原生文件操作迁到 `desktopFiles` Remote：`dsh-tauri-model` 的「在应用中打开配置」改用 `remote.desktopFiles.open({ path, application })`，并把 `remote.desktopFiles` 加入 inject。
  - `@deepseek-ai/dsh-skill-filesystem@0.2.3-alpha.4` 构造 `FileSystemSkillProvider` 时会注册 `environments` 注入；`builtin-plugin-extension` 的 skills 用例给 mock ctx 补上 `inject`，其余行为不变。
  - 其余 alpha.4 破坏性改动本地未消费：Session 数据层拆分（`ctx.sessions` 的 `get` / `list` / `flush` 与归档插件依赖的内存 `store` 摘除入口仍在；该属性未写入接口，但实现保留）、目录选择器 surface、消息反馈活跃 Session、`ctx.emit` 错误隔离、工具调用 `parent` 结构、会话面板 indicator 移除。
- 载体契约：鉴权闸门、index 注入行、`dshDesktop` 标记与 `__DSH_BOOT__` 格式在 alpha.3 → alpha.4 区间未变（`packages/host/frontend-static/src/index.ts`、`packages/host/open-in-app/src/index.ts`、`packages/client/connection/src/{rpc-host,browser-auth}.ts` 无 diff）。区间内 `http-bridge` 的 GET/HEAD 请求体修复与 `recovery.followBrowserNetwork` 新开关属于内核内部或可选配置；官方 Electron `preload-app.ts` 新增的 `channels.unlockNightly` 是上游桌面专属渠道 API，本仓壳不实现，按 `docs/specs/upstram.sync.md` §1.2 不实施。
- 默认/回退/打包内核已抬到 alpha.4：远端 `FALLBACK_DSH_TAGS` 只保留 `dsh-0.2.3-alpha.4-47535103983`；`scripts/bundle-metadata.mjs` 与桌面端 `is_preview_tag` 的 `PROMOTED_PREVIEW_VERSIONS` 改为 alpha.4，alpha.3 重新按预览版过滤。
- 最低支持基线同步移动到 `0.2.3-alpha.4`：`manifest.jsonc` 的 `engines.dsh.minimum` 与 `dependencies.dsh.engine.minimum`、各包 `package.json` 的 `"dsh": ">=0.2.3-alpha.4"`、由 manifest 派生的 `__REMOTE_DSH_MINIMUM__` 一起更新；低于该版本的内核不再被接受。`service/core/source.rs` 的 0.2 系列下限与 `download/github.rs` 的 0.2 系列发行判定按 #1619 保持不动。

## 验证范围

- 本地通过：`pnpm run typecheck`、`pnpm run lint`；unit 全量 1089 通过、7 skipped，19 个失败集中在 Windows 缺少 `pkill` / 文件形态锁与 symlink 权限的 remote 安装、plugins-sync 与 instance 用例（与此前记录的 Windows 本地限制一致，CI 在 ubuntu 执行）；版本、回退与打包解析相关用例（`version.test.ts`、`core.test.ts`、`bundle-metadata.test.mjs`）全部通过。
- 本机未执行：`cargo test --lib` 与桌面 CDP E2E（Windows 冷编译与真实内核链路），交由 PR 的 CI 矩阵验证。
