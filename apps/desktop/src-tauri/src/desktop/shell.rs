use serde_json::json;

pub const SHELL_HOST_ATTRIBUTE: &str = "data-dsh-shell-host";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    System,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

pub struct ShellInjection {
    source: String,
}

/// `translucent`：用户把不透明度调到 100 以下时，boot 底色不能水合到 body 上——否则页面在插件接管前
/// 会先铺一层不透明画布再变透明。这里只跳过底色读写，主题保护逻辑照常运行。
///
/// `system` 不能在建窗时折成亮色：那时还没有窗口外观，折出来的值会让壳层按亮色画首帧
/// （issue #1696）。偏好原样交给渲染进程，在首帧前按媒体查询解析成具体的亮/暗。
fn initial_theme_script(theme: Theme, translucent: bool) -> String {
    format!(
        r#"const initialPreference = {theme};
const systemDark = () => typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches;
const initialTheme = initialPreference === 'light' || initialPreference === 'dark'
  ? initialPreference
  : (systemDark() ? 'dark' : 'light');
const applyTheme = () => {{
  const root = document.documentElement;
  if (root) root.dataset.theme = initialTheme;
}};
if (document.documentElement) applyTheme();
else document.addEventListener('DOMContentLoaded', applyTheme, {{ once: true }});
let bootPreference;
let bootBackground;
let previousBackground;
let previousPriority;
function releaseThemeHydration() {{
  themeHydration.disconnect();
  const body = document.body;
  if (body && bootBackground !== undefined && body.style.backgroundColor === bootBackground) {{
    if (previousBackground) body.style.setProperty('background-color', previousBackground, previousPriority);
    else body.style.removeProperty('background-color');
  }}
}}
document.addEventListener('DOMContentLoaded', () => {{
  if (!document.documentElement?.dataset.dsThemeSource) releaseThemeHydration();
}}, {{ once: true }});
const themeHydration = new MutationObserver(() => {{
  const root = document.documentElement;
  const body = document.body;
  if (!root || !body) return;
  if (bootBackground === undefined && !{translucent}) {{
    const background = getComputedStyle(body).getPropertyValue('--dsh-boot-bg').trim();
    if (!background) return;
    bootBackground = background;
    previousBackground = body.style.getPropertyValue('background-color');
    previousPriority = body.style.getPropertyPriority('background-color');
    if (bootBackground) body.style.backgroundColor = bootBackground;
    bootBackground = body.style.backgroundColor;
  }}
  const source = root.dataset.dsThemeSource;
  bootPreference ??= source;
  if (bootPreference !== 'light' && bootPreference !== 'dark') {{
    if (bootPreference) releaseThemeHydration();
    return;
  }}
  if (!root.style.colorScheme) return;
  if (source !== 'system') {{
    releaseThemeHydration();
    return;
  }}
  if (root.style.colorScheme !== bootPreference) root.style.colorScheme = bootPreference;
  if (root.dataset.theme !== bootPreference) root.dataset.theme = bootPreference;
  if (body.hasAttribute('data-ds-dark-theme') !== (bootPreference === 'dark')) body.toggleAttribute('data-ds-dark-theme', bootPreference === 'dark');
}});
themeHydration.observe(document, {{ childList: true, subtree: true, attributes: true, attributeFilter: ['style', 'data-ds-theme-source', 'data-ds-dark-theme'] }});"#,
        theme = json!(theme.as_str()),
        translucent = json!(translucent),
    )
}

fn startup_splash_script() -> &'static str {
    r#"
if ((location.hash || '').includes('remoteDeviceId')) {
const splashStyle = document.createElement('style');
splashStyle.id = 'dsh-startup-splash-style';
splashStyle.textContent = '#dsh-startup-splash{position:fixed;inset:0;z-index:2147483646;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;background:#fff;color:#1f2328;font-family:ui-sans-serif,system-ui,-apple-system,"Segoe UI",sans-serif;pointer-events:auto}#dsh-startup-splash .splash-wordmark{font-size:16px;line-height:24px;font-weight:600;letter-spacing:.08em}#dsh-startup-splash .splash-spinner{width:20px;height:20px;border-radius:999px;border:2px solid #e5e7eb;border-top-color:#1f2328;animation:dsh-startup-spin .8s linear infinite}@keyframes dsh-startup-spin{to{transform:rotate(360deg)}}html[data-theme="dark"] #dsh-startup-splash{background:#151517;color:#f2f3f5}html[data-theme="dark"] #dsh-startup-splash .splash-spinner{border-color:#3f3f46;border-top-color:#f5f5f5}';
const splash = document.createElement('div');
splash.id = 'dsh-startup-splash';
splash.innerHTML = '<span class="splash-wordmark">HARNESS</span><span class="splash-spinner"></span>';
const mountSplash = () => {
  if (window !== window.top) return;
  const root = document.documentElement;
  if (!root || document.getElementById('dsh-startup-splash')) return;
  root.append(splashStyle, splash);
};
if (document.documentElement) mountSplash();
else document.addEventListener('DOMContentLoaded', mountSplash, { once: true });
}
"#
}

impl ShellInjection {
    pub fn new(theme: Theme, translucent: bool, recovery_url: &str) -> Option<Self> {
        let js = shell_module()?;
        let source = format!(
            r#"(() => {{
  if (!['tauri:', 'http:', 'https:'].includes(location.protocol)) return;
  const recovery = new URL({recovery});
  if (location.protocol === recovery.protocol && location.host === recovery.host && location.pathname === recovery.pathname) return;
  globalThis.__DSH_HOSTED__ = true;
  {initial_theme}
  globalThis.__DSH_SHELL_THEME__ = {theme};
  globalThis.process ??= {{ env: {{ NODE_ENV: 'production' }}, emit() {{ return false }}, platform: 'browser', versions: {{}} }};
  if (globalThis.__DSH_SHELL_LOADED__) return;
  globalThis.__DSH_SHELL_LOADED__ = true;
  {splash}
  const url = URL.createObjectURL(new Blob([{js}], {{ type: 'text/javascript' }}));
  import(url).then((mod) => mod.startShell()).catch((error) => console.error('[shell] bootstrap failed', error)).finally(() => URL.revokeObjectURL(url));
}})();"#,
            theme = json!(theme.as_str()),
            initial_theme = initial_theme_script(theme, translucent),
            splash = startup_splash_script(),
            js = json!(js),
            recovery = json!(recovery_url),
        );
        Some(Self { source })
    }

    pub fn source(&self) -> &str {
        &self.source
    }
}

#[cfg(not(debug_assertions))]
fn shell_module() -> Option<String> {
    Some(include_str!("../../../dist.shell/shell.mjs").to_owned())
}

#[cfg(debug_assertions)]
fn shell_module() -> Option<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../dist.shell/shell.mjs");
    std::fs::read_to_string(path).ok()
}

#[cfg(test)]
mod tests {
    use super::{Theme, initial_theme_script};

    /// 探针就是普通 node 脚本：GUI 应用在 Windows 上不能闪出控制台窗口，也不该继承外部的
    /// NODE_OPTIONS/NODE_PATH，否则 Electron 会带着宿主的调试参数启动。
    fn probe_command(runtime: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
        #[allow(unused_mut)]
        let mut command = std::process::Command::new(runtime);
        command
            .env("ELECTRON_RUN_AS_NODE", "1")
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(0x0800_0000);
        }
        command
    }

    #[test]
    fn theme_hydration_releases_after_the_first_durable_presenter_snapshot() {
        let runtime = crate::service::workflow::test_runtime_executable()
            .expect("bundled Electron runtime required for bootstrap test");
        let script = initial_theme_script(Theme::Light, false);
        let probe = format!(
            r#"const assert = require('node:assert/strict');
const {{ JSDOM }} = require({jsdom});
const tick = () => new Promise(resolve => setImmediate(resolve));
async function run(boot, first, hydrated, concurrentBackground) {{
  const dom = new JSDOM('<!doctype html><html><body style="background-color: red !important"></body></html>', {{ runScripts: 'outside-only' }});
  const window = dom.window;
  let disconnected = 0;
  const Original = window.MutationObserver;
  window.MutationObserver = class extends Original {{
    disconnect() {{ disconnected++; super.disconnect(); }}
  }};
  window.document.body.style.setProperty('--dsh-boot-bg', boot === 'dark' ? '#151517' : '#fff');
  await tick();
  window.eval({script});
  window.document.body.append(window.document.createElement('span'));
  await Promise.resolve();
  assert.equal(disconnected, 0);
  assert.equal(window.document.body.style.backgroundColor, boot === 'dark' ? 'rgb(21, 21, 23)' : 'rgb(255, 255, 255)');
  window.document.documentElement.dataset.dsThemeSource = boot;
  await tick();
  function present(source) {{
    const dark = source === 'dark' || source === 'system' && boot === 'light';
    window.document.documentElement.dataset.dsThemeSource = source;
    window.document.documentElement.style.colorScheme = dark ? 'dark' : 'light';
    window.document.body.toggleAttribute('data-ds-dark-theme', dark);
  }}
  present(first);
  await tick();
  if (boot !== 'system') {{
    assert.equal(window.document.body.hasAttribute('data-ds-dark-theme'), first === 'system' ? boot === 'dark' : first === 'dark');
    if (concurrentBackground) window.document.body.style.backgroundColor = concurrentBackground;
    if (hydrated) {{ present(hydrated); await tick(); }}
    assert.equal(disconnected, 1);
    assert.equal(window.document.body.style.backgroundColor, concurrentBackground ?? 'red');
    if (!concurrentBackground) assert.equal(window.document.body.style.getPropertyPriority('background-color'), 'important');
    present('system');
    await tick();
    assert.equal(window.document.body.hasAttribute('data-ds-dark-theme'), boot === 'light');
  }} else assert.equal(disconnected, 1);
  window.close();
}}
(async () => {{
  await run('light', 'system', 'light');
  await run('dark', 'system', 'dark');
  await run('light', 'light');
  await run('dark', 'dark');
  await run('light', 'system', 'dark');
  await run('system', 'system');
  await run('light', 'system', 'light', 'blue');
}})().catch(error => {{ console.error(error); process.exitCode = 1; }});"#,
            jsdom = serde_json::json!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../node_modules/jsdom")),
            script = serde_json::json!(script),
        );
        let output = probe_command(runtime)
            .args(["-e", &probe])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    #[test]
    fn translucent_shell_never_hydrates_the_boot_background() {
        let runtime = crate::service::workflow::test_runtime_executable()
            .expect("bundled Electron runtime required for bootstrap test");
        let script = initial_theme_script(Theme::Dark, true);
        let probe = format!(
            r#"const assert = require('node:assert/strict');
const {{ JSDOM }} = require({jsdom});
const dom = new JSDOM('<!doctype html><html><body style="background-color: red !important"></body></html>', {{ runScripts: 'outside-only' }});
const window = dom.window;
let disconnected = 0;
const Original = window.MutationObserver;
window.MutationObserver = class extends Original {{
  disconnect() {{ disconnected++; super.disconnect(); }}
}};
window.document.body.style.setProperty('--dsh-boot-bg', '#151517');
(async () => {{
  await new Promise(resolve => setImmediate(resolve));
  window.eval({script});
  window.document.body.append(window.document.createElement('span'));
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(window.document.body.style.backgroundColor, 'red', 'boot background must not be hydrated onto a translucent shell');
  assert.equal(disconnected, 0, '主题保护必须继续观察，透明窗只是不铺底色');
  const root = window.document.documentElement;
  root.dataset.dsThemeSource = 'dark';
  root.style.colorScheme = 'dark';
  window.document.body.append(window.document.createElement('span'));
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(root.dataset.theme, 'dark');
  assert.ok(disconnected >= 1, '持久主题接管后观察器才释放');
}})().catch(error => {{ console.error(error); process.exitCode = 1; }});"#,
            jsdom = serde_json::json!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../node_modules/jsdom")),
            script = serde_json::json!(script),
        );
        let output = probe_command(runtime)
            .args(["-e", &probe])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    #[test]
    fn initial_theme_waits_for_document_root_when_injected_at_document_start() {
        let runtime = crate::service::workflow::test_runtime_executable()
            .expect("bundled Electron runtime required for bootstrap test");
        for (theme, system_dark, expected) in [
            (Theme::Light, false, "light"),
            (Theme::Dark, false, "dark"),
            (Theme::System, true, "dark"),
            (Theme::System, false, "light"),
        ] {
            let script = initial_theme_script(theme, false);
            let probe = format!(
                r#"const assert = require('node:assert/strict');
const vm = require('node:vm');
for (const hasRoot of [false, true]) {{
  const root = {{ dataset: {{}} }};
  const ready = [];
  const document = {{
    documentElement: hasRoot ? root : null,
    addEventListener(event, callback, options) {{
      assert.equal(event, 'DOMContentLoaded');
      assert.equal(options.once, true);
      ready.push(callback);
    }}
  }};
  const matchMedia = () => ({{ matches: {system_dark} }});
  vm.runInNewContext({script}, {{ document, matchMedia, MutationObserver: class {{ observe() {{}} disconnect() {{}} }} }});
  if (!hasRoot) {{
    assert.equal(root.dataset.theme, undefined);
    assert.equal(ready.length, 2);
    document.documentElement = root;
    for (const callback of ready) callback();
  }}
  assert.equal(root.dataset.theme, {expected});
}}"#,
                script = serde_json::json!(script),
                system_dark = serde_json::json!(system_dark),
                expected = serde_json::json!(expected),
            );
            let output = probe_command(&runtime)
                .args(["-e", &probe])
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        }
    }
}
