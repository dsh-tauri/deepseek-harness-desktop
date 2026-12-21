<p align="center">
  <a href="https://github.com/dsh-tauri/deepseek-harness-desktop">
    <img src="public/logo.svg" width="96" alt="DeepSeek Harness Tauri Desktop" />
  </a>
</p>

<h1 align="center">DeepSeek Harness Tauri Desktop</h1>

<p align="center">
  데스크톱에서 <a href="https://github.com/deepseek-ai/deepseek-harness">DeepSeek Harness</a>를 실행하세요 —<br />
  Node.js, pnpm, Docker를 수동으로 설정할 필요가 없습니다. 일반 설치 시 첫 실행에서 네트워크를 통한 초기화가 필요할 수 있습니다.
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
  <img src="https://img.shields.io/badge/DSH-%3E%3D0.3.0--alpha.1-4d6bfe" alt="Recommended DSH 0.3.0-alpha.1"  />
  <img src="https://img.shields.io/github/license/dsh-tauri/deepseek-harness-desktop" alt="MIT License" />
  <br>
  <img src="https://img.shields.io/github/downloads/dsh-tauri/deepseek-harness-desktop/total?&label=downloads&color=4D6BFE" alt="Downloads" />
  <img src="https://img.shields.io/github/stars/dsh-tauri/deepseek-harness-desktop?&label=stars&color=4D6BFE" alt="Stars" />
  <img src="https://img.shields.io/github/contributors/dsh-tauri/deepseek-harness-desktop?&label=contributors&color=4D6BFE" alt="Contributors" />
  <img src="https://img.shields.io/github/commit-activity/m/dsh-tauri/deepseek-harness-desktop?&label=commits&color=4D6BFE" alt="Commit activity" />
</p>

<p align="center">
  <samp><a href="https://dshtauri.mintlify.site/en/installation">Download</a> · <a href="./README.en.md">English</a> · <a href="./README.es.md">Español</a> · <a href="./README.ru.md">Русский</a> · <strong>한국어</strong> · <a href="https://dshtauri.mintlify.site">Docs</a> · <a href="./README.md">中文</a></samp>
</p>

<p align="center">
  <a href="https://trendshift.io/developers/13307?utm_source=developer-badge&amp;utm_medium=badge&amp;utm_campaign=badge-developer-13307" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/developers/13307" alt="hairyf | Trendshift" width="250" height="55"/></a>
  <a href="https://trendshift.io/repositories/151676?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-151676" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/151676/daily?language=Rust" alt="dsh-tauri%2Fdeepseek-harness-desktop | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <img src="./docs/images/hero-en.png" width="100%" alt="DSH Desktop banner" />
</p>

## 기능

- 🪶 **네이티브 데스크톱** — Rust와 Tauri 2 명령·ACL 계층, 창과 UI는 설치 패키지에 포함된 Electron / Chromium 런타임(`tauri-runtime-electron`)이 렌더링하며, 프런트엔드는 React 19 + HeroUI 3입니다.
- 🔄 **런타임 및 코어 관리** — 호환되는 로컬 도구 체인을 재사용하고, 없으면 관리 대상 npm·pnpm·Harness 코어를 준비합니다. Electron 런타임이 Node를 함께 제공하므로 Node를 따로 다운로드하지 않습니다. 코어 버전 전환, ASAR / 디렉터리 형식 전환, 관리 대상 의존성 루트 이전, 로컬 CLI 코어 업데이트를 지원합니다.
- 🧩 **플러그인 관리** — 내장 플러그인 9개, 로컬 디렉터리 설치, 내장 플러그인 비활성화, 커뮤니티 플러그인 설치·업그레이드·제거, 오류 상세, 프리셋 관리를 지원합니다.
- 🗂️ **프로필 구성** — 프로필별로 플러그인과 설정을 분리하고 프로필 데이터 이전, 백업, 복제, 복원을 지원합니다.
- 💽 **데이터 디렉터리** — **구성 → 데이터**에서 `$DSH_HOME`을 확인, 이전, 롤백할 수 있으며 프로필 백업과 전체 복구 아카이브 내보내기를 제공합니다.
- ⌨️ **CLI 통합** — 관리형 shim으로 `dsh` / `pnpm` 명령을 제공하며, 필요 시 설치 패키지의 Electron 런타임이 Node 모드로 실행합니다. 전역 npm 코어 설치가 아닙니다.
- 🖥️ **모델 구성** — 내장 모델 플러그인이 공급자, 모델, 매개변수를 구성하고 엔드포인트 기능을 자동으로 채웁니다.
- 🌐 **원격 SSH** — 내장 Remote 플러그인이 SSH 원격 머신의 연결·테스트·원클릭 설치·플러그인 / 스킬 동기화를 관리합니다.
- 🔔 **네이티브 알림** — 턴 완료, 권한 승인, 질문에 대한 시스템 알림을 제공하며 알림에서 승인하고 클릭해 세션으로 돌아갈 수 있습니다.
- 🎨 **개인화** — 8가지 색상 팔레트, 로컬 UI 배율 조정, 터미널 모드, 불투명도 조절, 선택적 반투명 블러 효과를 제공합니다.

## 내장 플러그인

데스크톱 리소스와 함께 배포되며 시작 시 자동으로 확인·복구되는 자체 개발 플러그인입니다. 현재 목록은 [manifest.jsonc](<./apps/desktop/src-tauri/resources/manifest.jsonc>)의 `plugins.built-in`을 따릅니다:

- [DSH Tailwind](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-taiwind) — 모든 플러그인 클라이언트 패키지에서 컴파일되는 공유 Tailwind CSS 계층
- [DSH Tauri](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri) — 데스크톱 브리지, 네이티브 기능, 패널 진입점
- [DSH Tauri UI](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-ui) — 데스크톱 설정 사이드바, 설정 섹션, 공유 UI 컴포넌트
- [DSH Unified Model](https://github.com/undsh/dsh-unified-model) — 변형 태그, 배율, 추론 강도 슬라이더를 제공하는 모델 우선 통합 모델 선택기
- [DSH Unified Provider](https://github.com/undsh/dsh-unified-provider) — 사용자 지정 게이트웨이, 모델 검색, 음성 인식을 지원하는 모델 공급자 관리
- [DSH Tauri Archive](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-archive) — 대화 보관과 복원
- [DSH Tauri Model](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-model) — 모델 공급자, 모델, 매개변수 구성
- [DSH Tauri Remote](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-remote) — SSH 원격 Harness 연결, 플러그인 / 스킬 동기화, 원격 코어 관리
- [DSH Tauri Notification](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-notification) — 네이티브 알림과 관련 동작

## 선택적 프리셋

첫 실행 마법사가 다음 커뮤니티 프리셋을 제공하며, **구성 → 플러그인 → 프리셋 열기**에서 다시 열 수 있습니다. `checked`가 사전 선택의 유일한 기준이고 `recommended`는 "추천" 표시만 결정합니다:

| 프리셋 | 설명 | 첫 실행 |
| --- | --- | --- |
| [DSH NearToken](https://github.com/HuanLinOTO/dsh-neartoken) | New API 사이트를 DSH 모델 공급자로 연결 | 추천, 기본 선택 |
| [DSH Better Sidebar](https://github.com/omdsh-dev/DSH-better-sidebar) | 세션별 오른쪽 편집기 사이드바 | 추천, 기본 선택 |
| [DSH Rewind](https://github.com/SiriLee/dsh-rewind) | 대화 되감기와 작업 공간 백업 | 추천, 기본 선택 |
| [DSH Niubash](https://github.com/hairyf/dsh-niub) | Windows에서 pwsh를 숨기고 네이티브 Bash 도구 제공 (Windows 전용) | 추천, 기본 선택 |
| [DS Bot](https://github.com/Fei-Craft/DS-Bot) | 상시 온라인 봇 팀, 봇 간 메시지와 그룹 채팅 | 추천, 미선택 |
| [DSH Harness Remote](https://github.com/liguobao/ds-harness-remote) | 웹과 모바일 클라이언트용 종단 간 암호화 P2P / 릴레이 원격 액세스 | 추천, 미선택 |
| [DSH Office Kit](https://github.com/hairyf/dsh-office-kit) | Office 문서, PDF, 프레젠테이션, 스프레드시트 | 추천, 미선택 |
| [DSH Third Kernel](https://github.com/hairyf/dsh-third-kernel) | 로컬 Codex, Claude Code, Antigravity (agy) 커널을 연결하고 자동 감지, 원클릭 설치/업데이트, 로그인 안내, 네이티브 모델 및 추론 강도 전환 지원 | 선택 |
| [DSH Pet Lite](https://github.com/hairyf/dsh-pet-lite) | 가벼운 데스크톱 펫 플러그인 | 선택 |
| [DSH IM](https://github.com/xmanrui/dsh-im) | IM 채널과 봇 관리 (9개 채널) | 선택 |
| [DSH Market](https://github.com/dsh-market/dsh-market) | 커뮤니티 플러그인 마켓 | 선택 |
| [DSH GenUI](https://github.com/omdsh-dev/dsh-genui) | 응답 안에 레이아웃, 차트, 양식 등 상호작용 UI 렌더링 | 선택 |
| [DSH Context](https://github.com/bowenliang123/dsh-context) | 컨텍스트 시각화 및 관리 | 선택 |
| [Billion Context](https://github.com/ranxianglei/billion-context) | 컨텍스트 압축과 기록 복원 | 선택 |

프리셋은 내장 플러그인 수에 포함되지 않으며, 사용 가능한 버전은 매니페스트에 선언된 코어 호환 범위를 따릅니다. 기본 프로필은 공식 플러그인 마켓과 기본 인덱스를 활성화합니다. 프리셋 추가나 업데이트는 [Issues](https://github.com/dsh-tauri/deepseek-harness-desktop/issues)를 통해 요청하세요.

## 빠른 시작

[Releases](https://github.com/dsh-tauri/deepseek-harness-desktop/releases)에서 사용 중인 플랫폼과 아키텍처에 맞는 설치 프로그램을 다운로드하세요:

| 플랫폼 | 요구 사항 | 설치 프로그램 |
| --- | --- | --- |
| Windows | Windows 10+; x64 / ARM64 (내장 Chromium 런타임) | `_x64-setup.exe` / `_x64_en-US.msi`, `_arm64-setup.exe` / `_arm64_en-US.msi` |
| macOS | macOS 12+; Intel / Apple Silicon | `_x64.dmg` / `_aarch64.dmg` |
| Linux | x64 / ARM64; 내장 Chromium 런타임; glibc 2.35 상한 (Ubuntu 22.04 빌드) | `.AppImage` / `.deb` |

macOS에서는 Homebrew로도 설치할 수 있습니다:

```bash
brew install dsh-tauri/desktop/deepseek-harness
```

Fedora 43+(x64 / ARM64)에서는 Copr 저장소로 설치할 수 있습니다. 업데이트는 `dnf upgrade`로 받으며 앱 내 업데이트는 비활성화됩니다. 프리릴리스를 쓰려면 `dsh-tauri-beta`를 설치하세요(`dsh-tauri`와 동시에 설치할 수 없으며 `sudo dnf swap dsh-tauri dsh-tauri-beta`로 전환합니다):

```bash
sudo dnf copr enable fairyband/dsh-tauri
sudo dnf install dsh-tauri        # 정식 버전
```

- 일반 설치 프로그램은 첫 실행 시 누락된 npm, pnpm, 코어 구성 요소를 다운로드하기 위해 네트워크가 필요합니다. Node는 설치 패키지의 Electron 런타임이 제공하며 더 이상 따로 다운로드하지 않습니다. Git 기능을 사용하려면 Git을 실행할 수 있어야 합니다.
- 이름에 `Bundle` 접미사가 있는 파일은 오프라인 설치 프로그램이며(`_Bundle_*.exe`, `_Bundle_*.deb`, 두 종류의 `_Bundle_*.dmg`) npm, pnpm, 패키징된 dsh 코어를 포함합니다. Git은 시스템 설치 또는 선택적 번들 MinGit이 필요합니다.
- UOS 20 / Debian 10(glibc 2.28, OpenSSL 1.1) x64 사용자는 `_amd64-glibc228.deb`를 받으세요. 이 빌드는 앱 내 자동 업데이트가 꺼져 있어 같은 호환 패키지를 다시 받아 업그레이드합니다.
- 로컬 실행이 완전한 오프라인 실행을 의미하지는 않습니다. 모델 서비스, 플러그인 설치, 업데이트, 사전 설정된 펫 미디어는 여전히 네트워크를 사용할 수 있습니다.
- Linux 화면 표시, Wayland, AppImage, 권한 문제의 해결 방법은 [설치 및 문제 해결 문서](https://dshtauri.mintlify.site/en/help/troubleshooting)를 참고하세요.

### 데스크톱 프록시

- **구성 → 환경 → 프록시 URL**에서 HTTP, HTTPS, SOCKS5 또는 SOCKS5H 프록시를 설정하세요.
- 데스크톱 의존성 / 코어 다운로드, 업데이트 확인, 플러그인 메타데이터, Harness와 플러그인 하위 프로세스에 적용됩니다. 데스크톱 요청과 플러그인 설치는 즉시, Harness 서비스 프로세스는 다음 시작 시 적용됩니다.
- 비워 두면 시스템 / 환경 설정을 따릅니다. HTTP(S) 프록시는 Harness 내 요청에도 적용되며, SOCKS5 / SOCKS5H는 데스크톱 요청과 curl·git·pnpm 하위 프로세스에만 적용되고 Harness 내 모델 API, MCP, 플러그인 마켓, 플러그인 자체 요청은 직접 연결됩니다.
- SOCKS5H는 프록시를 통해 대상 이름을 해석하며, 루프백 연결은 계속 직접 연결됩니다.

## 런타임

Windows에서 시작에 실패하면 네이티브 대화 상자에 원인 오류가 표시됩니다. `STARTUP_LOW_INTEGRITY`가 발생한 경우:

- 프로세스가 Medium보다 낮은 무결성 수준으로 실행되어 일반 사용자 데이터를 쓸 수 없는 상태입니다. 업데이트 시 폴더의 Low 레이블을 상속할 수 있습니다.
- `icacls`로 폴더와 실행 파일을 확인하세요. 신뢰할 수 있는 설치의 무결성 수준을 Medium으로 복원하거나, 일반 폴더에 다시 설치하세요.
- 관리자 권한으로 실행해도 Low 레이블 제한은 해제되지 않습니다. 세션과 `DSH_HOME`은 변경하지 마세요.

| 현재 기준 | 버전 |
| --- | --- |
| 지원하는 최소 코어 | `0.3.0-alpha.1`; 0.3 계열만 지원하며 모든 플러그인의 호환성을 보장하지는 않음 |

고정된 "권장 코어"는 더 이상 선언하지 않으며, 오프라인 번들은 [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg)의 최신 호환 안정 릴리스를 사용합니다. 이전 코어는 더 이상 지원하지 않습니다. 과거의 호환성 기록은 이력을 나타낼 뿐, 현재 지원 범위를 의미하지 않습니다.

- 코어와 프리셋 선택은 [리소스 매니페스트](<./apps/desktop/src-tauri/resources/manifest.jsonc>)와 플러그인에 선언된 버전 범위를 따릅니다. 임의의 최신 업스트림 릴리스와의 호환성을 보장하는 것은 아닙니다. 코어는 ASAR 아카이브(기본)와 로컬 npm 디렉터리 형식을 지원하며 **구성 → 코어**에서 전환합니다.
- 정식 릴리스에서는 CLI 통합이 기본으로 활성화됩니다. Windows / macOS / Linux에서 PATH가 자동으로 업데이트됩니다. 터미널을 다시 여세요. 다른 셸은 여전히 수동 설정이 필요할 수 있습니다.

## 커뮤니티

<table>
  <tr>
    <td align="center"><img src="./docs/images/community/qq.png" width="180" height="180" alt="QQ group QR code" /><br /><strong>QQ 그룹</strong></td>
    <td align="center"><img src="./docs/images/community/wechat.png" width="180" height="180" alt="WeChat group QR code" /><br /><strong>WeChat 그룹 (정원 마감, 먼저 WeChat에서 저를 추가하세요) →</strong></td>
    <td align="center"><img src="./docs/images/community/wechat-hairy.png" width="180" height="180" alt="WeChat QR code" /><br /><strong>WeChat</strong></td>
  </tr>
</table>

## 개발

[온라인 개발 문서](https://dshtauri.mintlify.site/en/development/setup)([프로젝트 구조](https://dshtauri.mintlify.site/en/development/project-structure), [테스트](https://dshtauri.mintlify.site/en/development/testing), [릴리스](https://dshtauri.mintlify.site/en/development/release))를 참고하세요. 기능별 세부 사항은 [온라인 문서](https://dshtauri.mintlify.site)에서 확인할 수 있습니다.

## 참고 사항

> [!WARNING]
> **개발자 프리뷰** — 업스트림 `dsh`는 빠르게 발전하고 있어 호환성을 깨는 변경이 도입될 수 있습니다. 업그레이드 전에 호환성을 확인하세요.

> [!NOTE]
> **보안** — `dsh`는 로컬에서 코드를 실행할 수 있습니다. 학습 / 연구 / 테스트 용도로만 사용하고, 신뢰할 수 있는 격리된 환경에서 실행하세요.

## 커뮤니티 추천

- [dsh-tauri-notify-webhook](https://github.com/iuuuuuuuu/dsh-tauri-notify-webhook) - 작업이 비정상적으로 중단되거나 완료되면 webhook, 이메일(SMTP), pushplus로 알림 전달 · 제작: @iuuuuuuuu
- [dsh-pdf-reader](https://github.com/SkanderBog/dsh-pdf-reader) - 페이지별 PDF 읽기, 로컬 OCR, 인용, 검색, 시각적 자르기 · 제작: @SkanderBog
- [dsh-context-manager](https://github.com/SkanderBog/dsh-context-manager) - 적용 전 컨텍스트를 검토하고, 전체 기록 그룹별로 이전 내용을 유지, 요약 또는 생략할지 선택 · 제작: @SkanderBog
- [@ryuu-64/dsh-find-all](https://github.com/Ryuu-64/dsh-find-all) - 현재 대화에서 Ctrl+F로 저장된 기록 검색 · 제작: @Ryuu-64

## 관련 프로젝트

- [deepseek-harness](https://github.com/deepseek-ai/deepseek-harness) — 업스트림 `dsh` 에이전트 플랫폼
- [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg) — 사전 빌드된 Harness 배포판과 다운로드 소스
- [electron-rs](https://github.com/hairyf/electron-rs) · [tauri-runtime-electron](https://github.com/hairyf/tauri-runtime-electron) — Electron Rust 및 Tauri 2용 Electron 런타임
- [dsh-pet-lite](https://github.com/hairyf/dsh-pet-lite) · [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) · [dsh-pet-component](https://github.com/dsh-tauri/dsh-pet-component) — 펫 플러그인, 리소스와 렌더러
- [dsh-plugin-codex-pets](https://github.com/Skylarking/dsh-plugin-codex-pets) · [BongoCat](https://github.com/ayangweb/BongoCat) · [dsh-dafeiyu](https://github.com/QCYTSN/dsh-dafeiyu) · [codex-to-dsh-pet](https://github.com/Signalight/codex-to-dsh-pet) — 펫 참고 프로젝트

## 기여자

![Contributors](https://contrib.rocks/image?repo=dsh-tauri/deepseek-harness-desktop)

## 라이선스

[MIT](<./LICENSE>)에 [비상업적 이용 조건](<./LICENSE.details>)이 추가로 적용됩니다. © deepseek-harness-desktop contributors
