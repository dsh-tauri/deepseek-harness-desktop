<p align="center">
  <a href="https://github.com/dsh-tauri/deepseek-harness-desktop">
    <img src="public/logo.svg" width="96" alt="DeepSeek Harness Tauri Desktop" />
  </a>
</p>

<h1 align="center">DeepSeek Harness Tauri Desktop</h1>

<p align="center">
  Запустите <a href="https://github.com/deepseek-ai/deepseek-harness">DeepSeek Harness</a> на своём десктопе —<br />
  без ручной настройки Node.js, pnpm или Docker; стандартной установке при первом запуске может потребоваться инициализация сети.
</p>

<p align="center">
  <img alt="Windows" src="https://img.shields.io/badge/-Windows-blue?style=flat-square&logo=data:image/svg+xml;base64,PHN2ZyB0PSIxNzI2MzA1OTcxMDA2IiBjbGFzcz0iaWNvbiIgdmlld0JveD0iMCAwIDEwMjQgMTAyNCIgdmVyc2lvbj0iMS4xIiB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHAtaWQ9IjE1NDgiIHdpZHRoPSIxMjgiIGhlaWdodD0iMTI4Ij48cGF0aCBkPSJNNTI3LjI3NTU1MTYxIDk2Ljk3MTAzMDEzdjM3My45OTIxMDY2N2g0OTQuNTEzNjE5NzVWMTUuMDI2NzU3NTN6TTUyNy4yNzU1NTE2MSA5MjguMzIzNTA4MTVsNDk0LjUxMzYxOTc1IDgwLjUyMDI4MDQ5di00NTUuNjc3NDcxNjFoLTQ5NC41MTM2MTk3NXpNNC42NzA0NTEzNiA0NzAuODMzNjgyOTdINDIyLjY3Njg1OTI1VjExMC41NjM2ODE5N2wtNDE4LjAwNjQwNzg5IDY5LjI1Nzc5NzUzek00LjY3MDQ1MTM2IDg0Ni43Njc1OTcwM0w0MjIuNjc2ODU5MjUgOTE0Ljg2MDMxMDEzVjU1My4xNjYzMTcwM0g0LjY3MDQ1MTM2eiIgcC1pZD0iMTU0OSIgZmlsbD0iI2ZmZmZmZiI+PC9wYXRoPjwvc3ZnPg==" />
  <img alt="MacOS" src="https://img.shields.io/badge/-MacOS-black?style=flat-square&logo=apple&logoColor=white" />
  <img alt="Linux" src="https://img.shields.io/badge/-Linux-yellow?style=flat-square&logo=linux&logoColor=white" />
</p>

<p align="center">
  <a href="https://github.com/dsh-tauri/deepseek-harness-desktop/releases">
    <img src="https://img.shields.io/github/v/release/dsh-tauri/deepseek-harness-desktop?&label=Release&color=4D6BFE" alt="Релиз" />
  </a>
  <img src="https://img.shields.io/badge/DSH-%3E%3D0.4.0--rc.1-4d6bfe" alt="Минимальный DSH 0.4.0-rc.1" />
  <img src="https://img.shields.io/github/license/dsh-tauri/deepseek-harness-desktop" alt="Лицензия MIT" />
  <br>
  <img src="https://img.shields.io/github/downloads/dsh-tauri/deepseek-harness-desktop/total?&label=downloads&color=4D6BFE" alt="Загрузки" />
  <img src="https://img.shields.io/github/stars/dsh-tauri/deepseek-harness-desktop?&label=stars&color=4D6BFE" alt="Звёзды" />
  <img src="https://img.shields.io/github/contributors/dsh-tauri/deepseek-harness-desktop?&label=contributors&color=4D6BFE" alt="Участники" />
  <img src="https://img.shields.io/github/commit-activity/m/dsh-tauri/deepseek-harness-desktop?&label=commits&color=4D6BFE" alt="Активность коммитов" />
</p>

<p align="center">
  <samp><a href="https://dshtauri.mintlify.site/en/installation">Скачать</a> · <a href="./README.en.md">English</a> · <strong><a href="./README.ru.md">Русский</a></strong> · <a href="./README.es.md">Español</a> · <a href="./README.ko.md">한국어</a> · <a href="https://dshtauri.mintlify.site">Документация</a> · <a href="./README.md">中文</a></samp>
</p>

<p align="center">
  <a href="https://trendshift.io/developers/13307?utm_source=developer-badge&amp;utm_medium=badge&amp;utm_campaign=badge-developer-13307" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/developers/13307" alt="hairyf | Trendshift" width="250" height="55"/></a>
  <a href="https://trendshift.io/repositories/151676?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-151676" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/151676/daily?language=Rust" alt="dsh-tauri%2Fdeepseek-harness-desktop | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <img src="./docs/images/hero-en.png" width="100%" alt="Баннер DSH Desktop"  />
</p>

## Возможности

- 🪶 **Нативный десктоп** — Rust с командами и ACL Tauri 2; окна и интерфейс отрисовывает встроенный Electron / Chromium runtime (`tauri-runtime-electron`), фронтенд — React 19 + HeroUI 3.
- 🔄 **Управление средой выполнения и ядром** — переиспользует совместимые локальные тулчейны и при необходимости готовит управляемые npm, pnpm и ядро Harness. Electron runtime также предоставляет Node, отдельная загрузка Node не нужна. Поддерживает выбор версии ядра, переключение формата ASAR / каталог, перенос корня управляемых зависимостей и обновление локального CLI-ядра.
- 🧩 **Управление плагинами** — 8 встроенных плагинов, установка из локального каталога, отключение встроенных, установка/обновление/удаление плагинов сообщества, детали ошибок и управление пресетами.
- 🗂️ **Конфигурация профилей** — отдельные конфигурации плагинов/настроек с переносом данных профиля, резервным копированием, клонированием и восстановлением.
- 💽 **Каталог данных** — просмотр, перенос и откат `$DSH_HOME` в **Конфигурация → Данные**, а также резервные копии профиля и экспорт полного архива восстановления.
- ⌨️ **Интеграция с CLI** — управляемые команды `dsh` / `pnpm` через shim-обёртки; при необходимости встроенный Electron runtime запускается в режиме Node. Это не глобальная установка ядра через npm.
- 🖥️ **Настройка моделей** — встроенный плагин моделей настраивает провайдеров, модели и параметры и автоматически дополняет возможности эндпоинта.
- 🌐 **Удалённый SSH** — встроенный плагин Remote управляет подключениями по SSH, проверкой, установкой в один клик и синхронизацией плагинов / навыков на удалённых машинах.
- 🔔 **Нативные уведомления** — системные уведомления о завершении хода, запросах разрешений и вопросах с действием «Приблизить» и переходом к сессии по клику.
- 🎨 **Персонализация** — 8 палитр, локальное масштабирование интерфейса, режим терминала, регулируемая прозрачность и необязательное матовое размытие.

## Встроенные плагины

Собственные плагины, поставляемые с ресурсами десктопа и автоматически проверяемые/восстанавливаемые при запуске; актуальный список задаёт `plugins.built-in` в [manifest.jsonc](<./apps/desktop/src-tauri/resources/manifest.jsonc>):

- [DSH Tailwind](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-taiwind) — общий слой Tailwind CSS, собираемый из клиентских пакетов всех плагинов
- [DSH Tauri](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri) — мост десктопа, нативные функции и точки входа панелей
- [DSH Tauri UI](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-ui) — боковая панель настроек десктопа, разделы и общие UI-компоненты
- [DSH Unified Provider](https://github.com/undsh/dsh-unified-provider) — управление провайдерами моделей с пользовательскими шлюзами, обнаружением моделей и распознаванием речи
- [DSH Tauri Archive](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-archive) — архивирование и восстановление чата
- [DSH Tauri Model](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-model) — провайдеры моделей, модели и параметры
- [DSH Tauri Remote](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-remote) — подключения к удалённому Harness по SSH, синхронизация плагинов / навыков и управление удалённым ядром
- [DSH Tauri Notification](https://dshtauri.mintlify.site/en/built-in-plugins/dsh-tauri-notification) — нативные уведомления и действия

## Необязательные пресеты

Мастер первого запуска предлагает эти пресеты сообщества; их можно снова открыть в **Конфигурация → Плагины → Открыть пресеты**. `checked` — единственный источник предвыбора, `recommended` управляет только меткой «Рекомендуется»:

| Пресет | Описание | Первый запуск |
| --- | --- | --- |
| [DSH NearToken](https://github.com/HuanLinOTO/dsh-neartoken) | Подключить сайт New API как провайдера моделей DSH | Рекомендуется, выбран |
| [DSH Better Sidebar](https://github.com/omdsh-dev/DSH-better-sidebar) | Правая боковая панель редактора для каждой сессии | Рекомендуется, выбран |
| [DSH Rewind](https://github.com/SiriLee/dsh-rewind) | Откат диалога и резервные копии рабочей области | Рекомендуется, выбран |
| [DSH Niubash](https://github.com/hairyf/dsh-niub) | Скрыть pwsh в Windows и добавить нативный инструмент Bash (только Windows) | Рекомендуется, выбран |
| [DS Bot](https://github.com/Fei-Craft/DS-Bot) | Долгоживущая команда ботов с сообщениями между ботами и групповыми чатами | Рекомендуется, не выбран |
| [DSH Harness Remote](https://github.com/liguobao/ds-harness-remote) | Удалённый доступ P2P / ретрансляция со сквозным шифрованием для веб- и мобильных клиентов | Рекомендуется, не выбран |
| [DSH Office Kit](https://github.com/hairyf/dsh-office-kit) | Офисные документы, PDF, презентации и таблицы | Рекомендуется, не выбран |
| [DSH Third Kernel](https://github.com/hairyf/dsh-third-kernel) | Подключение локальных ядер Codex, Claude Code и Antigravity (agy) с автоопределением, установкой/обновлением в один клик, пошаговым входом и переключением модели и глубины рассуждений | Необязательно |
| [DSH Pet Lite](https://github.com/hairyf/dsh-pet-lite) | Лёгкий плагин питомца на рабочем столе | Необязательно |
| [DSH IM](https://github.com/xmanrui/dsh-im) | IM-каналы и управление ботами (9 каналов) | Необязательно |
| [DSH Market](https://github.com/dsh-market/dsh-market) | Магазин плагинов сообщества | Необязательно |
| [DSH GenUI](https://github.com/omdsh-dev/dsh-genui) | Интерактивные макеты, графики, формы и другое в ответах | Необязательно |
| [DSH Context](https://github.com/bowenliang123/dsh-context) | Визуализация и управление контекстом | Необязательно |
| [DSH Free Search](https://github.com/DDDMUC/dsh-free-search) | Бесплатный веб-поиск для DeepSeek Harness: 39 встроенных движков (21 без ключа и 18 с ключом), автоматическая маршрутизация и резервное переключение, поиск изображений и научных статей, веб-интерфейс настроек и автономный MCP-сервер. | Рекомендуется, не выбран |

Пресеты не входят в число встроенных плагинов; доступные версии определяются диапазонами совместимости с ядром из манифеста. Профиль по умолчанию включает официальный магазин плагинов с индексом по умолчанию. Запросите новые или обновлённые пресеты через [Issues](https://github.com/dsh-tauri/deepseek-harness-desktop/issues).

## Быстрый старт

Скачайте установщик для вашей платформы и архитектуры на странице [Releases](https://github.com/dsh-tauri/deepseek-harness-desktop/releases):

| Платформа | Требования | Установщик |
| --- | --- | --- |
| Windows | Windows 10+; x64 / ARM64 (встроенный Chromium runtime) | `_x64-setup.exe` / `_x64_en-US.msi`, `_arm64-setup.exe` / `_arm64_en-US.msi` |
| macOS | macOS 12+; Intel / Apple Silicon | `_x64.dmg` / `_aarch64.dmg` |
| Linux | x64 / ARM64; встроенный Chromium runtime; потолок glibc 2.35 (сборка на Ubuntu 22.04) | `.AppImage` / `.deb` |

macOS также поддерживает установку через Homebrew:

```bash
brew install dsh-tauri/desktop/deepseek-harness
```

- Стандартным установщикам при первом запуске нужен доступ в сеть для загрузки отсутствующих npm, pnpm и ядра. Node предоставляет встроенный Electron runtime, отдельная загрузка больше не нужна. Для Git-функций требуется доступный Git.
- Имена с суффиксом `Bundle` — офлайн-установщики (`_Bundle_*.exe`, `_Bundle_*.deb` и два `_Bundle_*.dmg`) с npm, pnpm и упакованным ядром dsh; для Git всё ещё нужна системная установка или необязательный MinGit в комплекте.
- Для UOS 20 / Debian 10 (glibc 2.28, OpenSSL 1.1) на x64 скачайте `_amd64-glibc228.deb`; в этой сборке отключено автообновление в приложении, обновляйтесь повторной загрузкой того же совместимого пакета.
- Локальное выполнение не полностью офлайн: сервисы моделей, установка плагинов, обновления и предустановленные медиа питомцев по-прежнему могут использовать сеть.
- Особенности отображения на Linux, Wayland, AppImage и разрешения смотрите в [документации по установке и устранению неполадок](https://dshtauri.mintlify.site/en/help/troubleshooting).

### Прокси десктопа

- Задайте прокси HTTP, HTTPS, SOCKS5 или SOCKS5H в **Конфигурация → Окружение → Proxy URL**.
- Действует для загрузок зависимостей / ядра десктопа, проверок обновлений, метаданных плагинов и подпроцессов Harness и плагинов; запросы десктопа и установка плагинов применяются сразу, процесс Harness — при следующем запуске.
- Если поле пусто, используются системные/окружающие настройки. Прокси HTTP(S) также действует на запросы внутри Harness; SOCKS5 / SOCKS5H охватывает только десктоп и подпроцессы curl, git, pnpm, а API моделей, MCP, магазин плагинов и собственные запросы плагинов внутри Harness идут напрямую.
- SOCKS5H разрешает имена целевых хостов через прокси; loopback-соединения остаются прямыми.

## Среда выполнения

Ошибки запуска Windows показываются в нативном диалоге с исходной ошибкой. Для `STARTUP_LOW_INTEGRITY`:

- Процесс работает ниже целостности Medium и не может записывать обычные пользовательские данные; обновления могут наследовать метку Low каталога.
- Осмотрите каталог и исполняемый файл через `icacls`. Верните доверенную установку на Medium или переустановите в обычный каталог.
- Запуск от имени администратора не снимает ограничение метки Low. Не меняйте сессии и `DSH_HOME`.

| Текущая база | Версия |
| --- | --- |
| Минимальная поддерживаемая версия ядра | `0.4.0-rc.1`; поддерживается только ветка 0.4, и это не гарантия совместимости с каждым плагином |

Фиксированное «рекомендуемое ядро» больше не объявляется; офлайн-пакеты берут последний совместимый стабильный релиз из [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg). Более старые ядра больше не поддерживаются. Ранее записанные сведения о совместимости описывают историю, а не текущий диапазон поддержки.

- Выбор ядра и пресетов следует [манифесту ресурсов](<./apps/desktop/src-tauri/resources/manifest.jsonc>) и объявленным диапазонам версий плагинов, а не обещанию совместимости с произвольными последними релизами upstream. Ядра поддерживают архивы ASAR (по умолчанию) и локальные каталоги npm; переключается в **Конфигурация → Ядро**.
- Интеграция с CLI включена по умолчанию в релизе: Windows / macOS / Linux автоматически обновляют PATH. Переоткройте терминал; другим shell-оболочкам всё ещё может потребоваться ручная настройка.

## Сообщество

<table>
  <tr>
    <td align="center"><img src="./docs/images/community/qq.png" width="180" height="180" alt="QR-код группы QQ" /><br /><strong>Группа QQ</strong></td>
    <td align="center"><img src="./docs/images/community/wechat.png" width="180" height="180" alt="QR-код группы WeChat" /><br /><strong>Группа WeChat (полная, сначала добавьте меня в WeChat) →</strong></td>
    <td align="center"><img src="./docs/images/community/wechat-hairy.png" width="180" height="180" alt="QR-код WeChat" /><br /><strong>WeChat</strong></td>
  </tr>
</table>

## Разработка

См. [онлайн-документацию по разработке](https://dshtauri.mintlify.site/en/development/setup) ([структура проекта](https://dshtauri.mintlify.site/en/development/project-structure), [тестирование](https://dshtauri.mintlify.site/en/development/testing) и [релиз](https://dshtauri.mintlify.site/en/development/release)). Детали по функциям — в [онлайн-документации](https://dshtauri.mintlify.site).

## Примечания

> [!WARNING]
> **Превью для разработчиков** — upstream-`dsh` быстро развивается и может вносить несовместимые изменения; проверяйте совместимость перед обновлением.

> [!NOTE]
> **Безопасность** — `dsh` может выполнять код локально. Только для обучения / исследований / тестов; запускайте в доверенной изолированной среде.

## Выбор сообщества

- [dsh-tauri-notify-webhook](https://github.com/iuuuuuuuu/dsh-tauri-notify-webhook) — пересылка уведомлений в webhook, почту (SMTP) или pushplus при аварийной остановке или завершении задачи — @iuuuuuuuu
- [dsh-pdf-reader](https://github.com/SkanderBog/dsh-pdf-reader) — постраничное чтение PDF, локальный OCR, цитаты, поиск и визуальное кроппирование — @SkanderBog
- [dsh-context-manager](https://github.com/SkanderBog/dsh-context-manager) — просмотр контекста перед применением и выбор по каждой группе полной истории: оставить, резюмировать или пропустить ранний контент — @SkanderBog
- [@ryuu-64/dsh-find-all](https://github.com/Ryuu-64/dsh-find-all) — Ctrl+F в текущем диалоге для поиска сохранённой истории — @Ryuu-64

## Связанное

- [deepseek-harness](https://github.com/deepseek-ai/deepseek-harness) — upstream-платформа агента `dsh`
- [deepseek-harness-pkg](https://github.com/dsh-tauri/deepseek-harness-pkg) — предварительно собранные дистрибутивы Harness и источник загрузок
- [electron-rs](https://github.com/hairyf/electron-rs) · [tauri-runtime-electron](https://github.com/hairyf/tauri-runtime-electron) — Electron Rust и Electron-рантайм для Tauri 2
- [dsh-pet-lite](https://github.com/hairyf/dsh-pet-lite) · [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) · [dsh-pet-component](https://github.com/dsh-tauri/dsh-pet-component) — плагин, ассеты и рендерер питомцев
- [dsh-plugin-codex-pets](https://github.com/Skylarking/dsh-plugin-codex-pets) · [BongoCat](https://github.com/ayangweb/BongoCat) · [dsh-dafeiyu](https://github.com/QCYTSN/dsh-dafeiyu) · [codex-to-dsh-pet](https://github.com/Signalight/codex-to-dsh-pet) — референсные проекты питомцев

## Вкладчики

![Участники](https://contrib.rocks/image?repo=dsh-tauri/deepseek-harness-desktop)

## Лицензия

[MIT](<./LICENSE>) с [условием некоммерческого использования](<./LICENSE.details>) © участники проекта deepseek-harness-desktop
