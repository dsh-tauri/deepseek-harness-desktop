<p align="center">
  <a href="https://github.com/dsh-tauri/deepseek-harness-desktop">
    <img src="public/logo.svg" width="96" alt="DeepSeek Harness Tauri Desktop" />
  </a>
</p>

<h1 align="center">DSH Tauri 桌面版</h1>

<p align="center">
  在桌面上运行 <a href="https://github.com/deepseek-ai/deepseek-harness">DeepSeek Harness</a> ——<br />
  无需手动安装 Node.js、pnpm 或 Docker；普通安装首次启动可能需要联网初始化。
</p>

<p align="center">
  <img alt="Windows" src="https://img.shields.io/badge/-Windows-blue?style=flat-square&logo=data:image/svg+xml;base64,PHN2ZyB0PSIxNzI2MzA1OTcxMDA2IiBjbGFzcz0iaWNvbiIgdmlld0JveD0iMCAwIDEwMjQgMTAyNCIgdmVyc2lvbj0iMS4xIiB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHAtaWQ9IjE1NDgiIHdpZHRoPSIxMjgiIGhlaWdodD0iMTI4Ij48cGF0aCBkPSJNNTI3LjI3NTU1MTYxIDk2Ljk3MTAzMDEzdjM3My45OTIxMDY2N2g0OTQuNTEzNjE5NzVWMTUuMDI2NzU3NTN6TTUyNy4yNzU1NTE2MSA5MjguMzIzNTA4MTVsNDk0LjUxMzYxOTc1IDgwLjUyMDI4MDQ5di00NTUuNjc3NDcxNjFoLTQ5NC41MTM2MTk3NXpNNC42NzA0NTEzNiA0NzAuODMzNjgyOTdINDIyLjY3Njg1OTI1VjExMC41NjM2ODE5N2wtNDE4LjAwNjQwNzg5IDY5LjI1Nzc5NzUzek00LjY3MDQ1MTM2IDg0Ni43Njc1OTcwM0w0MjIuNjc2ODU5MjUgOTE0Ljg2MDMxMDEzVjU1My4xNjYzMTcwM0g0LjY3MDQ1MTM2eiIgcC1pZD0iMTU0OSIgZmlsbD0iI2ZmZmZmZiI+PC9wYXRoPjwvc3ZnPg==" />
  <img alt="MacOS" src="https://img.shields.io/badge/-MacOS-black?style=flat-square&logo=apple&logoColor=white" />
  <img alt="Linux" src="https://img.shields.io/badge/-Linux-yellow?style=flat-square&logo=linux&logoColor=white" />
</p>

<p align="center">
  <a href="https://github.com/dsh-tauri/deepseek-harness-desktop/releases">
    <img src="https://img.shields.io/github/v/release/dsh-tauri/deepseek-harness-desktop?&label=Release&color=4D6BFE" alt="Release" />
  </a>
  <img src="https://img.shields.io/badge/DSH-%3E%3D0.3.0--alpha.1-4d6bfe" alt="Minimum DSH 0.3.0-alpha.1" />
  <img src="https://img.shields.io/github/license/dsh-tauri/deepseek-harness-desktop" alt="MIT License" />
  <br>
  <img src="https://img.shields.io/github/downloads/dsh-tauri/deepseek-harness-desktop/total?&label=downloads&color=4D6BFE" alt="Downloads" />
  <img src="https://img.shields.io/github/stars/dsh-tauri/deepseek-harness-desktop?&label=stars&color=4D6BFE" alt="Stars" />
  <img src="https://img.shields.io/github/contributors/dsh-tauri/deepseek-harness-desktop?&label=contributors&color=4D6BFE" alt="Contributors" />
  <img src="https://img.shields.io/github/commit-activity/m/dsh-tauri/deepseek-harness-desktop?&label=commits&color=4D6BFE" alt="Commit activity" />
</p>

<p align="center">
  <samp><a href="https://dshtauri.mintlify.site/zh-CN/installation">Download</a> · <a href="./README.en.md">English</a> · <a href="./README.es.md">Español</a> · <a href="./README.ru.md">Русский</a> · <a href="./README.ko.md">한국어</a> · <a href="https://dshtauri.mintlify.site">文档</a> · <strong>中文</strong></samp>
</p>

<p align="center">
  <a href="https://trendshift.io/developers/13307?utm_source=developer-badge&amp;utm_medium=badge&amp;utm_campaign=badge-developer-13307" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/developers/13307" alt="hairyf | Trendshift" width="250" height="55"/></a>
  <a href="https://trendshift.io/repositories/151676?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-151676" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/151676/weekly?language=Rust" alt="dsh-tauri%2Fdeepseek-harness-desktop | Trendshift" width="250" height="55"/></a>
  <a href="https://trendshift.io/repositories/151676?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-151676" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/151676/daily?language=Rust" alt="dsh-tauri%2Fdeepseek-harness-desktop | Trendshift" width="250" height="55"/></a>
</p>

<img width="2280" height="1398" alt="image" src="https://github.com/user-attachments/assets/8e5d703b-8741-48ca-951b-a3ccaedcc531" />

## 功能

- 🪶 **原生桌面** — Rust 与 Tauri 2 的命令、ACL 层，窗口和界面由安装包内置的 Electron / Chromium 运行时（`tauri-runtime-electron`）渲染，前端为 React 19 + HeroUI 3。
- 🔄 **运行时与内核管理** — 复用兼容的本地工具链，缺失时准备受管的 npm、pnpm 与 Harness 内核；Electron 运行时同时提供 Node，不再单独下载 Node。支持内核版本切换、ASAR / 目录格式切换、托管依赖根迁移与本地 CLI 内核更新。
- 🧩 **插件管理** — 9 个内置插件；支持本地路径安装、内置插件停用、社区插件安装、升级、卸载、错误查看与预设管理。
- 🗂️ **档案配置** — 分别管理插件与设置，支持档案数据迁移、备份、克隆与还原。
- 💽 **数据目录** — 在**配置 → 数据**查看、迁移与回滚 `$DSH_HOME`，并提供档案备份与全量恢复归档导出。
- ⌨️ **命令行集成** — 通过托管 shim 提供 `dsh` / `pnpm`，需要时由随包 Electron 以 Node 模式执行，不是全局 npm 内核安装。
- 🖥️ **模型配置** — 内置模型插件提供提供商、模型与参数配置，并可自动补全端点能力。
- 🌐 **远程 SSH** — 内置 Remote 插件管理 SSH 远端机器的连接、测试、一键安装与插件 / 技能同步。
- 🔔 **原生通知** — 回合完成、权限审批与提问的系统通知，支持在通知中批准并点击返回会话。
- 🎨 **个性化** — 8 种配色、本机界面缩放、终端模式，以及可调不透明度与可选磨砂模糊。

## 内置插件

随桌面资源分发、启动时自动核对并修复缺失副本的一方插件，当前清单以 [manifest.jsonc](<./apps/desktop/src-tauri/resources/manifest.jsonc>) 的 `plugins.built-in` 为准：

- [DSH Tailwind](https://dshtauri.mintlify.site/zh-CN/built-in-plugins/dsh-taiwind) — 共享 Tailwind CSS 样式层，由各插件客户端包统一编译
- [DSH Tauri](https://dshtauri.mintlify.site/zh-CN/built-in-plugins/dsh-tauri) — 桌面桥、原生功能与面板入口
- [DSH Tauri UI](https://dshtauri.mintlify.site/zh-CN/built-in-plugins/dsh-tauri-ui) — 桌面设置侧栏、设置分区与共享 UI 组件
- [DSH Unified Model](https://github.com/undsh/dsh-unified-model) — 模型优先的统一模型选择器，支持变体标签、倍率与推理强度滑块
- [DSH Unified Provider](https://github.com/undsh/dsh-unified-provider) — 管理多家模型服务商，支持自定义网关、模型发现与语音识别
- [DSH Tauri Archive](https://dshtauri.mintlify.site/zh-CN/built-in-plugins/dsh-tauri-archive) — 会话归档与恢复
- [DSH Tauri Model](https://dshtauri.mintlify.site/zh-CN/built-in-plugins/dsh-tauri-model) — 模型提供商、模型与参数配置
- [DSH Tauri Remote](https://dshtauri.mintlify.site/zh-CN/built-in-plugins/dsh-tauri-remote) — SSH 远端 Harness 连接、插件 / 技能同步与远端内核管理
- [DSH Tauri Notification](https://dshtauri.mintlify.site/zh-CN/built-in-plugins/dsh-tauri-notification) — 原生通知与交互操作

## 可选预设

首次运行引导提供以下社区预设，也可从**配置 → 插件 → 打开预设**进入。清单的 `checked` 是默认勾选的唯一依据，`recommended` 只决定「推荐」标记：

| 预设 | 说明 | 首次引导 |
| --- | --- | --- |
| [DSH NearToken](https://github.com/HuanLinOTO/dsh-neartoken) | 把 New API 站点接入 DSH 的模型供应商 | 推荐，默认勾选 |
| [DSH Better Sidebar](https://github.com/omdsh-dev/DSH-better-sidebar) | 按会话隔离的右编辑器侧栏 | 推荐，默认勾选 |
| [DSH Rewind](https://github.com/SiriLee/dsh-rewind) | 对话回退与工作区备份 | 推荐，默认勾选 |
| [DSH Niubash](https://github.com/hairyf/dsh-niub) | 隐藏 Windows 的 pwsh，提供原生 Bash 工具（仅 Windows） | 推荐，默认勾选 |
| [DS Bot](https://github.com/Fei-Craft/DS-Bot) | 长期在线的机器人团队、互发消息与群聊 | 推荐，不预选 |
| [DSH Harness Remote](https://github.com/liguobao/ds-harness-remote) | 端到端加密的 P2P / 中继远程访问，网页与手机客户端可用 | 推荐，不预选 |
| [DSH Office Kit](https://github.com/hairyf/dsh-office-kit) | Office 文档、PDF、演示文稿与表格 | 推荐，不预选 |
| [DSH Third Kernel](https://github.com/hairyf/dsh-third-kernel) | 接入本机 Codex、Claude Code 与 Antigravity (agy) 内核，支持自动识别、一键安装/更新、引导登录与原生模型/思考强度切换 | 可选 |
| [DSH Pet Lite](https://github.com/hairyf/dsh-pet-lite) | 轻量桌宠插件 | 可选 |
| [DSH IM](https://github.com/xmanrui/dsh-im) | IM 渠道与机器人管理（9 个渠道） | 可选 |
| [DSH Market](https://github.com/dsh-market/dsh-market) | 社区插件市场 | 可选 |
| [DSH GenUI](https://github.com/omdsh-dev/dsh-genui) | 在回复中渲染布局、图表、表单等交互界面 | 可选 |
| [DSH Context](https://github.com/bowenliang123/dsh-context) | 上下文可视化与管理 | 可选 |
| [Billion Context](https://github.com/ranxianglei/billion-context) | 上下文压缩与历史恢复 | 可选 |

预设不计入内置插件数量，可用版本由清单声明的内核兼容范围决定；默认档案已启用官方插件市场并写入默认目录源。新增或更新预设请提交 [Issue](https://github.com/dsh-tauri/deepseek-harness-desktop/issues)。

## 快速开始

从 [Releases](https://github.com/dsh-tauri/deepseek-harness-desktop/releases) 下载对应平台与架构的安装包：

| 平台 | 要求 | 安装包 |
| --- | --- | --- |
| Windows | Windows 10+；x64 / ARM64（内置 Chromium 运行时） | `_x64-setup.exe` / `_x64_en-US.msi`、`_arm64-setup.exe` / `_arm64_en-US.msi` |
| macOS | macOS 12+；Intel / Apple Silicon | `_x64.dmg` / `_aarch64.dmg` |
| Linux | x64 / ARM64；内置 Chromium 运行时；glibc 2.35 上限（基于 Ubuntu 22.04 构建） | `.AppImage` / `.deb` |

macOS 也可通过 Homebrew 安装：

```bash
brew install dsh-tauri/desktop/deepseek-harness
```

Fedora 43+（x64 / ARM64）可通过 Copr 仓库安装，升级随 `dnf upgrade` 进行，应用内更新已关闭；想跟进预发布版可改装 `dsh-tauri-beta`（与 `dsh-tauri` 互斥，用 `sudo dnf swap dsh-tauri dsh-tauri-beta` 切换）：

```bash
sudo dnf copr enable fairyband/dsh-tauri
sudo dnf install dsh-tauri        # 正式版
```

- 普通安装包首次启动需联网下载缺失的 npm、pnpm 与内核；Node 由随包 Electron 运行时提供，不再单独下载。Git 功能需要可用的 Git。
- 包含 `Bundle` 后缀为离线安装包（`_Bundle_*.exe`、`_Bundle_*.deb`、两种 `_Bundle_*.dmg`），内置 npm、pnpm 与打包好的 dsh 内核，首次启动无需联网；Git 仍需系统安装或可选捆绑的 MinGit。
- 面向统信 UOS 20 / Debian 10（glibc 2.28、OpenSSL 1.1）的 x64 用户可下载 `_amd64-glibc228.deb`；该构建关闭应用内自动更新，升级时重新下载同名兼容包。
- 本地运行不等于完全离线：模型服务、插件安装、更新与桌宠预设素材仍可能联网。
- Linux 显示、Wayland、AppImage 与权限问题的处理见[安装与故障排查文档](https://dshtauri.mintlify.site/zh-CN/help/troubleshooting)。

### 桌面代理

- 在**配置 → 环境 → 代理地址**设置 HTTP、HTTPS、SOCKS5 或 SOCKS5H 代理。
- 用于桌面端依赖 / 内核下载、更新检查、插件元数据，以及 Harness 与插件子进程；桌面端请求与插件安装立即生效，Harness 服务进程下次启动生效。
- 留空沿用系统 / 环境代理。HTTP(S) 代理对 Harness 内请求同样生效；SOCKS5 / SOCKS5H 仅作用于桌面端请求与 curl、git、pnpm 等子进程，Harness 内的模型 API、MCP、插件市场与插件自身请求会直连。
- SOCKS5H 通过代理解析目标域名；本机回环连接始终直连。

## 运行方式

Windows 启动失败时会通过原生对话框显示具体错误。若出现 `STARTUP_LOW_INTEGRITY`：

- 进程低于 Medium 完整性级别，无法写入正常用户数据；更新后的程序可能继承安装目录的 Low 标签。
- 用 `icacls` 检查目录与程序；将可信安装恢复为 Medium，或重新安装到正常目录。
- 以管理员身份运行不会移除 Low 标签限制；无需删除会话或修改 `DSH_HOME`。

| 当前基线 | 版本 |
| --- | --- |
| 支持的内核最低版本 | `0.3.0-alpha.1`，仅支持 0.3 系列，不保证所有插件兼容 |

不再固定声明「推荐内核」；离线包随包内核取 [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg) 的最新兼容稳定发行版。更早内核不再支持；旧兼容记录仅保留历史事实，不代表当前支持范围。

- 内核与预设选择遵循[资源清单](<./apps/desktop/src-tauri/resources/manifest.jsonc>)及插件声明的版本范围；不保证任意最新上游版本都兼容。核心支持 ASAR 归档（默认）与本地 npm 目录两种格式，可在**配置 → 核心**切换。
- 正式版默认启用 CLI 集成：Windows / macOS / Linux 自动更新 PATH。需重新打开终端，其他 shell 仍需要手动配置。

## 交流

<table>
  <tr>
    <td align="center"><img src="./docs/images/community/qq.png" width="180" height="180" alt="QQ 群二维码" /><br /><strong>QQ 群</strong></td>
    <td align="center"><img src="./docs/images/community/wechat.png" width="180" height="180" alt="微信群二维码" /><br /><strong>微信群(已满,请先加微信) →</strong></td>
    <td align="center"><img src="./docs/images/community/wechat-hairy.png" width="180" height="180" alt="微信群二维码" /><br /><strong>微信</strong></td>
  </tr>
</table>

## 开发

参见[在线开发文档](https://dshtauri.mintlify.site/zh-CN/development/setup)（含[项目结构](https://dshtauri.mintlify.site/zh-CN/development/project-structure)、[测试](https://dshtauri.mintlify.site/zh-CN/development/testing)与[发布](https://dshtauri.mintlify.site/zh-CN/development/release)）。功能详情见[在线文档](https://dshtauri.mintlify.site)。

## 说明

> [!WARNING]
> **开发预览** — 上游 `dsh` 仍在快速迭代，可能存在破坏性变更；升级前请确认兼容性。

> [!NOTE]
> **安全声明** — `dsh` 具备本地代码执行能力。仅供学习 / 研究 / 测试，请在可信、隔离的环境中使用。

## 社区推荐

- [dsh-tauri-notify-webhook](https://github.com/iuuuuuuuu/dsh-tauri-notify-webhook) — 任务异常停止或完成时把通知转发到 webhook、邮件（SMTP）或 pushplus by @iuuuuuuuu
- [dsh-pdf-reader](https://github.com/SkanderBog/dsh-pdf-reader) — 按页 PDF 阅读、本地 OCR、引用、搜索和视觉裁剪 by @SkanderBog
- [dsh-context-manager](https://github.com/SkanderBog/dsh-context-manager) — 应用前审阅上下文，并按完整历史组选择保留、总结或省略较早内容 by @SkanderBog
- [@ryuu-64/dsh-find-all](https://github.com/Ryuu-64/dsh-find-all) — 在当前对话中按 Ctrl+F，查找已保存的历史内容 by @Ryuu-64

## 相关项目

- [deepseek-harness](https://github.com/deepseek-ai/deepseek-harness) — 上游 `dsh` agent 平台
- [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg) — 预打包 Harness 发行版与下载源
- [electron-rs](https://github.com/hairyf/electron-rs) · [tauri-runtime-electron](https://github.com/hairyf/tauri-runtime-electron) — Electron Rust 与 Tauri 2 的 Electron 运行时
- [dsh-pet-lite](https://github.com/hairyf/dsh-pet-lite) · [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) · [dsh-pet-component](https://github.com/dsh-tauri/dsh-pet-component) — 桌宠插件、素材与渲染组件
- [dsh-plugin-codex-pets](https://github.com/Skylarking/dsh-plugin-codex-pets) · [BongoCat](https://github.com/ayangweb/BongoCat) · [dsh-dafeiyu](https://github.com/QCYTSN/dsh-dafeiyu) · [codex-to-dsh-pet](https://github.com/Signalight/codex-to-dsh-pet) · [dsh-pet-sticker](https://github.com/PC2005-cloud/dsh-pet-sticker) — 桌宠参考项目

## Contributors

![Contributors](https://contrib.rocks/image?repo=dsh-tauri/deepseek-harness-desktop)

## License

[MIT](<./LICENSE>)，附加[非商用条款](<./LICENSE.details>) © deepseek-harness-desktop contributors
