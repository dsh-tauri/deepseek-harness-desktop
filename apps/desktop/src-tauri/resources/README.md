# Resources

This directory is bundled into the installer as `resources/**`.

The desktop supports the 0.2 core series, starting at `0.2.2-rc.1`.
Offline bundles install `@deepseek-ai/dsh` from the npm registry and ship the
resulting directory tree; the bundled version follows `dist-tags.latest`.

At runtime, the application downloads everything it needs into the OS user-data
directory (the Tauri app-data dir for identifier `dsh-tauri`, e.g.
`%APPDATA%/dsh-tauri/` on Windows):

- `dependencies/dsh/` — the DeepSeek Harness distribution installed from the npm
  registry (`@deepseek-ai/dsh`)
- `dependencies/node/` — the standalone Node.js distribution (see below); offline
  bundles resolve it from the install directory instead (`$InstallDir/dependencies/node`
  on Windows, `$Resources/node` on macOS/Linux)
- `data/dsh/` — **legacy** `$DSH_HOME` location (pre-migration builds only; see below)
- `logs/` — application and `dsh` service logs
- `.store.dat` — desktop settings (port, auto-start, language, etc.)

The desktop no longer drives dsh and pnpm through an Electron runtime. Chromium
now comes from CEF (Tauri 3), and Node.js is a **separate distribution** that is
shipped by the offline bundle or downloaded on first launch (exactly like pnpm).
Historical `runtime/` (standalone Node) and `target/electron` copies are removed or
ignored; both paths are gone from the bundle configuration.

On the first launch after the identifier was shortened from
`io.github.hairyf.deepseek-harness-desktop` to `dsh-tauri`, the app **moves** the
whole legacy app-data directory (settings store, logs, downloaded runtime and
`dependencies/`) into the new one, so upgrades keep their configuration. The move
runs before the first-install check and is non-fatal on failure (legacy data stays
in place and the next launch retries).

## `$DSH_HOME` — shared with the official Node.js install

The user data directory (`$DSH_HOME`) used by the running `dsh` process follows
the **official dsh convention** (`${DSH_HOME:-$HOME/.dsh}`): the `DSH_HOME`
environment variable when set, otherwise `~/.dsh`
(`C:\Users\<you>\.dsh` on Windows). This way the desktop app and a
`npm i -g @deepseek-ai/dsh` install share the same profiles, sessions, settings
and credentials — no data switching needed.

The app no longer migrates data out of those legacy locations: it starts from
the current `$DSH_HOME` directly. Any data still sitting in an old
`%APPDATA%/.../data/dsh` (or under the pre-rename app-data identifier) is
neither read nor deleted.

## CEF runtime (Tauri 3)

The webview runtime is `tauri-runtime-cef` (`cef-dll-sys` `154.5.0+154.0.34`, i.e.
CEF **154.0.34**). Nothing here is committed: CEF binaries are downloaded at
**build time** and shipped by the bundler, while this directory only carries the
manifest, the bundled Node/pnpm/core trees and documentation.

### Where the distribution comes from

`cef-dll-sys` resolves a CEF directory and downloads it when missing; the Tauri CLI
keeps that distribution in one shared cache per machine (and hands it to the build
as `CEF_PATH`). The first build on a machine downloads one archive per platform:

| OS | Cache directory | `windows64` / `linux64` / `macosx64` archive size |
| --- | --- | --- |
| Windows | `%LOCALAPPDATA%\tauri-cef` | 165 MB |
| Linux | `~/.cache/tauri-cef` | 311 MB |
| macOS | `~/Library/Caches/tauri-cef` | 132 MB |

`CEF_PATH` overrides the cache location. Layout inside it:
`<CEF_PATH>/154.0.34/cef_<os>_<arch>/` (`cef_windows_x86_64`,
`cef_linux_x86_64`, `cef_macos_aarch64`, …) plus the downloaded
`cef_binary_*.tar.bz2` and its `archive.json` marker. **Do not prune
`archive.json`** — `cef-dll-sys` re-validates a cached directory against it and
re-downloads when it is missing.

CI caches that directory with key `cef-154.0.34-<os>-<arch>` (`ci.yml` and the
three `build-bundle-*.yml`); the CEF version in the key must follow
`Cargo.lock` (`cef-dll-sys 154.5.0+154.0.34`) whenever it is bumped.

### Build prerequisites

`cef-dll-sys` compiles `libcef_dll_wrapper` through CMake with the **Ninja**
generator hardcoded, so CMake **and** Ninja are required on every build host —
Windows, macOS and Linux alike. `ci.yml` installs `cmake ninja-build` via apt on
Linux and falls back to `pip install cmake ninja` where a runner lacks either.

### What ships, per platform

Windows and Linux: the build script copies the whole distribution directory **and**
its `locales/` subdirectory next to the compiled binary
(`apps/desktop/src-tauri/target/<profile>/`), so `cargo run` already has a
working runtime. The Tauri bundler ships that set with the installer. Files that
must be present (CEF 154 minimal distribution):

| File | Purpose |
| --- | --- |
| `libcef.dll` / `libcef.so` | Chromium runtime linked by the app |
| `chrome_elf.dll` | Crashpad ELF loader (Windows) |
| `icudtl.dat` | ICU data |
| `*.pak` (`resources.pak`, `chrome_100_percent.pak`, `chrome_200_percent.pak`) | UI, strings, resources |
| `locales/*.pak` | Per-locale strings; `en-US.pak` is mandatory |
| `v8_context_snapshot.bin` | V8 startup snapshot |
| `d3dcompiler_47.dll`, `vk_swiftshader.dll`, `vulkan-1.dll`, `vk_swiftshader_icd.json` | GPU fallbacks (Windows) |
| `libvk_swiftshader.so`, `vk_swiftshader_icd.json`, `chrome-sandbox` (`04755`) | GPU fallback and setuid sandbox helper (Linux) |

CEF 152 dropped the separate `libEGL.dll`/`libGLESv2.dll` files; the bundler
has its own hardcoded list, so always assert against the real distribution
instead of trusting this table blindly.

macOS differs: `cef-dll-sys` deliberately does **not** copy anything, and the CLI
ships `Chromium Embedded Framework.framework` into `Contents/Frameworks` and signs
the app with the Chromium entitlements (`com.apple.security.cs.allow-jit`,
`com.apple.security.cs.disable-library-validation`). The `pak`/`icudtl.dat` files
live inside the framework, not next to the binary.

### Node.js runtime — `resources/node`

CEF has no Node integration, so `dsh` and `pnpm` run on a standalone Node.js
distribution. Pinned in `src-tauri/src/config/runtime.rs` as `NODE_VERSION`
(`22.23.5`) plus one SHA-256 per platform; the version tracks the Node 22 LTS used
by CI and by the offline-bundle install step, because the core's native modules
(`node-pty`, `koffi`) are built there and `node-pty` is ABI-specific.

The offline bundle downloads `node-v22.23.5-<platform>-<arch>.zip|tar.gz`, verifies
it against those pins, prunes `include/` and `share/` and then:

* Windows: packs the tree into the single archive `resources/node.tgz` (an entry
  named `./node.exe`). The installer unpacks it into
  `<install dir>\dependencies\node` and deletes the archive.
* macOS / Linux: installs the tree as `resources/node/bin/node`.

Windows needs the archive because NSIS/WiX walk every file they ship, and the npm
core tree has paths beyond the 260-character `MAX_PATH` limit (the previously
failing file was
`...\dsh-experimental-inspector\lib\devtools\models\issues_manager\descriptions\*.md`).
The macOS and Linux packages have no such limit and keep the loose tree, which
also keeps the runtime out of the (often root-owned) app bundle / `/usr/lib`.

Builds that do not inject `dsh_version` ship no copy: on first launch the app
downloads the same archive into `$AppData/dependencies/node` after verifying it —
the same download/verify/extract path pnpm already uses. The release and nightly
pipelines resolve a core version and inject it, so their installers carry the
runtime. Debug builds fall back to the `node` on `PATH` (dev and E2E reuse the
repository toolchain) and never download.

### Verifying a bundle

The bundle workflows fail when a package cannot start a browser or run dsh:

- Windows: `target/release/libcef.dll`, `*.pak`, `locales/*.pak` and the
  `resources/dsh-core.tgz`, `resources/node.tgz`, `resources/pnpm.tgz` archives
  must exist; their tar listings must contain `./node.exe`,
  `./bin/pnpm.cjs`, `./node_modules/@deepseek-ai/dsh/lib/bin.js` and
  `./.dsh-core-version`.
- Linux: `dpkg-deb -c` must list `libcef.so`, `locales/*.pak` and
  `resources/node/bin/node`. The deb installs resources under
  `/usr/lib/<product>/` while the binary lives in `/usr/bin/`; `tauri-build` only
  links `-Wl,-rpath,$ORIGIN`, so the shipped layout for `libcef.so` on Linux is
  still an open packaging question — the assertion proves the file ships, not that
  the loader finds it.
- macOS: the `.app` must contain
  `Contents/Frameworks/Chromium Embedded Framework.framework` with Chromium
  resources, the Chromium entitlements, and a runnable
  `Contents/Resources/resources/node/bin/node` (the native-addon smoke test runs
  on that binary).

## Resource manifest — `manifest.jsonc`

Every runtime resource catalog now lives in a single `manifest.jsonc` (JSONC:
`//` and `/* */` comments plus trailing commas are tolerated). It is parsed at
runtime by `src-tauri/src/config/manifest.rs` — **no Rust code change is needed
to add a preset, a built-in plugin, a deprecated id, or a dependency
mapping entry**.

```jsonc
{
  "engines": { "dsh": { "minimum": "0.2.2-rc.1" } },
  "dependencies": {
    "pnpm": {
      "engine": ">=11.7.0",
      "entry": "bin/pnpm.cjs",
      "managedRoot": "$AppData/dependencies/pnpm",
      "overridable": true
    }
  },
  "plugins": { "depercated": [], "built-in": [], "preset": [] }
}
```

`managedRoot` (and every recorded mapping value) accepts three forms:

| Form | Resolves to |
| ---- | ----------- |
| `$AppData/...` | the app data directory (its `dev` sibling in debug builds) |
| `$Resources/...` (legacy spelling: `resources/...`) | the installed app's resource root, falling back to app data when it cannot be probed |
| `$InstallDir/...` | the install directory (the parent of the resource root); Windows installers unpack the bundled runtimes into `$InstallDir/dependencies/<name>` |
| absolute path (`C:/anywhere/dsh`, `/opt/dsh`) | used verbatim — how a local bundle build points at a checkout |
| any other relative path | app data directory |

Prefixes are case-insensitive and require the `/` boundary (`$resourcesfoo` is a plain
relative path).

| Section | Purpose |
| ------- | ------- |
| `engines.dsh.minimum` | Lowest supported core (`0.2.2-rc.1`); only the 0.2 series is supported |
| `dependencies` | Dependency mapping spec: entry path per platform, default managed root, whether arbitrary overrides are allowed |
| `plugins.preset` | Community preset list shown by the first-run wizard / sidebar |
| `plugins.built-in` | Plugins shipped *with* the installer (auto-installed and auto-healed at startup) |
| `plugins.depercated` | Package names no longer offered that get uninstalled before launch (key spelling is kept for compatibility) |

### Dependency mapping

The manifest only describes **where a dependency's entry lives inside its root**.
Which root is actually used is recorded per machine in
`<app-data>/dependencies.json` (debug: `<app-data>/dev/dependencies.json`):

```json
{ "pnpm": null, "dsh": "C:/Users/you/AppData/Roaming/dsh-tauri/dependencies/dsh" }
```

* a path → that root is used (an absolute location anywhere on disk, or an
  `$AppData/...` / `$Resources/...` / `$InstallDir/...` token as described above);
* `null` → the system environment satisfies this dependency; a managed copy is
  still downloaded into `managedRoot` if one is ever needed (and the mapping is
  rewritten then);
* a missing key → fall back to the manifest's `managedRoot` (under app data).

This is what makes a future "bundled core" build a manifest-only change:
point `managedRoot` (or the recorded root) at `$Resources/dsh` (macOS/Linux) or
`$InstallDir/dependencies/dsh` (Windows installer) and no path logic in
`src-tauri` has to move.

### Offline bundle

`Build & Release (Offline Bundle)` prepares Node.js, pnpm and the npm-installed
core under `resources/`. CEF is shipped by the Tauri bundler itself (see the CEF
section above), so it needs no entry here.

| Bundled runtime | Windows | macOS / Linux |
| --------------- | ------- | ------------- |
| Node.js (`node.exe` / `bin/node`, `include/` and `share/` pruned) | `resources/node.tgz` | `resources/node/` |
| pnpm (`bin/pnpm.cjs`) | `resources/pnpm.tgz` | `resources/pnpm/` |
| `@deepseek-ai/dsh` npm tree (root `package.json` + `node_modules/@deepseek-ai/dsh/lib/bin.js`) | `resources/dsh-core.tgz` | `resources/dsh/` |
| MinGit, only with the `bundle_git` opt-in | `resources/git/` | — |

The Windows archives contain the tree at the archive root (`./node_modules/...`,
`./node.exe`) plus `.dsh-core-version` for the core. The installer is
responsible for unpacking them — NSIS through `templates/nsis-hooks.nsh`
(`NSIS_HOOK_POSTINSTALL`), MSI through the deferred custom actions in
`templates/wix/bundle-actions.wxs` — into `<install dir>\dependencies\<name>`,
after which the archive is deleted so an installed copy holds the unpacked tree
only. Installer-less shapes (the portable zip, a dev image, or an MSI where the
custom action did not run) are covered by
`src-tauri/src/service/environment/bundle.rs`: it unpacks a leftover
`resources/*.tgz` on first launch into the manifest's managed root, deletes the
archive, and falls back to the user dependency root when the install directory
is a read-only per-machine location.

The core is installed on each target runner in a staging directory with the
repository pnpm and a hoisted linker:

```bash
pnpm add @deepseek-ai/dsh@<version> --config.node-linker=hoisted
```

The hoisted layout keeps every package as a real directory under `node_modules`,
so the tree has no package symlinks and Tauri can copy it into the installer.
The staging install also allowlists the install scripts the core needs
(`@deepseek-ai/dsh-subprocess-local`, `koffi`, `node-pty`); the `protobufjs`
postinstall only prints a dependency-version warning and stays off. A new core
dependency with an install script fails the build until it is allowlisted.
Package-manager bookkeeping (`node_modules/.pnpm`, `.bin`, `.modules.yaml`) is
pruned before the tree is copied, so each package ships once in the flat layout.

The bundled core version is the resolved `dist-tags.latest` of `@deepseek-ai/dsh`
on `registry.npmjs.org` (falling back to `registry.npmmirror.com`), validated
against the 0.2 series starting at `0.2.2-rc.1` (a unit test keeps that floor in
sync with `engines.dsh.minimum`); only `rc.N` prereleases are accepted, so an
alpha never ships as the bundled core. It is written as `.dsh-core-version` at the
archive root (`resources/dsh/.dsh-core-version` on macOS/Linux) for traceability
and printed in the workflow step summary. Every platform in a release bundles the same version. The offline
bundle no longer contains a `deepseek-harness-pkg` release archive or any
`.asar` file.

Node.js, pnpm and optional MinGit use fixed SHA-256 pins (Node.js in
`src-tauri/src/config/runtime.rs`, pnpm/MinGit in
`src-tauri/src/config/constants.rs`); `scripts/bundle-metadata.mjs` reads those
pins, the action verifies every archive on disk, then rewrites `manifest.jsonc`
in the build workspace:

```jsonc
{
  "dependencies": {
    // Windows: the installer unpacks these archives into <install dir>/dependencies/
    "pnpm": { "entry": "bin/pnpm.cjs", "managedRoot": "$InstallDir/dependencies/pnpm", "overridable": false },
    "node": { "entry": { "windows": "node.exe", "default": "bin/node" }, "managedRoot": "$InstallDir/dependencies/node", "overridable": false },
    "dsh": { "entry": "node_modules/@deepseek-ai/dsh/lib/bin.js", "managedRoot": "$InstallDir/dependencies/dsh", "overridable": true },
    // macOS/Linux keep the loose trees under the resource root
    "pnpm": { "entry": "bin/pnpm.cjs", "managedRoot": "$Resources/pnpm", "overridable": false }
  }
}
```

(One `"dependencies"` object per build; the two spellings are shown together only
to make the platform split visible.)

The committed manifest keeps its `$AppData/...` defaults. Bundled Node.js, pnpm and
optional MinGit are pinned to resources so stale dependency mappings cannot
override them; a bundled app therefore always runs the Node.js it was built with.
The core stays overridable: users can switch between its read-only bundled tree
and downloaded slots in app data. The bundled tree uses the same layout the app
installs from npm into app data, so directory cores need no separate handling.

Git is not needed to start dsh and is omitted by default. Git-backed features
(worktrees and `github:` plugins) need an existing Git installation or the opt-in
bundle. Community and preset plugin installation still needs network access;
the offline bundle only removes first-launch dependency downloads.

### Preset plugins — `plugins.preset`

To propose a new preset plugin, open a PR that adds one entry:

> **Note on "new preset" detection**: the manifest ships with the installer and
> is force-overwritten on every install, so the app records a fingerprint of the
> `plugins` section into the user-data settings after the wizard ends (install or
> skip) and re-opens the wizard on the next launch when that section differs. No
> extra action is needed when adding an entry.

```jsonc
{
  "id": "npm-package-name",
  "spec": "npm-package-name | github:owner/repo",
  "name": "Display name",
  "description": "English description. · 中文描述",
  "repo": "https://github.com/owner/repo",
  "recommended": true,
  "checked": true,
  "version": [{ "version": "^0.19.1", "dsh": "^0.1.7-rc.1" }]
}
```

| Field         | Required | Meaning                                                                 |
| ------------- | -------- | ----------------------------------------------------------------------- |
| `id`          | yes      | Unique front-end key; must be a legal npm dependency name               |
| `spec`        | yes      | Dependency form passed to `dsh plugin add` (npm name or `github:owner/repo`) |
| `package`     | no       | Real npm package name when it differs from `id`                          |
| `name`        | yes      | Display name                                                            |
| `description` | yes      | Shown in the wizard; bilingual (`en. · 中文`) is encouraged             |
| `repo`        | yes      | Repository page, opened via the "open repo" button                      |
| `recommended` | no       | Green "recommended" chip (defaults to `false`)                          |
| `fix`         | no       | Yellow "fix" chip, checked by default — reserved for Windows minimal-mode fixes (defaults to `false`) |
| `checked`     | no       | Pre-checked in the first-run wizard (defaults to `false`)                |
| `winOnly`     | no       | Only listed on Windows (defaults to `false`)                            |
| `version`     | no       | Version-range declaration: a plain string (e.g. `"latest"`) or a matrix of `{ "version": <plugin range>, "dsh": <core range> }` pairs |

`id` must be unique across the section. The plugin itself is **not** vendored
into this repository — it is installed on the user's machine from `spec` at
setup time, so the PR only needs to add the JSON entry.

### Core-driven automatic removal

For a given active core version, the **last** `version` matrix entry whose `dsh`
range matches the core decides the compatible plugin version range — the matrix is
an ascending ladder, and rules may overlap (`^0.1.7-rc.1` also covers later
`0.1.x` release cores), so a core can match several entries at once. The desktop
support floor still applies; a preset range does not restore support for earlier
cores. That single
matching entry drives both the UI compatibility mark and core-driven cleanup:

* no matrix entry matches the running core → the preset is marked
  "unsupported by the current core" and installed copies inside any declared
  plugin range are removed;
* a matching entry exists but the installed plugin version falls outside its
  `version` range → the installed copy is removed so it can be reinstalled at a
  compatible version;
* a plain string declaration (or no declaration) never triggers removal.

The separate `plugins.depercated` list is unaffected and continues to remove
listed plugins independently of these ranges.

### Retiring a deprecated plugin

`plugins.depercated` is matched against the **package names actually present in
the profile** (`package.json` dependencies + bundles, plus any `node_modules`
entry). That is deliberately independent of `plugins.preset`: once a plugin drops
out of the preset list it also loses its `package` declaration, so the deprecated
entry must spell the name the profile really uses. Sibling packages that only
share a prefix or a scope-local basename are never touched.

Retirement reuses the offline uninstall path (rewrite the profile manifest, drop
the `node_modules` entry, strip matching `cordis.patch.yml` entries — including
`insert` lists). Built-in plugins (`plugins.built-in`) are skipped: they belong
to the shell, and removing them would only fight the startup self-healing.

### Built-in (internal) plugins

Plugins that must ship *with* the installer and are treated as part of the app
(auto-installed and auto-healed at startup) live in `plugins.built-in`. Add a
`package` field when the real npm name differs from `id`. The entries are
bundled at build time by `scripts/build-plugins.ts` (via `pnpm deploy` of the
workspace packages listed in `packages/dsh-tauri-bundle`) into
`resources/node_modules/<name>` (via `bundle.resources`) and never appear in the
first-run checklist. On startup the app removes the legacy
`resources/preset-plugins/` directory left by upgrades. In debug builds the
workspace packages under `packages/*` are discovered directly, so a new built-in
plugin only needs its `dsh` field and a `plugins.built-in` entry for release
builds.

Unlike `plugins.preset`, a built-in entry declares **no `description`**: the text
shown in the desktop plugin dialog is read from the plugin's own
`package.json` (`resources/node_modules/<name>/package.json` in release builds,
the workspace package in debug builds), so it stays in sync with what the package
publishes instead of being maintained twice. Every built-in plugin package must
declare a `description`.

The deployed tree also carries native optional dependencies for the platforms
`dsh-tauri-remote` can provision, not only the build host: `pnpm deploy` runs with
`--os current,linux,darwin --cpu x64,arm64 --libc glibc`, and
`build-plugins.ts` fails the build when a binding the remote matrix needs is
absent. That tree is shipped verbatim to the remote over SSH, so a Windows build
that held only `oxide-win32-x64-msvc` made every remote instance die with
`Cannot find native binding` (issue #1389).

Only **glibc** bindings are shipped, never musl: the remote matrix is glibc hosts
only, and a musl `.node` drags Linux AppImage packaging down — linuxdeploy runs
`ldd` on every ELF in the AppDir, and a musl shared object on a glibc host fails
with `libc.so: invalid ELF header`, aborting the bundle (`failed to run linuxdeploy`).
`pnpm deploy`'s `--libc` does not reliably exclude them, so `build-plugins.ts`
removes the musl platform packages explicitly after deploy.
