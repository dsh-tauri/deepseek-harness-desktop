# Harness 0.4.0-rc.1 兼容记录

最低支持基线、开发依赖与随包内置插件的兼容声明同步为 `0.4.0-rc.1`。`0.3.x` 及更早内核不再受支持。源码对照固定到 `dsh-v0.4.0-rc.1`（`a27af8b2726eccfcbdbffc1c79b5100248bb81bc`），相对上一基线 `dsh-v0.3.0-rc.1`（`bb6cdc38265d7e445b9ae6e18ff025cc918a9b87`）为 1302 个提交；GitHub compare API 的变更文件清单只返回前 300 个（接口上限）。打包发行已核实：pkg 仓库正式发行 `dsh-0.4.0-rc.1-52424313973`（release 未标记 Pre-release，六个平台各提供 asar.zip 与 zip，共 12 个资产）。

## 本轮同步

- `pnpm-workspace.yaml`、`pnpm-lock.yaml`：`catalogs.dsh` 与 `minimumReleaseAgeExclude` 全部 `@deepseek-ai/dsh-*` 条目推进到 `0.4.0-rc.1`，移除上游已不再发布的旧条目；Cordis 升级到 `4.3.0`，`cordis-plugin-loader`、`cordis-plugin-group`、`cordis-plugin-include` 升级到 `1.3.0`。外部内置插件升级到 `dsh-taiwind@0.5.0`、`dsh-unified-provider@0.2.0`、`dsh-h3@0.5.0`（`h3@2.1.2`）；`dsh-h3` 的匿名鉴权补丁迁移到 `patches/dsh-h3@0.5.0.patch`，旧版本补丁删除。
- `apps/desktop/src-tauri/resources/manifest.jsonc`：`engines.dsh.minimum` 与 `dependencies.dsh.engine.minimum` 推进到 `0.4.0-rc.1`；六个随包内置插件（archive、model、notification、remote、tauri、ui）的 `package.json` `"dsh": ">=0.4.0-rc.1"` 同步。
- `service/core/source.rs`、`config/manifest.rs`、`service/core/mod.rs`：内核支持系列与错误/告警文案改从随包清单的基线派生，不再硬编码 0.3；`0.3.x` 一律报不兼容，`0.4.0-rc.1` 及以上 `0.4` 系列通过，`0.5` 不在支持范围。
- `service/download/github.rs`、`scripts/bundle-metadata.mjs`：受支持发布 tag 过滤、离线包选择与 promoted preview 判定统一由基线派生；`0.3` tag 不再进入候选，错误提示改为当前最低版本。`packages/builtin-plugin-remote/src/host/utils/version.ts` 的 `FALLBACK_DSH_TAGS` 推进到真实发行 `dsh-0.4.0-rc.1-52424313973`，其升级、同步、bootstrap、机器升级与 UI 测试夹具同步到 0.4.0-rc.1；`core/install`、`plugin/compat`、`plugin/install`、`plugin/recovery`、`plugin/patch_entries`、`profile/migrate` 等 Rust 测试基线夹具同步，并保留 0.3/0.5 被拒绝的负例。
- 随包内置插件适配 0.4 的 Cordis 服务键分隔符变更（`.` → `:`）：`builtin-plugin-model` 客户端注入 `remote:credentials`、`remote:llm`、`remote:models`、`remote:desktopFiles`、`remote:settings`；`builtin-plugin-tauri` 账号与模型流注入 `remote:account`、`remote:models`；`builtin-plugin-notification` 读取 `uiSession:sessionStatus` 并同步其测试桩。其余随包代码仅使用 0.4 仍保留的 API 与插槽，未以绕过校验或假兼容方式维持 0.3。
- `scripts/bundle-metadata.mjs` 与单测按清单基线推导支持系列；2 个 bundle 测试夹具同步 `cordis-plugin-include@1.3.0` 的解析结果。
- `source/deepseek-harness` 子模块指针推进到 `a27af8b2726eccfcbdbffc1c79b5100248bb81bc`（`dsh-v0.4.0-rc.1`）。
- 根 `THIRD_PARTY_NOTICES.md`、四个包内同名文件、五语言 README 徽章与基线表、资源 README、`sync-log.md` 当前状态同步；历史兼容记录保留为历史，不代表当前支持范围。

## 对 0.4.0 变更的核对边界

- 已对照官方 release notes 与 `docs/upgrade-guide/v0.4.0-alpha.1/` 的升级指南：服务关联键分隔符改为 `:`；`ctx.on/once` 只接受 EventOptions 对象；agent 创建与 `AgentFactory.start`、`agent/request-finish`、多目录 workspace、`ui-workspace` 编辑/操作请求与移除重命名等变更。桌面端随包插件未消费被删除的 agent/workspace UI 契约，相关设置 fork 在 `ui-settings-models` 变更后仍通过类型检查与构建，不宣称官方所有 UI 行为逐字节等价。
- 第三方预设插件、社区插件不在随包内置适配范围内，其兼容性仍按各自声明的 `dsh` 版本区间与内核实际能力判定。

## 验证边界

- 未臆造任何预览版或 build id：源码 tag SHA、pkg 发行 tag、资产列表与 npm 版本均取自上游公开元数据。
- 上一轮 `dsh-h3` 鉴权补丁语义保留；`dsh-taiwind@0.5.0` 与 `dsh-unified-provider@0.2.0` 的构建与加载在本轮真实应用验证中核对。
- 本记录不将历史逐字节契约结论外推到 0.4.0-rc.1；真实应用截图与运行验证结果见对应 PR 说明。
