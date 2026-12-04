# Harness 0.2.3-alpha.3 兼容记录

推荐核心与开发依赖为 `0.2.3-alpha.3`，最低支持仍为 `0.2.2-rc.1`。源码对照固定到 `dsh-v0.2.3-alpha.3`（`841f76d3c51966375ebed9b25512ebce4ac02079`），历史派生来源保留。打包发行已核实：pkg 仓库正式发行 `dsh-0.2.3-alpha.3-46155976809`（release 未标记 Pre-release）。

## 本轮变更范围

- `pnpm-workspace.yaml`：`minimumReleaseAgeExclude` 的 83 条 `@deepseek-ai/dsh-*`、`catalogs.dsh` 的 34 条（新增 `@deepseek-ai/dsh-credentials`）推进到 `0.2.3-alpha.3`；`dsh-taiwind` 升到 `^0.3.8`，`trustPolicyExclude` 同步。
- `source/deepseek-harness` 子模块指针由 `b830ec9`（0.2.1-rc.5）推进到 `841f76d3`（`dsh-v0.2.3-alpha.3`）。
- 根 `THIRD_PARTY_NOTICES.md` 表格与各包 `THIRD_PARTY_NOTICES.md` 的 reference version / revision / support policy / catalog pin 同步到 alpha.3。

## 内核兼容与回退

- 0.2.3-alpha.3 的破坏性改动已适配：请求守卫不再调用 `connection.admit`（它会读取嵌套服务 `connection.authentication`，插件侧请求上下文缺少该 inject 时 500）；0.2.3 起 archive/extension 路由由宿主 webServer 注册时的 `auth`（缺省 `required`）统一鉴权，守卫只转发旧内核仍暴露的 `requestRejection` 结论并保留本机/同源写操作检查。`rankByName` 本地移植并保持 `dsh-tauri-ui/client` 导出；extension 显式引入 `dsh-credentials` 类型增强；网关登录页因 `ui-primitives`/`ui-theme` 改为浏览器插件分片而固定为上一版渲染结果，构建产物内联且模板进入 tsdown watch。
- 默认/回退/打包内核已抬到 alpha.3：远端 `FALLBACK_DSH_TAGS`、`scripts/bundle-metadata.mjs` 的发行解析都要求 `>= 0.2.3-alpha.3`；pkg 仓库把 alpha.3 作为正式发行，桌面端 `is_preview_tag` 将其加入提升列表，自动更新不再回退到低于 taiwind 引擎要求的 rc.5。
- 最低支持基线未移动：`apps/desktop/src-tauri/resources/manifest.jsonc` 的 `engines.dsh.minimum`、各包 `package.json` 的 `"dsh": ">=0.2.2-rc.1"`、`config/vitest.unit.config.ts` 的 `__REMOTE_DSH_MINIMUM__` 仍是 `0.2.2-rc.1`。用户主动固定旧内核时，内置 taiwind 会被内核兼容检查拒绝（主题不可用），其余功能不受影响。

## 验证范围

- 本地通过：`pnpm run typecheck`、`pnpm run lint`、`dsh-tauri`/`dsh-tauri-ui`/`dsh-tauri-model`/`dsh-tauri-remote`/`dsh-tauri-extension`/`dsh-desktop` 构建；unit 全量除 Windows 无 symlink 权限的 remote shell 用例外通过（CI 在 ubuntu 执行）。
- 网关登录页：模板修改可在 tsdown watch 下触发重建并更新内联常量；回退源码 fallback 仍从 `gateway-auth.html` 读取。
- 未在真实 0.2.3-alpha.3 内核上跑桌面端 E2E、模型请求与发布包压缩/安装链路；这些运行验证仍需单独完成。
