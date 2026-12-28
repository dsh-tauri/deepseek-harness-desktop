<p align="center">
  <a href="https://github.com/dsh-tauri/deepseek-harness-desktop">
    <img src="public/logo.svg" width="96" alt="DeepSeek Harness Tauri Desktop" />
  </a>
</p>

<h1 align="center">DeepSeek Harness Tauri Desktop</h1>

<p align="center">
  Run <a href="https://github.com/deepseek-ai/deepseek-harness">DeepSeek Harness</a> on your desktop —<br />
  no manual Node.js, pnpm, or Docker setup; standard installs may need network initialization on first launch.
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
  <img src="https://img.shields.io/badge/DSH-%3E%3D0.3.0--rc.1-4d6bfe" alt="Recommended DSH 0.3.0-rc.1"  />
  <img src="https://img.shields.io/github/license/dsh-tauri/deepseek-harness-desktop" alt="MIT License" />
  <br>
  <img src="https://img.shields.io/github/downloads/dsh-tauri/deepseek-harness-desktop/total?&label=downloads&color=4D6BFE" alt="Downloads" />
  <img src="https://img.shields.io/github/stars/dsh-tauri/deepseek-harness-desktop?&label=stars&color=4D6BFE" alt="Stars" />
  <img src="https://img.shields.io/github/contributors/dsh-tauri/deepseek-harness-desktop?&label=contributors&color=4D6BFE" alt="Contributors" />
  <img src="https://img.shields.io/github/commit-activity/m/dsh-tauri/deepseek-harness-desktop?&label=commits&color=4D6BFE" alt="Commit activity" />
</p>

<p align="center">
  <samp><a href="https://dshtauri.mintlify.site/en/installation">Download</a> · <strong>English</strong> · <a href="./README.es.md">Español</a> · <a href="./README.ru.md">Русский</a> · <a href="./README.ko.md">한국어</a> · <a href="https://dshtauri.mintlify.site">Docs</a> · <a href="./README.md">中文</a></samp>
</p>

<p align="center">
  <a href="https://trendshift.io/developers/13307?utm_source=developer-badge&amp;utm_medium=badge&amp;utm_campaign=badge-developer-13307" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/developers/13307" alt="hairyf | Trendshift" width="250" height="55"/></a>
  <a href="https://trendshift.io/repositories/151676?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-151676" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/151676/daily?language=Rust" alt="dsh-tauri%2Fdeepseek-harness-desktop | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <img src="./docs/images/hero-en.png" width="100%" alt="DSH Desktop banner" />
</p>

## Features

- 🪶 **Native desktop** — Rust with Tauri 2 commands and ACL; windows and UI are rendered by the bundled Electron / Chromium runtime (`tauri-runtime-electron`), with React 19 + HeroUI 3 on the frontend.
- 🔄 **Runtime and core management** — Reuses compatible local toolchains and provisions managed npm, pnpm, and the Harness core when missing. The Electron runtime also provides Node, so no standalone Node download is needed. Supports core version switching, ASAR / directory format switching, managed dependency-root migration, and local CLI core updates.
- 🧩 **Plugin management** — 8 built-in plugins, plus local-directory installs, built-in disabling, community plugin installation, upgrades, removal, error details, and preset management.
- 🗂️ **Profile configuration** — Separate plugin/settings configurations, with profile data migration, backup, cloning, and restore.
- 💽 **Data directory** — Inspect, migrate, and roll back `$DSH_HOME` in **Configuration → Data**, with profile backups and full recovery archive export.
- ⌨️ **CLI integration** — Managed `dsh` / `pnpm` commands via shims; the bundled Electron runtime runs in Node mode when needed, not a global npm core installation.
- 🖥️ **Model configuration** — The built-in model plugin configures providers, models, and parameters, and can auto-fill endpoint capabilities.
- 🌐 **Remote SSH** — The built-in Remote plugin manages SSH connections, tests, one-click installation, and plugin / skill sync on remote machines.
- 🔔 **Native notifications** — System notifications for turn completion, permission approvals, and questions, with approval actions and click-to-focus.
- 🎨 **Personalization** — 8 palettes, local UI scaling, terminal mode, adjustable opacity, and optional frosted blur.

### Package manager preference and local pnpm core

The **Package manager** selector in **Settings → Core** offers `Auto (default)`, `npm`, and `pnpm`:

- **Auto** keeps the existing behavior: reuse a compatible local toolchain and fall back to managed copies when missing.
- **npm / pnpm** makes local core detection, managed dependency resolution, and the `dsh` CLI shim prefer the selected package manager. `pnpm` supports pnpm 10+ and the isolated `global/v11/<hash>/` layout introduced in pnpm 11+.
- When `pnpm` is selected but the system pnpm is missing or older than major 10, the UI explains the reason and falls back to the pnpm bundled with DSH; managed core installation also requires system pnpm 10.26+ and otherwise falls back to the bundled version. If neither is usable, it shows a clear error without blocking startup.
- When a desktop-managed core is installed and a pnpm-managed local core is detected, the Core panel offers **Use local pnpm core**: it stops the running engine, switches the active core and package manager preference to the local pnpm core, and refreshes the CLI shim without rebuilding the managed core. The local core stays active across restarts.
- If changing the preference changes the active local core entry point, the desktop restarts the service automatically so the running process and the settings panel stay consistent.

## Built-in plugins

First-party plugins shipped with desktop resources and auto-checked/repaired at startup; the current list follows `plugins.built-in` in [manifest.jsonc](<./apps/desktop/src-tauri/resources/manifest.jsonc>):

- [DSH Tailwind](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-taiwind) — Shared Tailwind CSS layer compiled from all plugin client packages
- [DSH Tauri](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri) — Desktop bridge, native features, and panel entry
- [DSH Tauri UI](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-ui) — Desktop settings sidebar, settings sections, and shared UI components
- [DSH Unified Provider](https://github.com/undsh/dsh-unified-provider) — Manage model providers, with custom gateways, model discovery, and speech recognition
- [DSH Tauri Archive](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-archive) — Chat archiving and restoration
- [DSH Tauri Model](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-model) — Model providers, models, and parameter configuration
- [DSH Tauri Remote](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-remote) — SSH remote Harness connections, plugin / skill sync, and remote core management
- [DSH Tauri Notification](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-notification) — Native notifications and actions

## Optional presets

The first-run wizard offers these community presets, and they can be reopened from **Configuration → Plugins → Open presets**. `checked` is the only source of pre-selection; `recommended` only controls the "Recommended" chip:

| Preset | Description | First-run |
| --- | --- | --- |
| [DSH NearToken](https://github.com/HuanLinOTO/dsh-neartoken) | Add a New API site as a DSH model provider | Recommended, pre-selected |
| [DSH Better Sidebar](https://github.com/omdsh-dev/DSH-better-sidebar) | Per-session right-hand editor sidebar | Recommended, pre-selected |
| [DSH Rewind](https://github.com/SiriLee/dsh-rewind) | Conversation rewind and workspace backups | Recommended, pre-selected |
| [DSH Niubash](https://github.com/hairyf/dsh-niub) | Hide Windows pwsh and add a native Bash tool (Windows only) | Recommended, pre-selected |
| [DS Bot](https://github.com/Fei-Craft/DS-Bot) | Long-running bot team with bot-to-bot messages and group chats | Recommended, not pre-selected |
| [DSH Harness Remote](https://github.com/liguobao/ds-harness-remote) | End-to-end encrypted P2P / relay remote access for web and mobile clients | Recommended, not pre-selected |
| [DSH Office Kit](https://github.com/hairyf/dsh-office-kit) | Office documents, PDF, presentations, and spreadsheets | Recommended, not pre-selected |
| [DSH Third Kernel](https://github.com/hairyf/dsh-third-kernel) | Use local Codex, Claude Code, and Antigravity (agy) kernels with auto-detection, one-click install/update, guided login, and native model/reasoning switching | Optional |
| [DSH Pet Lite](https://github.com/hairyf/dsh-pet-lite) | Lightweight desktop pet plugin | Optional |
| [DSH IM](https://github.com/xmanrui/dsh-im) | IM channels and bot management (9 channels) | Optional |
| [DSH Market](https://github.com/dsh-market/dsh-market) | Community plugin market | Optional |
| [DSH GenUI](https://github.com/omdsh-dev/dsh-genui) | Render interactive layouts, charts, forms, and more in replies | Optional |
| [DSH Context](https://github.com/bowenliang123/dsh-context) | Context visualization and management | Optional |
| [Billion Context](https://github.com/ranxianglei/billion-context) | Context compression and history restoration | Optional |

Presets do not count as built-in plugins; available versions follow the core compatibility ranges declared in the manifest. The default profile enables the official plugin market with its default index. Request new or updated presets via [Issues](https://github.com/dsh-tauri/deepseek-harness-desktop/issues).

## Quick Start

Download the installer for your platform and architecture from [Releases](https://github.com/dsh-tauri/deepseek-harness-desktop/releases):

| Platform | Requirements | Installer |
| --- | --- | --- |
| Windows | Windows 10+; x64 / ARM64 (bundled Chromium runtime) | `_x64-setup.exe` / `_x64_en-US.msi`, `_arm64-setup.exe` / `_arm64_en-US.msi` |
| macOS | macOS 12+; Intel / Apple Silicon | `_x64.dmg` / `_aarch64.dmg` |
| Linux | x64 / ARM64; bundled Chromium runtime; glibc 2.35 ceiling (built on Ubuntu 22.04) | `.AppImage` / `.deb` |

macOS also supports Homebrew installation:

```bash
brew install dsh-tauri/desktop/deepseek-harness
```

On Fedora 43+ (x64 / ARM64) you can install from the Copr repository. Upgrades come through `dnf upgrade` and in-app updates are disabled. For prereleases install `dsh-tauri-beta` instead (it conflicts with `dsh-tauri`; switch with `sudo dnf swap dsh-tauri dsh-tauri-beta`):

```bash
sudo dnf copr enable fairyband/dsh-tauri
sudo dnf install dsh-tauri        # stable
```

- Standard installers need network on first launch to download missing npm, pnpm, and core components. Node is provided by the bundled Electron runtime and is no longer downloaded separately. Git features require an available Git.
- Names with a `Bundle` suffix are offline installers (`_Bundle_*.exe`, `_Bundle_*.deb`, and two `_Bundle_*.dmg`) that include npm, pnpm, and the packaged dsh core; Git still requires a system install or the optional bundled MinGit.
- For UOS 20 / Debian 10 (glibc 2.28, OpenSSL 1.1) on x64, download `_amd64-glibc228.deb`; in-app auto-update is disabled in that build, so re-download the same compatible package to upgrade.
- Local execution is not fully offline: model services, plugin installation, updates, and preset pet media can still use network.
- For Linux display, Wayland, AppImage, and permission workarounds, see the [installation and troubleshooting docs](https://dshtauri.mintlify.site/en/help/troubleshooting).

### Desktop proxy

- Set an HTTP, HTTPS, SOCKS5, or SOCKS5H proxy in **Configuration → Environment → Proxy URL**.
- Applies to desktop dependency / core downloads, update checks, plugin metadata, and Harness and plugin subprocesses; desktop requests and plugin installs apply immediately, the Harness service process applies after the next start.
- Leave empty to inherit system/environment settings. HTTP(S) proxies also apply to requests inside Harness; SOCKS5 / SOCKS5H only covers desktop requests and curl, git, pnpm subprocesses, while model APIs, MCP, plugin market, and plugin-initiated requests inside Harness connect directly.
- SOCKS5H resolves destination names through the proxy; loopback connections stay direct.

## Runtime

Windows startup failures show a native dialog with the underlying error. For `STARTUP_LOW_INTEGRITY`:

- The process runs below Medium integrity and cannot write normal user data; updates can inherit a folder's Low label.
- Inspect the folder and executable with `icacls`. Restore a trusted installation to Medium, or reinstall into a normal folder.
- Running as administrator does not remove the Low-label restriction. Keep sessions and `DSH_HOME` unchanged.

| Current baseline | Version |
| --- | --- |
| Minimum supported core | `0.3.0-rc.1`; only the 0.3 series is supported and not every plugin is guaranteed compatible |

No fixed "recommended core" is declared; offline bundles pick the newest compatible stable release from [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg). Older cores are no longer supported. Earlier compatibility records describe history, not the current support range.

- Core and preset selection follow the [resource manifest](<./apps/desktop/src-tauri/resources/manifest.jsonc>) and declared plugin version ranges, not a promise of compatibility with arbitrary latest upstream releases. Cores support ASAR archives (default) and local npm directories; switch in **Configuration → Core**.
- CLI integration is enabled by default in release: Windows / macOS / Linux update PATH automatically. Reopen your terminal; other shells may still need manual setup.

## Community

<table>
  <tr>
    <td align="center"><img src="./docs/images/community/qq.png" width="180" height="180" alt="QQ group QR code" /><br /><strong>QQ Group</strong></td>
    <td align="center"><img src="./docs/images/community/wechat.png" width="180" height="180" alt="WeChat group QR code" /><br /><strong>WeChat Group (full, add me on WeChat first) →</strong></td>
    <td align="center"><img src="./docs/images/community/wechat-hairy.png" width="180" height="180" alt="WeChat QR code" /><br /><strong>WeChat</strong></td>
  </tr>
</table>

## Development

See the [online development docs](https://dshtauri.mintlify.site/en/development/setup) ([project structure](https://dshtauri.mintlify.site/en/development/project-structure), [testing](https://dshtauri.mintlify.site/en/development/testing), and [release](https://dshtauri.mintlify.site/en/development/release)). Feature details are in the [online docs](https://dshtauri.mintlify.site).

## Notes

> [!WARNING]
> **Developer preview** — upstream `dsh` evolves quickly and may introduce breaking changes; check compatibility before upgrading.

> [!NOTE]
> **Security** — `dsh` can execute code locally. For learning / research / testing only; run it in a trusted, isolated environment.

## Community Picks

- [dsh-tauri-notify-webhook](https://github.com/iuuuuuuuu/dsh-tauri-notify-webhook) - Forward notifications to webhook, email (SMTP) or pushplus when a task stops abnormally or finishes by @iuuuuuuuu
- [dsh-pdf-reader](https://github.com/SkanderBog/dsh-pdf-reader) - Page-by-page PDF reading, local OCR, citations, search and visual cropping by @SkanderBog
- [dsh-context-manager](https://github.com/SkanderBog/dsh-context-manager) - Review context before applying, and choose per full-history group to keep, summarize or omit earlier content by @SkanderBog
- [@ryuu-64/dsh-find-all](https://github.com/Ryuu-64/dsh-find-all) - Ctrl+F in the current conversation to find saved history by @Ryuu-64

## Related

- [deepseek-harness](https://github.com/deepseek-ai/deepseek-harness) — upstream `dsh` agent platform
- [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg) — prebuilt Harness distributions and download source
- [electron-rs](https://github.com/hairyf/electron-rs) · [tauri-runtime-electron](https://github.com/hairyf/tauri-runtime-electron) — Electron Rust and the Electron runtime for Tauri 2
- [dsh-pet-lite](https://github.com/hairyf/dsh-pet-lite) · [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) · [dsh-pet-component](https://github.com/dsh-tauri/dsh-pet-component) — pet plugin, assets and renderer
- [dsh-plugin-codex-pets](https://github.com/Skylarking/dsh-plugin-codex-pets) · [BongoCat](https://github.com/ayangweb/BongoCat) · [dsh-dafeiyu](https://github.com/QCYTSN/dsh-dafeiyu) · [codex-to-dsh-pet](https://github.com/Signalight/codex-to-dsh-pet) — pet reference projects

## Contributors

![Contributors](https://contrib.rocks/image?repo=dsh-tauri/deepseek-harness-desktop)

## License

[MIT](<./LICENSE>) with a [Non-Commercial Condition](<./LICENSE.details>) © deepseek-harness-desktop contributors
