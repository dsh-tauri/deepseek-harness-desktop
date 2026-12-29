<p align="center">
  <a href="https://github.com/dsh-tauri/deepseek-harness-desktop">
    <img src="public/logo.svg" width="96" alt="DeepSeek Harness Tauri Desktop" />
  </a>
</p>

<h1 align="center">DeepSeek Harness Tauri Desktop</h1>

<p align="center">
  Ejecutá <a href="https://github.com/deepseek-ai/deepseek-harness">DeepSeek Harness</a> en tu escritorio —<br />
  sin configurar Node.js, pnpm ni Docker manualmente; las instalaciones normales pueden necesitar red al iniciar.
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
  <img src="https://img.shields.io/badge/DSH-%3E%3D0.4.0--rc.1-4d6bfe" alt="DSH mínimo 0.4.0-rc.1"  />
  <img src="https://img.shields.io/github/license/dsh-tauri/deepseek-harness-desktop" alt="MIT License" />
  <br>
  <img src="https://img.shields.io/github/downloads/dsh-tauri/deepseek-harness-desktop/total?&label=downloads&color=4D6BFE" alt="Downloads" />
  <img src="https://img.shields.io/github/stars/dsh-tauri/deepseek-harness-desktop?&label=stars&color=4D6BFE" alt="Stars" />
  <img src="https://img.shields.io/github/contributors/dsh-tauri/deepseek-harness-desktop?&label=contributors&color=4D6BFE" alt="Contributors" />
  <img src="https://img.shields.io/github/commit-activity/m/dsh-tauri/deepseek-harness-desktop?&label=commits&color=4D6BFE" alt="Commit activity" />
</p>

<p align="center">
  <samp><a href="https://dshtauri.mintlify.site/en/installation">Descargar</a> · <a href="./README.en.md">English</a> · <strong>Español</strong> · <a href="./README.ru.md">Русский</a> · <a href="./README.ko.md">한국어</a> · <a href="https://dshtauri.mintlify.site">Documentación</a> · <a href="./README.md">中文</a></samp>
</p>

<p align="center">
  <a href="https://trendshift.io/developers/13307?utm_source=developer-badge&amp;utm_medium=badge&amp;utm_campaign=badge-developer-13307" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/developers/13307" alt="hairyf | Trendshift" width="250" height="55"/></a>
  <a href="https://trendshift.io/repositories/151676?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-151676" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/151676/daily?language=Rust" alt="dsh-tauri%2Fdeepseek-harness-desktop | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <img src="./docs/images/hero-en.png" width="100%" alt="Banner de DSH Desktop" />
</p>

## Características

- 🪶 **Escritorio nativo** — Rust con comandos y ACL de Tauri 2; las ventanas y la interfaz se renderizan con el runtime Electron / Chromium integrado (`tauri-runtime-electron`), con React 19 + HeroUI 3 en el frontend.
- 🔄 **Gestión del runtime y del núcleo** — Reutiliza toolchains locales compatibles y prepara npm, pnpm y el núcleo de Harness administrados cuando faltan. El runtime Electron también aporta Node, sin descarga independiente de Node. Permite cambiar versión del núcleo, formato ASAR / directorio, migrar la raíz de dependencias y actualizar núcleos CLI locales.
- 🧩 **Gestión de plugins** — 8 plugins integrados; instalación desde directorios locales, desactivación de integrados, plugins comunitarios, actualizaciones, eliminación, errores y gestión de presets.
- 🗂️ **Configuración por perfiles** — Separá plugins y ajustes, con migración de datos del perfil, backup, clonado y restauración.
- 💽 **Directorio de datos** — Consultá, migrá o revertí `$DSH_HOME` en **Configuración → Datos**, con backups de perfil y exportación de archivo de recuperación completo.
- ⌨️ **Integración con la terminal** — Comandos `dsh` / `pnpm` mediante shims administrados; el runtime Electron incluido se ejecuta en modo Node cuando hace falta, no es una instalación global del núcleo por npm.
- 🖥️ **Configuración de modelos** — El plugin integrado administra proveedores, modelos y parámetros, y completa capacidades del endpoint.
- 🌐 **SSH remoto** — El plugin Remote integrado gestiona conexiones SSH, pruebas, instalación en un clic y sincronización de plugins / skills en máquinas remotas.
- 🔔 **Notificaciones nativas** — Notificaciones del sistema al completar turnos, aprobaciones y preguntas, con acción de aprobar y foco al hacer clic.
- 🎨 **Personalización** — 8 paletas, escala de interfaz local, modo terminal, opacidad ajustable y desenfoque esmerilado opcional.

## Plugins integrados

Plugins propios distribuidos con los recursos del escritorio, verificados y reparados al iniciar; la lista vigente sigue `plugins.built-in` de [manifest.jsonc](<./apps/desktop/src-tauri/resources/manifest.jsonc>):

- [DSH Tailwind](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-taiwind) — Capa compartida de Tailwind CSS compilada desde todos los paquetes cliente de plugins
- [DSH Tauri](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri) — Puente del escritorio, funciones nativas y entrada de paneles
- [DSH Tauri UI](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-ui) — Barra lateral de ajustes del escritorio, secciones y componentes UI compartidos
- [DSH Unified Provider](https://github.com/undsh/dsh-unified-provider) — Gestiona proveedores de modelos con pasarelas personalizadas, descubrimiento de modelos y reconocimiento de voz
- [DSH Tauri Archive](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-archive) — Archivo y restauración de chats
- [DSH Tauri Model](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-model) — Proveedores, modelos y parámetros
- [DSH Tauri Remote](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-remote) — Conexiones SSH a Harness remoto, sincronización de plugins / skills y gestión de núcleos remotos
- [DSH Tauri Notification](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-notification) — Notificaciones nativas y acciones

## Preajustes opcionales

El asistente inicial ofrece estos presets comunitarios, y se reabren desde **Configuración → Plugins → Abrir presets**. `checked` es la única fuente de preselección; `recommended` solo controla la etiqueta «Recomendado»:

| Preset | Descripción | Asistente inicial |
| --- | --- | --- |
| [DSH NearToken](https://github.com/HuanLinOTO/dsh-neartoken) | Conecta un sitio New API como proveedor de modelos de DSH | Recomendado, preseleccionado |
| [DSH Better Sidebar](https://github.com/omdsh-dev/DSH-better-sidebar) | Barra lateral derecha del editor por sesión | Recomendado, preseleccionado |
| [DSH Rewind](https://github.com/SiriLee/dsh-rewind) | Retroceso de conversación y backups del workspace | Recomendado, preseleccionado |
| [DSH Niubash](https://github.com/hairyf/dsh-niub) | Oculta pwsh en Windows y añade una herramienta Bash nativa (solo Windows) | Recomendado, preseleccionado |
| [DS Bot](https://github.com/Fei-Craft/DS-Bot) | Equipo de bots permanente con mensajes entre bots y chats grupales | Recomendado, no preseleccionado |
| [DSH Harness Remote](https://github.com/liguobao/ds-harness-remote) | Acceso remoto P2P / retransmisión cifrado de extremo a extremo para web y móvil | Recomendado, no preseleccionado |
| [DSH Office Kit](https://github.com/hairyf/dsh-office-kit) | Documentos de Office, PDF, presentaciones y hojas de cálculo | Recomendado, no preseleccionado |
| [DSH Third Kernel](https://github.com/hairyf/dsh-third-kernel) | Usa los núcleos locales Codex, Claude Code y Antigravity (agy) con detección automática, instalación/actualización con un clic, inicio de sesión guiado y cambio nativo de modelo y razonamiento | Opcional |
| [DSH Pet Lite](https://github.com/hairyf/dsh-pet-lite) | Plugin de mascota de escritorio ligero | Opcional |
| [DSH IM](https://github.com/xmanrui/dsh-im) | Canales IM y gestión de bots (9 canales) | Opcional |
| [DSH Market](https://github.com/dsh-market/dsh-market) | Mercado de plugins comunitarios | Opcional |
| [DSH GenUI](https://github.com/omdsh-dev/dsh-genui) | Renderiza diseños, gráficos, formularios y más en las respuestas | Opcional |
| [DSH Context](https://github.com/bowenliang123/dsh-context) | Visualización y gestión del contexto | Opcional |
| [DSH Free Search](https://github.com/DDDMUC/dsh-free-search) | Búsqueda web gratuita para DeepSeek Harness con 39 motores integrados (21 sin clave + 18 con clave), enrutamiento automático y conmutación por error, búsqueda de imágenes y académica, interfaz web de configuración y servidor MCP independiente. | Recomendado, no preseleccionado |

Los presets no cuentan como plugins integrados; las versiones disponibles siguen los rangos de compatibilidad con el núcleo declarados en el manifiesto. El perfil predeterminado habilita el mercado oficial de plugins con su índice predeterminado. Pedí presets nuevos o actualizados mediante [Issues](https://github.com/dsh-tauri/deepseek-harness-desktop/issues).

## Inicio rápido

Descargá el instalador de tu plataforma y arquitectura desde [Releases](https://github.com/dsh-tauri/deepseek-harness-desktop/releases):

| Plataforma | Requisitos | Instalador |
| --- | --- | --- |
| Windows | Windows 10+; x64 / ARM64 (runtime Chromium integrado) | `_x64-setup.exe` / `_x64_en-US.msi`, `_arm64-setup.exe` / `_arm64_en-US.msi` |
| macOS | macOS 12+; Intel / Apple Silicon | `_x64.dmg` / `_aarch64.dmg` |
| Linux | x64 / ARM64; runtime Chromium integrado; límite glibc 2.35 (compilado en Ubuntu 22.04) | `.AppImage` / `.deb` |

En macOS también podés instalar por Homebrew:

```bash
brew install dsh-tauri/desktop/deepseek-harness
```

En Fedora 43+ (x64 / ARM64) podés instalar desde el repositorio Copr. Las actualizaciones llegan con `dnf upgrade` y la actualización dentro de la app queda desactivada. Para versiones preliminares instalá `dsh-tauri-beta` (es incompatible con `dsh-tauri`; cambiá con `sudo dnf swap dsh-tauri dsh-tauri-beta`):

```bash
sudo dnf copr enable fairyband/dsh-tauri
sudo dnf install dsh-tauri        # estable
```

- Los instaladores normales necesitan red en el primer arranque para descargar npm, pnpm y el núcleo faltantes. Node lo aporta el runtime Electron incluido y ya no se descarga por separado. Las funciones Git necesitan un Git disponible.
- Los nombres con sufijo `Bundle` son instaladores sin conexión (`_Bundle_*.exe`, `_Bundle_*.deb` y dos `_Bundle_*.dmg`), con npm, pnpm y el núcleo dsh empaquetado; Git sigue necesitando instalación del sistema o el MinGit opcional del bundle.
- Para UOS 20 / Debian 10 (glibc 2.28, OpenSSL 1.1) en x64, descargá `_amd64-glibc228.deb`; esa compilación desactiva la actualización automática y se actualiza descargando el mismo paquete compatible.
- Ejecutar localmente no significa estar totalmente sin conexión: modelos, instalación de plugins, actualizaciones y recursos de mascotas predefinidas pueden usar red.
- Para problemas de pantalla, Wayland, AppImage y permisos en Linux, consultá la [documentación de instalación y solución de problemas](https://dshtauri.mintlify.site).

### Proxy del escritorio

- Configurá un proxy HTTP, HTTPS, SOCKS5 o SOCKS5H en **Configuración → Entorno → URL del proxy**.
- Afecta descargas de dependencias / núcleo del escritorio, comprobación de actualizaciones, metadatos de plugins y subprocesos de Harness y plugins; las peticiones del escritorio y la instalación de plugins se aplican de inmediato y el proceso de Harness al siguiente arranque.
- Vacío hereda la configuración del sistema/entorno. Los proxies HTTP(S) también aplican a peticiones dentro de Harness; SOCKS5 / SOCKS5H solo cubre el escritorio y subprocesos curl, git, pnpm, mientras las API de modelos, MCP, mercado de plugins y peticiones propias de plugins dentro de Harness van directo.
- SOCKS5H resuelve los nombres por el proxy; las conexiones de loopback siguen directas.

## Runtime

Windows muestra los errores de inicio en un diálogo nativo. Para `STARTUP_LOW_INTEGRITY`:

- El proceso está por debajo de Medium y no puede escribir datos normales; una actualización puede heredar la etiqueta Low del directorio.
- Revisá el directorio y el ejecutable con `icacls`. Restaurá una instalación confiable a Medium o reinstalá en un directorio normal.
- Ejecutar como administrador no elimina esa restricción. No borres sesiones ni cambies `DSH_HOME`.

| Base actual | Versión |
| --- | --- |
| Núcleo mínimo compatible | `0.4.0-rc.1`; solo serie 0.4 y no garantiza compatibilidad con todos los plugins |

Ya no se declara un «núcleo recomendado» fijo; los bundles sin conexión eligen la última versión estable compatible de [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg). Los núcleos anteriores ya no son compatibles. Los registros previos describen hechos históricos, no el soporte actual.

- La selección del núcleo y los preajustes sigue el [manifiesto de recursos](<./apps/desktop/src-tauri/resources/manifest.jsonc>) y los rangos declarados por los plugins; no garantiza compatibilidad con cualquier nueva versión oficial. Los núcleos admiten archivos ASAR (predeterminado) y directorios npm locales; cambialo en **Configuración → Núcleo**.
- La integración CLI está habilitada por defecto en release: Windows / macOS / Linux actualizan el PATH automáticamente. Reabrí la terminal; otros shells pueden seguir necesitando configuración manual.

## Comunidad

<table>
  <tr>
    <td align="center"><img src="./docs/images/community/qq.png" width="180" height="180" alt="QR del grupo QQ" /><br /><strong>Grupo QQ</strong></td>
    <td align="center"><img src="./docs/images/community/wechat.png" width="180" height="180" alt="QR del grupo WeChat" /><br /><strong>Grupo WeChat (lleno, agregame primero) →</strong></td>
    <td align="center"><img src="./docs/images/community/wechat-hairy.png" width="180" height="180" alt="QR de WeChat" /><br /><strong>WeChat</strong></td>
  </tr>
</table>

## Desarrollo

Consultá la [documentación de desarrollo online](https://dshtauri.mintlify.site/en/development/setup) ([estructura del proyecto](https://dshtauri.mintlify.site/en/development/project-structure), [pruebas](https://dshtauri.mintlify.site/en/development/testing) y [publicación](https://dshtauri.mintlify.site/en/development/release)). Los detalles de funciones están en la [documentación online](https://dshtauri.mintlify.site).

## Notas

> [!WARNING]
> **Vista previa** — el `dsh` oficial evoluciona rápido y puede introducir cambios incompatibles; verificá la compatibilidad antes de actualizar.

> [!NOTE]
> **Seguridad** — `dsh` puede ejecutar código en tu máquina. Solo para aprender / investigar / probar; usalo en un entorno confiable y aislado.

## Recomendaciones de la comunidad

- [dsh-tauri-notify-webhook](https://github.com/iuuuuuuuu/dsh-tauri-notify-webhook) - Reenvía notificaciones a webhook, correo (SMTP) o pushplus cuando una tarea se detiene de forma anormal o finaliza por @iuuuuuuuu
- [dsh-pdf-reader](https://github.com/SkanderBog/dsh-pdf-reader) - Lectura de PDF página por página, OCR local, citas, búsqueda y recorte visual por @SkanderBog
- [dsh-context-manager](https://github.com/SkanderBog/dsh-context-manager) - Revisá el contexto antes de aplicarlo y elegí, por grupo de historial completo, qué conservar, resumir u omitir del contenido anterior por @SkanderBog
- [@ryuu-64/dsh-find-all](https://github.com/Ryuu-64/dsh-find-all) - Ctrl+F en la conversación actual para buscar en el historial guardado por @Ryuu-64

## Relacionados

- [deepseek-harness](https://github.com/deepseek-ai/deepseek-harness) — plataforma agent `dsh` oficial
- [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg) — distribuciones Harness prearmadas y fuente de descarga
- [electron-rs](https://github.com/hairyf/electron-rs) · [tauri-runtime-electron](https://github.com/hairyf/tauri-runtime-electron) — Electron Rust y el runtime Electron para Tauri 2
- [dsh-pet-lite](https://github.com/hairyf/dsh-pet-lite) · [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) · [dsh-pet-component](https://github.com/dsh-tauri/dsh-pet-component) — plugin, recursos y render de mascotas
- [dsh-plugin-codex-pets](https://github.com/Skylarking/dsh-plugin-codex-pets) · [BongoCat](https://github.com/ayangweb/BongoCat) · [dsh-dafeiyu](https://github.com/QCYTSN/dsh-dafeiyu) · [codex-to-dsh-pet](https://github.com/Signalight/codex-to-dsh-pet) — proyectos de referencia de mascotas

## Contributors

![Contributors](https://contrib.rocks/image?repo=dsh-tauri/deepseek-harness-desktop)

## Licencia

[MIT](<./LICENSE>) con [condición no comercial](<./LICENSE.details>) © deepseek-harness-desktop contributors
