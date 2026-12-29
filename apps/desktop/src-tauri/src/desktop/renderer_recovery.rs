use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

use tauri::Manager;
use tauri_runtime_electron::{WebviewLoadState, on_webview_load_state};

use crate::{AppHandle, Webview};

pub(crate) const RECOVERY_PAGE: &str = "recovery.html";
const RECOVERY_RETRY_READY_SCRIPT: &str = "typeof globalThis.__DSH_RECOVERY_RETRY_READY__ === 'function' && globalThis.__DSH_RECOVERY_RETRY_READY__()";
const DEFAULT_STABLE_WINDOW: Duration = Duration::from_secs(60);
const DEFAULT_LOAD_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_FALLBACK_DELAY: Duration = Duration::from_secs(5);
const DEFAULT_FALLBACK_RELOADS: u32 = 1;

#[derive(Clone, Debug)]
pub(crate) struct RecoveryConfig {
    backoff: Vec<Duration>,
    stable_after: Duration,
    load_timeout: Duration,
    fallback_delay: Duration,
    fallback_reloads: u32,
}

impl Default for RecoveryConfig {
    fn default() -> Self {
        Self {
            backoff: vec![
                Duration::ZERO,
                Duration::from_millis(1_500),
                Duration::from_secs(5),
            ],
            stable_after: DEFAULT_STABLE_WINDOW,
            load_timeout: DEFAULT_LOAD_TIMEOUT,
            fallback_delay: DEFAULT_FALLBACK_DELAY,
            fallback_reloads: DEFAULT_FALLBACK_RELOADS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryTarget {
    Document,
    Fallback,
}

impl RecoveryTarget {
    fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Fallback => "fallback",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoverySkip {
    AppExiting,
    WindowClosed,
    Duplicate,
    Exhausted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryDecision {
    Noop,
    Ignore(RecoverySkip),
    Reload {
        generation: u64,
        target: RecoveryTarget,
        attempt: u32,
        delay: Duration,
    },
    ShowFallback {
        generation: u64,
    },
    Recovered {
        target: RecoveryTarget,
        attempt: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScheduledRecovery {
    pub(crate) target: RecoveryTarget,
    pub(crate) attempt: u32,
}

enum Phase {
    Idle,
    Scheduled {
        generation: u64,
        target: RecoveryTarget,
        attempt: u32,
    },
    Loading {
        generation: u64,
        target: RecoveryTarget,
        attempt: u32,
    },
    Fallback,
    Closed,
}

pub(crate) struct RendererRecovery {
    config: RecoveryConfig,
    phase: Phase,
    generation: u64,
    attempts: u32,
    fallback_reloads: u32,
    settled_at: Option<Instant>,
    last_document_url: Option<String>,
}

impl RendererRecovery {
    pub(crate) fn new(config: RecoveryConfig) -> Self {
        Self {
            config,
            phase: Phase::Idle,
            generation: 0,
            attempts: 0,
            fallback_reloads: 0,
            settled_at: None,
            last_document_url: None,
        }
    }

    pub(crate) fn remember_document(&mut self, url: &str) {
        if is_restorable_document(url) {
            self.last_document_url = Some(url.to_owned());
        }
    }

    pub(crate) fn document_url(&self) -> Option<&str> {
        self.last_document_url.as_deref()
    }

    pub(crate) fn close(&mut self) {
        self.phase = Phase::Closed;
        self.settled_at = None;
    }

    pub(crate) fn observe(
        &mut self,
        event: WebviewLoadState,
        now: Instant,
        app_exiting: bool,
        is_recovery_page: bool,
    ) -> RecoveryDecision {
        match event {
            WebviewLoadState::Started => self.on_load_started(now),
            WebviewLoadState::Finished => self.on_load_finished(now, is_recovery_page),
            WebviewLoadState::Failed => self.on_load_failed(now),
            WebviewLoadState::ProcessGone => self.on_process_gone(now, app_exiting),
        }
    }

    pub(crate) fn on_load_started(&mut self, now: Instant) -> RecoveryDecision {
        if matches!(self.phase, Phase::Idle | Phase::Fallback) {
            self.reset_if_stable(now);
            self.settled_at = None;
        }
        RecoveryDecision::Noop
    }

    pub(crate) fn on_load_finished(
        &mut self,
        now: Instant,
        is_recovery_page: bool,
    ) -> RecoveryDecision {
        match &self.phase {
            Phase::Idle => {
                self.settled_at = (!is_recovery_page).then_some(now);
                RecoveryDecision::Noop
            }
            Phase::Loading {
                generation,
                target,
                attempt,
            } => {
                let (generation, target, attempt) = (*generation, *target, *attempt);
                if is_recovery_page != (target == RecoveryTarget::Fallback) {
                    self.settled_at = None;
                    return self.after_failed_dispatch(generation, target);
                }
                self.settled_at = Some(now);
                self.phase = match target {
                    RecoveryTarget::Document => Phase::Idle,
                    RecoveryTarget::Fallback => Phase::Fallback,
                };
                RecoveryDecision::Recovered { target, attempt }
            }
            Phase::Fallback => {
                self.settled_at = is_recovery_page.then_some(now);
                RecoveryDecision::Noop
            }
            Phase::Scheduled { .. } | Phase::Closed => RecoveryDecision::Noop,
        }
    }

    pub(crate) fn on_load_failed(&mut self, _now: Instant) -> RecoveryDecision {
        match self.phase {
            Phase::Loading {
                generation, target, ..
            } => {
                self.settled_at = None;
                self.after_failed_dispatch(generation, target)
            }
            _ => RecoveryDecision::Noop,
        }
    }

    pub(crate) fn on_process_gone(&mut self, now: Instant, app_exiting: bool) -> RecoveryDecision {
        if app_exiting {
            return RecoveryDecision::Ignore(RecoverySkip::AppExiting);
        }
        match &self.phase {
            Phase::Closed => return RecoveryDecision::Ignore(RecoverySkip::WindowClosed),
            Phase::Scheduled { .. } => return RecoveryDecision::Ignore(RecoverySkip::Duplicate),
            Phase::Idle | Phase::Fallback => self.reset_if_stable(now),
            Phase::Loading { .. } => {}
        }
        let target = match &self.phase {
            Phase::Idle
            | Phase::Loading {
                target: RecoveryTarget::Document,
                ..
            } => RecoveryTarget::Document,
            Phase::Fallback
            | Phase::Loading {
                target: RecoveryTarget::Fallback,
                ..
            } => RecoveryTarget::Fallback,
            Phase::Scheduled { .. } | Phase::Closed => unreachable!(),
        };
        self.settled_at = None;
        match target {
            RecoveryTarget::Document => self.next_document_attempt(),
            RecoveryTarget::Fallback => self.next_fallback_attempt(),
        }
    }

    pub(crate) fn begin_scheduled(&mut self, generation: u64) -> Option<ScheduledRecovery> {
        let (target, attempt) = match &self.phase {
            Phase::Scheduled {
                generation: current,
                target,
                attempt,
            } if *current == generation => (*target, *attempt),
            _ => return None,
        };
        self.phase = Phase::Loading {
            generation,
            target,
            attempt,
        };
        Some(ScheduledRecovery { target, attempt })
    }

    pub(crate) fn on_dispatch_failed(&mut self, generation: u64) -> RecoveryDecision {
        match self.phase {
            Phase::Loading {
                generation: current,
                target,
                ..
            } if current == generation => {
                self.settled_at = None;
                self.after_failed_dispatch(generation, target)
            }
            _ => RecoveryDecision::Noop,
        }
    }

    pub(crate) fn on_timeout(&mut self, generation: u64, _now: Instant) -> RecoveryDecision {
        self.on_dispatch_failed(generation)
    }

    pub(crate) fn retry_from_fallback(&mut self) -> Option<u64> {
        if !matches!(self.phase, Phase::Fallback) {
            return None;
        }
        self.begin_manual_reload()
    }

    pub(crate) fn begin_manual_reload(&mut self) -> Option<u64> {
        if !matches!(self.phase, Phase::Idle | Phase::Fallback) {
            return None;
        }
        self.attempts = 0;
        self.fallback_reloads = 0;
        self.settled_at = None;
        self.generation += 1;
        let generation = self.generation;
        self.phase = Phase::Loading {
            generation,
            target: RecoveryTarget::Document,
            attempt: 0,
        };
        Some(generation)
    }

    pub(crate) fn load_timeout(&self) -> Duration {
        self.config.load_timeout
    }

    pub(crate) fn can_retry_from_fallback(&self) -> bool {
        matches!(self.phase, Phase::Fallback)
    }

    fn reset_if_stable(&mut self, now: Instant) {
        if self.settled_at.is_some_and(|settled| {
            now.saturating_duration_since(settled) >= self.config.stable_after
        }) {
            self.attempts = 0;
            self.fallback_reloads = 0;
        }
    }

    fn next_document_attempt(&mut self) -> RecoveryDecision {
        let index = self.attempts as usize;
        let Some(&delay) = self.config.backoff.get(index) else {
            self.generation += 1;
            let generation = self.generation;
            self.phase = Phase::Loading {
                generation,
                target: RecoveryTarget::Fallback,
                attempt: self.attempts,
            };
            return RecoveryDecision::ShowFallback { generation };
        };
        self.attempts += 1;
        let attempt = self.attempts;
        self.generation += 1;
        let generation = self.generation;
        self.phase = Phase::Scheduled {
            generation,
            target: RecoveryTarget::Document,
            attempt,
        };
        RecoveryDecision::Reload {
            generation,
            target: RecoveryTarget::Document,
            attempt,
            delay,
        }
    }

    fn next_fallback_attempt(&mut self) -> RecoveryDecision {
        if self.fallback_reloads >= self.config.fallback_reloads {
            self.phase = Phase::Fallback;
            self.settled_at = None;
            return RecoveryDecision::Ignore(RecoverySkip::Exhausted);
        }
        self.fallback_reloads += 1;
        let attempt = self.fallback_reloads;
        self.generation += 1;
        let generation = self.generation;
        self.phase = Phase::Scheduled {
            generation,
            target: RecoveryTarget::Fallback,
            attempt,
        };
        RecoveryDecision::Reload {
            generation,
            target: RecoveryTarget::Fallback,
            attempt,
            delay: self.config.fallback_delay,
        }
    }

    fn after_failed_dispatch(
        &mut self,
        generation: u64,
        target: RecoveryTarget,
    ) -> RecoveryDecision {
        if !matches!(
            self.phase,
            Phase::Loading {
                generation: current,
                ..
            } if current == generation
        ) {
            return RecoveryDecision::Noop;
        }
        match target {
            RecoveryTarget::Document => self.next_document_attempt(),
            RecoveryTarget::Fallback => self.next_fallback_attempt(),
        }
    }
}

#[derive(Default)]
pub(crate) struct RendererRecoveries(Mutex<HashMap<String, Arc<Mutex<RendererRecovery>>>>);

impl RendererRecoveries {
    fn get(&self, label: &str) -> Option<Arc<Mutex<RendererRecovery>>> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(label)
            .cloned()
    }

    fn insert(&self, label: &str, state: Arc<Mutex<RendererRecovery>>) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(label.to_owned(), state);
    }

    fn remove(&self, label: &str) -> Option<Arc<Mutex<RendererRecovery>>> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(label)
    }
}

fn recovery_for(app: &AppHandle, label: &str) -> Option<Arc<Mutex<RendererRecovery>>> {
    app.try_state::<RendererRecoveries>()?.get(label)
}

fn lock_recovery(
    state: &Arc<Mutex<RendererRecovery>>,
) -> std::sync::MutexGuard<'_, RendererRecovery> {
    state.lock().unwrap_or_else(|error| error.into_inner())
}

pub(crate) fn install(app: &AppHandle, webview: &Webview, label: &str) {
    if app.try_state::<RendererRecoveries>().is_none() {
        app.manage(RendererRecoveries::default());
    }
    let state = Arc::new(Mutex::new(RendererRecovery::new(RecoveryConfig::default())));
    if let Ok(raw) = webview.url() {
        let mut recovery = lock_recovery(&state);
        remember_current_document(app, &mut recovery, raw.as_str());
    }
    let registry = app.state::<RendererRecoveries>();
    registry.insert(label, state.clone());
    let app_handle = app.clone();
    let view = webview.clone();
    let owner = label.to_owned();
    let hook = on_webview_load_state(webview, move |event| {
        handle_load_state(&app_handle, &view, &owner, &state, event);
    });
    settle_hook_registration(&registry, label, hook);
}

fn settle_hook_registration<E: std::fmt::Display>(
    registry: &RendererRecoveries,
    label: &str,
    result: Result<(), E>,
) -> bool {
    let Err(error) = result else {
        return true;
    };
    if let Some(state) = registry.remove(label) {
        lock_recovery(&state).close();
    }
    log::warn!("[renderer-recovery] window={label} action=hook-registration-failed error={error}");
    false
}

pub(crate) fn mark_window_closing(app: &AppHandle, label: &str) {
    if let Some(state) = recovery_for(app, label) {
        lock_recovery(&state).close();
    }
}

pub(crate) fn mark_app_exiting() {
    crate::APP_EXITING.store(true, Ordering::SeqCst);
}

pub(crate) fn forget(app: &AppHandle, label: &str) {
    let removed = app
        .try_state::<RendererRecoveries>()
        .and_then(|registry| registry.remove(label));
    if let Some(state) = removed {
        lock_recovery(&state).close();
    }
}

fn handle_load_state(
    app: &AppHandle,
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
    event: WebviewLoadState,
) {
    let now = Instant::now();
    let raw_url = webview.url().ok();
    let is_recovery_page = raw_url
        .as_ref()
        .is_some_and(|raw| is_recovery_page_url(app, raw.as_str()));
    let decision = {
        let mut recovery = lock_recovery(state);
        if let Some(raw) = raw_url.as_ref() {
            remember_current_document(app, &mut recovery, raw.as_str());
        }
        recovery.observe(
            event,
            now,
            crate::APP_EXITING.load(Ordering::SeqCst),
            is_recovery_page,
        )
    };
    if event == WebviewLoadState::Finished {
        crate::desktop::zoom::apply_zoom_after_load(app, webview, event);
    }
    execute_decision(app, webview, label, state, decision);
}

fn execute_decision(
    app: &AppHandle,
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
    decision: RecoveryDecision,
) {
    match decision {
        RecoveryDecision::Noop => {}
        RecoveryDecision::Ignore(skip) => {
            log::debug!(
                "[renderer-recovery] window={label} action=ignored reason={skip:?} origin={}",
                current_origin(webview)
            );
        }
        RecoveryDecision::Recovered { target, attempt } => {
            log::info!(
                "[renderer-recovery] window={label} target={} attempt={attempt} action=recovered origin={}",
                target.as_str(),
                current_origin(webview)
            );
        }
        RecoveryDecision::Reload {
            generation,
            target,
            attempt,
            delay,
        } => {
            log::warn!(
                "[renderer-recovery] window={label} target={} attempt={attempt} delay_ms={} action=schedule-reload origin={}",
                target.as_str(),
                delay.as_millis(),
                current_origin(webview)
            );
            spawn_scheduled(app, webview, label, state, generation, delay);
        }
        RecoveryDecision::ShowFallback { generation } => {
            log::warn!(
                "[renderer-recovery] window={label} action=show-fallback origin={}",
                current_origin(webview)
            );
            navigate_fallback(app, webview, label, state, generation);
        }
    }
    notify_retry_ready_if_fallback(webview, label, state);
}

fn retry_ready_script(retryable_fallback: bool, app_exiting: bool) -> Option<&'static str> {
    (retryable_fallback && !app_exiting).then_some(RECOVERY_RETRY_READY_SCRIPT)
}

fn notify_retry_ready_if_fallback(
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
) {
    let retryable = lock_recovery(state).can_retry_from_fallback();
    if !retryable {
        return;
    }
    let Some(script) = retry_ready_script(retryable, crate::APP_EXITING.load(Ordering::SeqCst))
    else {
        return;
    };
    if let Err(error) = webview.eval(script) {
        log::warn!(
            "[renderer-recovery] window={label} action=retry-ready-notify-failed error={error}"
        );
    }
}

fn spawn_scheduled(
    app: &AppHandle,
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
    generation: u64,
    delay: Duration,
) {
    let app = app.clone();
    let view = webview.clone();
    let state = state.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn(async move {
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        let app_main = app.clone();
        let log_label = label.clone();
        let result = app.run_on_main_thread(move || {
            fire_scheduled(&app_main, &view, &label, &state, generation);
        });
        if let Err(error) = result {
            log::warn!(
                "[renderer-recovery] window={log_label} action=schedule-failed error={error}"
            );
        }
    });
}

fn fire_scheduled(
    app: &AppHandle,
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
    generation: u64,
) {
    if crate::APP_EXITING.load(Ordering::SeqCst) {
        return;
    }
    let Some(action) = lock_recovery(state).begin_scheduled(generation) else {
        return;
    };
    let result = match action.target {
        RecoveryTarget::Document => dispatch_document_attempt(app, webview, state),
        RecoveryTarget::Fallback => local_page_url(app, RECOVERY_PAGE).and_then(|url| {
            webview
                .navigate(url)
                .map_err(|error| format!("RENDERER_RECOVERY_NAVIGATE_FAILED: {error}"))
        }),
    };
    match result {
        Ok(()) => {
            log::info!(
                "[renderer-recovery] window={label} target={} attempt={} action=dispatched origin={}",
                action.target.as_str(),
                action.attempt,
                current_origin(webview)
            );
            arm_load_timeout(app, webview, label, state, generation);
        }
        Err(error) => {
            log::warn!(
                "[renderer-recovery] window={label} target={} attempt={} action=dispatch-failed error={error}",
                action.target.as_str(),
                action.attempt
            );
            let decision = {
                let mut recovery = lock_recovery(state);
                recovery.on_dispatch_failed(generation)
            };
            execute_decision(app, webview, label, state, decision);
        }
    }
}

fn navigate_fallback(
    app: &AppHandle,
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
    generation: u64,
) {
    if crate::APP_EXITING.load(Ordering::SeqCst) {
        return;
    }
    let result = local_page_url(app, RECOVERY_PAGE).and_then(|url| {
        webview
            .navigate(url)
            .map_err(|error| format!("RENDERER_RECOVERY_NAVIGATE_FAILED: {error}"))
    });
    match result {
        Ok(()) => {
            log::warn!("[renderer-recovery] window={label} action=fallback-dispatched");
            arm_load_timeout(app, webview, label, state, generation);
        }
        Err(error) => {
            log::warn!(
                "[renderer-recovery] window={label} action=fallback-dispatch-failed error={error}"
            );
            let decision = {
                let mut recovery = lock_recovery(state);
                recovery.on_dispatch_failed(generation)
            };
            execute_decision(app, webview, label, state, decision);
        }
    }
}

fn arm_load_timeout(
    app: &AppHandle,
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
    generation: u64,
) {
    let timeout = lock_recovery(state).load_timeout();
    arm_load_timeout_with(app, webview, label, state, generation, timeout);
}

fn arm_load_timeout_with(
    app: &AppHandle,
    webview: &Webview,
    label: &str,
    state: &Arc<Mutex<RendererRecovery>>,
    generation: u64,
    timeout: Duration,
) {
    let app = app.clone();
    let view = webview.clone();
    let state = state.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(timeout).await;
        if crate::APP_EXITING.load(Ordering::SeqCst) {
            return;
        }
        let app_main = app.clone();
        let log_label = label.clone();
        let result = app.run_on_main_thread(move || {
            let decision = {
                let mut recovery = lock_recovery(&state);
                recovery.on_timeout(generation, Instant::now())
            };
            execute_decision(&app_main, &view, &label, &state, decision);
        });
        if let Err(error) = result {
            log::warn!(
                "[renderer-recovery] window={log_label} action=timeout-arm-failed error={error}"
            );
        }
    });
}

#[tauri::command]
pub(crate) fn retry_harness_renderer(app: AppHandle, webview: Webview) -> Result<(), String> {
    crate::desktop::window::require_shell(&webview)?;
    let label = webview.window().label().to_owned();
    let state = recovery_for(&app, &label).ok_or("RENDERER_RECOVERY_NOT_ACTIVE")?;
    let timeout = {
        let recovery = lock_recovery(&state);
        if !recovery.can_retry_from_fallback() {
            return Err("RENDERER_RECOVERY_NOT_RETRYABLE".into());
        }
        recovery.load_timeout()
    };
    let generation = lock_recovery(&state)
        .retry_from_fallback()
        .ok_or("RENDERER_RECOVERY_NOT_RETRYABLE")?;
    match navigate_remembered_document(&app, &webview, &state) {
        Ok(()) => {
            log::warn!(
                "[renderer-recovery] window={label} action=manual-retry-dispatched origin={}",
                current_origin(&webview)
            );
            arm_load_timeout_with(&app, &webview, &label, &state, generation, timeout);
            Ok(())
        }
        Err(error) => {
            let decision = {
                let mut recovery = lock_recovery(&state);
                recovery.on_dispatch_failed(generation)
            };
            execute_decision(&app, &webview, &label, &state, decision);
            Err(error)
        }
    }
}

fn navigate_remembered_document(
    app: &AppHandle,
    webview: &Webview,
    state: &Arc<Mutex<RendererRecovery>>,
) -> Result<(), String> {
    let stored_url = lock_recovery(state).document_url().map(str::to_owned);
    let url = match stored_url {
        Some(raw) => tauri::Url::parse(&raw)
            .map_err(|error| format!("RENDERER_RECOVERY_URL_INVALID: {error}"))?,
        None => local_page_url(app, "index.html")?,
    };
    webview
        .navigate(url)
        .map_err(|error| format!("RENDERER_RECOVERY_NAVIGATE_FAILED: {error}"))
}

fn dispatch_document_attempt(
    app: &AppHandle,
    webview: &Webview,
    state: &Arc<Mutex<RendererRecovery>>,
) -> Result<(), String> {
    match webview.url() {
        Ok(raw) if !is_recovery_page_url(app, raw.as_str()) => webview
            .reload()
            .map_err(|error| format!("RENDERER_RECOVERY_RELOAD_FAILED: {error}")),
        _ => navigate_remembered_document(app, webview, state),
    }
}

pub(crate) fn reload_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(crate::desktop::builder::MAIN_WINDOW_LABEL) else {
        log::warn!(
            "[renderer-recovery] window=main action=menu-reload-skipped reason=window-missing"
        );
        return;
    };
    let label = window.label().to_owned();
    let webview: &Webview = window.as_ref();
    let Some(state) = recovery_for(app, &label) else {
        log::warn!(
            "[renderer-recovery] window={label} action=menu-reload-skipped reason=state-missing"
        );
        return;
    };
    let (generation, timeout, from_fallback) = {
        let mut recovery = lock_recovery(&state);
        let from_fallback = recovery.can_retry_from_fallback();
        let Some(generation) = recovery.begin_manual_reload() else {
            return;
        };
        (generation, recovery.load_timeout(), from_fallback)
    };
    // Why: renderer 若因 FD 耗尽触发 Mojo MSG_CTRUNC 而永久队头阻塞，进程仍存活，
    // 既不会发 ProcessGone，也不会响应 webContents.reload()（forcefullyCrashRenderer
    // 同样依赖渲染进程消息循环）。Linux 手动刷新时先精确终止该 renderer，让既有
    // ProcessGone 状态机以新 generation 完成 reload；失败则回退原 reload 路径。
    #[cfg(target_os = "linux")]
    if !from_fallback {
        if let Ok(raw_url) = webview.url() {
            if !is_recovery_page_url(app, raw_url.as_str()) {
                let script = renderer_kill_script(raw_url.as_str());
                let app_async = app.clone();
                let view_async = webview.clone();
                let state_async = state.clone();
                let label_async = label.clone();
                tauri::async_runtime::spawn(async move {
                    let kill_result = match app_async
                        .try_state::<tauri_runtime_electron::ElectronClient>()
                        .map(|client_state| client_state.inner().clone())
                    {
                        Some(client) => match client
                            .run(&script)
                            .timeout(Duration::from_secs(5))
                            .await
                        {
                            Ok(output) if output.status.success() => {
                                killed_renderer_pid(&output.stdout)
                            }
                            Ok(output) => {
                                log::warn!(
                                    "[renderer-recovery] window={label_async} action=kill-renderer-command-failed status={:?}",
                                    output.status.code()
                                );
                                None
                            }
                            Err(error) => {
                                log::warn!(
                                    "[renderer-recovery] window={label_async} action=kill-renderer-command-failed error={error}"
                                );
                                None
                            }
                        },
                        None => {
                            log::warn!(
                                "[renderer-recovery] window={label_async} action=kill-renderer-command-failed reason=client-missing"
                            );
                            None
                        }
                    };
                    if crate::APP_EXITING.load(Ordering::SeqCst) {
                        return;
                    }
                    let app_main = app_async.clone();
                    let log_label = label_async.clone();
                    let result = app_async.run_on_main_thread(move || {
                        if !matches!(
                            lock_recovery(&state_async).phase,
                            Phase::Loading { generation: current, .. } if current == generation
                        ) {
                            return;
                        }
                        if let Some(pid) = kill_result {
                            log::warn!(
                                "[renderer-recovery] window={label_async} action=renderer-killed pid={pid} origin={}",
                                redact_endpoint(raw_url.as_str())
                            );
                            arm_load_timeout_with(
                                &app_main,
                                &view_async,
                                &label_async,
                                &state_async,
                                generation,
                                timeout,
                            );
                            return;
                        }
                        match dispatch_document_attempt(&app_main, &view_async, &state_async) {
                            Ok(()) => {
                                log::warn!(
                                    "[renderer-recovery] window={label_async} action=menu-reload-fallback-dispatched origin={}",
                                    current_origin(&view_async)
                                );
                                arm_load_timeout_with(
                                    &app_main,
                                    &view_async,
                                    &label_async,
                                    &state_async,
                                    generation,
                                    timeout,
                                );
                            }
                            Err(error) => {
                                log::warn!(
                                    "[renderer-recovery] window={label_async} action=menu-reload-failed error={error}"
                                );
                                let decision =
                                    lock_recovery(&state_async).on_dispatch_failed(generation);
                                execute_decision(
                                    &app_main,
                                    &view_async,
                                    &label_async,
                                    &state_async,
                                    decision,
                                );
                            }
                        }
                    });
                    if let Err(error) = result {
                        log::warn!(
                            "[renderer-recovery] window={log_label} action=menu-reload-main-dispatch-failed error={error}"
                        );
                    }
                });
                return;
            }
        }
    }
    let result = if from_fallback {
        navigate_remembered_document(app, webview, &state)
    } else {
        dispatch_document_attempt(app, webview, &state)
    };
    match result {
        Ok(()) => {
            log::warn!(
                "[renderer-recovery] window={label} action=menu-reload-dispatched origin={}",
                current_origin(webview)
            );
            arm_load_timeout_with(app, webview, &label, &state, generation, timeout);
        }
        Err(error) => {
            log::warn!(
                "[renderer-recovery] window={label} action=menu-reload-failed error={error}"
            );
            let decision = lock_recovery(&state).on_dispatch_failed(generation);
            execute_decision(app, webview, &label, &state, decision);
        }
    }
}

pub(crate) fn local_page_url(app: &AppHandle, page: &str) -> Result<tauri::Url, String> {
    fn parse_page(raw: &str) -> Result<tauri::Url, String> {
        tauri::Url::parse(raw)
            .map_err(|error| format!("RENDERER_RECOVERY_NAVIGATE_FAILED: {error}"))
    }
    #[cfg(not(debug_assertions))]
    let _ = app;
    #[cfg(debug_assertions)]
    {
        if let Some(dev) = app.config().build.dev_url.as_ref() {
            let base = dev.as_str().trim_end_matches('/');
            return parse_page(&format!("{base}/{page}"));
        }
        if let Ok(dev) = std::env::var("TAURI_DEV_URL") {
            let base = dev.trim_end_matches('/');
            if !base.is_empty() {
                return parse_page(&format!("{base}/{page}"));
            }
        }
    }
    let base = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    parse_page(&format!("{base}/{page}"))
}

pub(crate) fn redact_endpoint(raw: &str) -> String {
    let Ok(url) = tauri::Url::parse(raw) else {
        return "unknown".into();
    };
    let scheme = url.scheme();
    if !matches!(scheme, "http" | "https" | "tauri") {
        return scheme.to_owned();
    }
    let Some(host) = url.host_str() else {
        return scheme.to_owned();
    };
    match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    }
}

fn same_page(expected: &tauri::Url, raw: &str) -> bool {
    let Ok(url) = tauri::Url::parse(raw) else {
        return false;
    };
    url.scheme() == expected.scheme()
        && url.host_str() == expected.host_str()
        && url.port_or_known_default() == expected.port_or_known_default()
        && url.path() == expected.path()
}

fn is_recovery_page_url(app: &AppHandle, raw: &str) -> bool {
    local_page_url(app, RECOVERY_PAGE).is_ok_and(|page| same_page(&page, raw))
}

#[cfg(any(target_os = "linux", test))]
fn renderer_kill_script(raw_url: &str) -> String {
    let target_url = serde_json::to_string(raw_url).unwrap_or_default();
    format!(
        r#"const {{ webContents }} = require('electron');
const targetUrl = {target_url};
const matches = webContents.getAllWebContents().filter((wc) => {{
  try {{
    return !wc.isDestroyed() && wc.getType() === 'window' && wc.getURL() === targetUrl;
  }} catch {{
    return false;
  }}
}});
if (matches.length !== 1) {{
  console.log(JSON.stringify({{ ok: false, reason: 'match-count', count: matches.length }}));
}} else {{
  const pid = matches[0].getOSProcessId();
  if (!Number.isInteger(pid) || pid <= 0 || pid === process.pid) {{
    console.log(JSON.stringify({{ ok: false, reason: 'invalid-pid', pid }}));
  }} else {{
    try {{
      process.kill(pid, 'SIGKILL');
      console.log(JSON.stringify({{ ok: true, pid }}));
    }} catch {{
      console.log(JSON.stringify({{ ok: false, reason: 'kill-failed', pid }}));
    }}
  }}
}}"#
    )
}

#[cfg(any(target_os = "linux", test))]
fn killed_renderer_pid(stdout: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(stdout).ok()?;
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    if value.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
        return None;
    }
    let pid = u32::try_from(value.get("pid")?.as_u64()?).ok()?;
    (pid != 0).then_some(pid)
}

fn is_restorable_document(raw: &str) -> bool {
    let Ok(url) = tauri::Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https" | "tauri")
}

fn rememberable_document(recovery_page: &tauri::Url, raw: &str) -> bool {
    is_restorable_document(raw) && !same_page(recovery_page, raw)
}

fn remember_current_document(app: &AppHandle, recovery: &mut RendererRecovery, raw: &str) {
    if let Ok(page) = local_page_url(app, RECOVERY_PAGE) {
        if rememberable_document(&page, raw) {
            recovery.remember_document(raw);
        }
    } else if is_restorable_document(raw) {
        recovery.remember_document(raw);
    }
}

fn current_origin(webview: &Webview) -> String {
    webview
        .url()
        .map(|raw| redact_endpoint(raw.as_str()))
        .unwrap_or_else(|_| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN_URL: &str = "http://127.0.0.1:3080/?t=1700000000&dshDesktop=1";

    fn state() -> RendererRecovery {
        RendererRecovery::new(RecoveryConfig::default())
    }

    fn reload(decision: RecoveryDecision) -> (u64, RecoveryTarget, u32, Duration) {
        match decision {
            RecoveryDecision::Reload {
                generation,
                target,
                attempt,
                delay,
            } => (generation, target, attempt, delay),
            other => panic!("expected reload, got {other:?}"),
        }
    }

    fn reach_fallback(recovery: &mut RendererRecovery, start: Instant) -> u64 {
        let (first, target, attempt, delay) = reload(recovery.on_process_gone(start, false));
        assert_eq!(
            (first, target, attempt, delay),
            (1, RecoveryTarget::Document, 1, Duration::ZERO)
        );
        assert!(recovery.begin_scheduled(first).is_some());
        assert_eq!(
            recovery.on_load_finished(start + Duration::from_secs(1), false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 1
            }
        );
        let (second, target, attempt, delay) =
            reload(recovery.on_process_gone(start + Duration::from_secs(2), false));
        assert_eq!(
            (second, target, attempt, delay),
            (2, RecoveryTarget::Document, 2, Duration::from_millis(1_500))
        );
        assert!(recovery.begin_scheduled(second).is_some());
        let (third, target, attempt, delay) =
            reload(recovery.on_load_failed(start + Duration::from_secs(3)));
        assert_eq!(
            (third, target, attempt, delay),
            (3, RecoveryTarget::Document, 3, Duration::from_secs(5))
        );
        assert!(recovery.begin_scheduled(third).is_some());
        match recovery.on_timeout(third, start + Duration::from_secs(30)) {
            RecoveryDecision::ShowFallback { generation } => {
                assert_eq!(generation, 4);
                assert!(recovery.begin_scheduled(third).is_none());
                assert_eq!(
                    recovery.on_load_finished(start + Duration::from_secs(31), true),
                    RecoveryDecision::Recovered {
                        target: RecoveryTarget::Fallback,
                        attempt: 3,
                    }
                );
                generation
            }
            other => panic!("expected fallback, got {other:?}"),
        }
    }

    fn exhaust_manual_retry(
        recovery: &mut RendererRecovery,
        now: Instant,
        timeout: bool,
    ) -> &'static str {
        let generation = match &recovery.phase {
            Phase::Loading {
                generation,
                target: RecoveryTarget::Document,
                ..
            } => *generation,
            _ => panic!("expected manual retry loading document"),
        };
        let mut decision = if timeout {
            recovery.on_timeout(generation, now)
        } else {
            recovery.on_load_failed(now)
        };
        loop {
            match decision {
                RecoveryDecision::Reload {
                    generation,
                    target: RecoveryTarget::Document,
                    ..
                } => {
                    assert!(recovery.begin_scheduled(generation).is_some());
                    decision = if timeout {
                        recovery.on_timeout(generation, now + Duration::from_secs(30))
                    } else {
                        recovery.on_load_failed(now + Duration::from_secs(1))
                    };
                }
                RecoveryDecision::ShowFallback { .. } => {
                    assert_eq!(
                        recovery.on_load_finished(now + Duration::from_secs(40), true),
                        RecoveryDecision::Recovered {
                            target: RecoveryTarget::Fallback,
                            attempt: 3,
                        }
                    );
                    break;
                }
                other => panic!("unexpected decision {other:?}"),
            }
        }
        retry_ready_script(recovery.can_retry_from_fallback(), false)
            .expect("fallback stays retryable")
    }

    #[test]
    fn clean_exit_schedules_reload_and_ignores_duplicate_signal() {
        let mut recovery = state();
        let now = Instant::now();
        assert_eq!(
            recovery.observe(WebviewLoadState::ProcessGone, now, false, false),
            RecoveryDecision::Reload {
                generation: 1,
                target: RecoveryTarget::Document,
                attempt: 1,
                delay: Duration::ZERO,
            }
        );
        assert_eq!(
            recovery.observe(WebviewLoadState::ProcessGone, now, false, false),
            RecoveryDecision::Ignore(RecoverySkip::Duplicate)
        );
        let action = recovery
            .begin_scheduled(1)
            .expect("scheduled reload is claimable once");
        assert_eq!(action.target, RecoveryTarget::Document);
        assert_eq!(action.attempt, 1);
        assert!(recovery.begin_scheduled(1).is_none());
    }

    #[test]
    fn repeated_failures_back_off_then_show_fallback_after_three_attempts() {
        let mut recovery = state();
        let now = Instant::now();
        let (generation, target, attempt, delay) = reload(recovery.on_process_gone(now, false));
        assert_eq!(
            (generation, target, attempt, delay),
            (1, RecoveryTarget::Document, 1, Duration::ZERO)
        );
        assert!(recovery.begin_scheduled(1).is_some());
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(1), false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 1
            }
        );

        let (generation, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_secs(2), false));
        assert_eq!(
            (generation, target, attempt, delay),
            (2, RecoveryTarget::Document, 2, Duration::from_millis(1_500))
        );
        assert!(recovery.begin_scheduled(generation).is_some());
        let (generation, target, attempt, delay) =
            reload(recovery.on_load_failed(now + Duration::from_secs(3)));
        assert_eq!(
            (generation, target, attempt, delay),
            (3, RecoveryTarget::Document, 3, Duration::from_secs(5))
        );
        assert!(recovery.begin_scheduled(generation).is_some());
        assert_eq!(
            recovery.on_timeout(generation, now + Duration::from_secs(33)),
            RecoveryDecision::ShowFallback { generation: 4 }
        );
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(34), true),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Fallback,
                attempt: 3
            }
        );
        assert!(recovery.can_retry_from_fallback());
    }

    #[test]
    fn crash_before_reload_finishes_counts_as_a_failed_attempt() {
        let mut recovery = state();
        let now = Instant::now();
        let (generation, ..) = reload(recovery.on_process_gone(now, false));
        assert!(recovery.begin_scheduled(generation).is_some());
        let (next, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_millis(100), false));
        assert_eq!(next, generation + 1);
        assert_eq!(target, RecoveryTarget::Document);
        assert_eq!(attempt, 2);
        assert_eq!(delay, Duration::from_millis(1_500));
        assert!(recovery.begin_scheduled(generation).is_none());
        assert_eq!(
            recovery.on_timeout(generation, now + Duration::from_secs(10)),
            RecoveryDecision::Noop
        );
        assert!(recovery.begin_scheduled(next).is_some());
        let (third, target, attempt, delay) =
            reload(recovery.on_timeout(next, now + Duration::from_secs(20)));
        assert_eq!(
            (third, target, attempt, delay),
            (
                next + 1,
                RecoveryTarget::Document,
                3,
                Duration::from_secs(5)
            )
        );
    }

    #[test]
    fn dispatch_failure_advances_budget_and_stale_generations_are_ignored() {
        let mut recovery = state();
        let now = Instant::now();
        let (generation, ..) = reload(recovery.on_process_gone(now, false));
        assert!(recovery.begin_scheduled(generation).is_some());
        let (next, target, attempt, delay) = reload(recovery.on_dispatch_failed(generation));
        assert_eq!(
            (next, target, attempt, delay),
            (
                generation + 1,
                RecoveryTarget::Document,
                2,
                Duration::from_millis(1_500)
            )
        );
        assert_eq!(
            recovery.on_dispatch_failed(generation),
            RecoveryDecision::Noop
        );
        assert_eq!(recovery.on_dispatch_failed(next), RecoveryDecision::Noop);
    }

    #[test]
    fn stable_sixty_second_window_resets_budget_for_a_new_incident() {
        let mut recovery = state();
        let now = Instant::now();
        let (generation, ..) = reload(recovery.on_process_gone(now, false));
        assert!(recovery.begin_scheduled(generation).is_some());
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(1), false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 1
            }
        );
        let (_, _, attempt, _) =
            reload(recovery.on_process_gone(now + Duration::from_secs(59), false));
        assert_eq!(attempt, 2);
        let mut fresh = state();
        let (generation, ..) = reload(fresh.on_process_gone(now, false));
        assert!(fresh.begin_scheduled(generation).is_some());
        fresh.on_load_finished(now + Duration::from_secs(1), false);
        let (_, target, attempt, delay) =
            reload(fresh.on_process_gone(now + Duration::from_secs(61), false));
        assert_eq!(
            (target, attempt, delay),
            (RecoveryTarget::Document, 1, Duration::ZERO)
        );
    }

    #[test]
    fn navigation_start_clears_previous_stable_timestamp() {
        let mut recovery = state();
        let now = Instant::now();
        let (generation, ..) = reload(recovery.on_process_gone(now, false));
        assert!(recovery.begin_scheduled(generation).is_some());
        recovery.on_load_finished(now + Duration::from_secs(1), false);
        assert_eq!(
            recovery.on_load_started(now + Duration::from_secs(2)),
            RecoveryDecision::Noop
        );
        let (_, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_secs(70), false));
        assert_eq!(
            (target, attempt, delay),
            (RecoveryTarget::Document, 2, Duration::from_millis(1_500))
        );
    }

    #[test]
    fn navigation_after_stable_window_keeps_reset_budget() {
        let mut recovery = state();
        let now = Instant::now();
        let (generation, ..) = reload(recovery.on_process_gone(now, false));
        assert!(recovery.begin_scheduled(generation).is_some());
        recovery.on_load_finished(now + Duration::from_secs(1), false);
        assert_eq!(
            recovery.on_load_started(now + Duration::from_secs(62)),
            RecoveryDecision::Noop
        );
        let (_, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_secs(63), false));
        assert_eq!(
            (target, attempt, delay),
            (RecoveryTarget::Document, 1, Duration::ZERO)
        );
    }

    #[test]
    fn fallback_navigation_after_stable_window_resets_spent_fallback_budget() {
        let mut recovery = state();
        let now = Instant::now();
        reach_fallback(&mut recovery, now);
        let (generation, ..) =
            reload(recovery.on_process_gone(now + Duration::from_secs(32), false));
        assert!(recovery.begin_scheduled(generation).is_some());
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(40), true),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Fallback,
                attempt: 1,
            }
        );
        assert_eq!(
            recovery.on_load_started(now + Duration::from_secs(105)),
            RecoveryDecision::Noop
        );
        let (_, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_secs(106), false));
        assert_eq!(
            (target, attempt, delay),
            (RecoveryTarget::Fallback, 1, Duration::from_secs(5))
        );
    }

    #[test]
    fn normal_app_exit_and_closed_window_never_resurrect_the_renderer() {
        let now = Instant::now();
        let mut exiting = state();
        assert_eq!(
            exiting.on_process_gone(now, true),
            RecoveryDecision::Ignore(RecoverySkip::AppExiting)
        );
        assert_eq!(
            exiting.on_process_gone(now, true),
            RecoveryDecision::Ignore(RecoverySkip::AppExiting)
        );
        let (generation, ..) = reload(exiting.on_process_gone(now, false));
        assert!(exiting.begin_scheduled(generation).is_some());
        assert_eq!(
            exiting.on_process_gone(now + Duration::from_secs(1), true),
            RecoveryDecision::Ignore(RecoverySkip::AppExiting)
        );
        assert_eq!(
            exiting.on_process_gone(now + Duration::from_secs(64), true),
            RecoveryDecision::Ignore(RecoverySkip::AppExiting)
        );

        let mut closed = state();
        closed.close();
        assert_eq!(
            closed.on_process_gone(now, false),
            RecoveryDecision::Ignore(RecoverySkip::WindowClosed)
        );
        assert_eq!(closed.on_load_finished(now, false), RecoveryDecision::Noop);
        assert_eq!(closed.on_load_failed(now), RecoveryDecision::Noop);
    }

    #[test]
    fn manual_retry_from_fallback_restores_document_and_resets_budget() {
        let mut recovery = state();
        let now = Instant::now();
        assert!(recovery.retry_from_fallback().is_none());
        recovery.remember_document(TOKEN_URL);
        let fallback_generation = reach_fallback(&mut recovery, now);
        assert_eq!(fallback_generation, 4);
        let retry_generation = recovery
            .retry_from_fallback()
            .expect("fallback allows manual retry");
        assert_eq!(retry_generation, 5);
        assert!(recovery.retry_from_fallback().is_none());
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(40), false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 0
            }
        );
        let (generation, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_secs(41), false));
        assert_eq!(
            (generation, target, attempt, delay),
            (6, RecoveryTarget::Document, 1, Duration::ZERO)
        );
        assert_eq!(recovery.document_url(), Some(TOKEN_URL));
    }

    #[test]
    fn failed_or_timed_out_manual_retry_returns_to_retryable_fallback_and_notifies_page() {
        let now = Instant::now();
        for timeout in [false, true] {
            let mut recovery = state();
            recovery.remember_document(TOKEN_URL);
            reach_fallback(&mut recovery, now);
            assert!(recovery.can_retry_from_fallback());
            let generation = recovery
                .retry_from_fallback()
                .expect("fallback allows retry");
            assert_eq!(generation, 5);
            assert!(!recovery.can_retry_from_fallback());
            let script = exhaust_manual_retry(&mut recovery, now, timeout);
            assert_eq!(script, RECOVERY_RETRY_READY_SCRIPT);
            assert!(recovery.can_retry_from_fallback());
            assert_eq!(recovery.document_url(), Some(TOKEN_URL));
            assert!(recovery.retry_from_fallback().is_some());
        }
    }

    #[test]
    fn retry_ready_script_is_only_dispatched_for_retryable_fallback() {
        assert_eq!(
            retry_ready_script(true, false),
            Some(RECOVERY_RETRY_READY_SCRIPT)
        );
        assert_eq!(retry_ready_script(false, false), None);
        assert_eq!(retry_ready_script(true, true), None);
    }

    #[test]
    fn failed_hook_registration_rolls_back_and_closes_only_that_window() {
        let registry = RendererRecoveries::default();
        let existing = Arc::new(Mutex::new(state()));
        let failed = Arc::new(Mutex::new(state()));
        registry.insert("main", existing.clone());
        registry.insert("settings", failed.clone());

        assert!(!settle_hook_registration(
            &registry,
            "settings",
            Err::<(), &str>("hook unavailable"),
        ));
        assert!(registry.get("settings").is_none());
        assert!(registry.get("main").is_some());
        assert!(matches!(lock_recovery(&failed).phase, Phase::Closed));
        assert!(!matches!(lock_recovery(&existing).phase, Phase::Closed));

        assert!(settle_hook_registration(
            &registry,
            "main",
            Ok::<(), &str>(()),
        ));
        assert!(registry.get("main").is_some());
        assert!(!matches!(lock_recovery(&existing).phase, Phase::Closed));
    }

    #[test]
    fn finished_on_recovery_page_never_counts_as_document_recovery() {
        let mut recovery = state();
        let now = Instant::now();
        recovery.remember_document(TOKEN_URL);
        reach_fallback(&mut recovery, now);
        let retry_generation = recovery
            .retry_from_fallback()
            .expect("fallback allows retry");
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(40), true),
            RecoveryDecision::Reload {
                generation: retry_generation + 1,
                target: RecoveryTarget::Document,
                attempt: 1,
                delay: Duration::ZERO,
            }
        );
        assert!(recovery.begin_scheduled(retry_generation + 1).is_some());
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(41), false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 1,
            }
        );
        assert_eq!(recovery.document_url(), Some(TOKEN_URL));
    }

    #[test]
    fn fallback_finishing_on_document_page_is_not_treated_as_fallback_ready() {
        let mut recovery = state();
        let now = Instant::now();
        reach_fallback(&mut recovery, now);
        let (generation, ..) =
            reload(recovery.on_process_gone(now + Duration::from_secs(32), false));
        assert!(recovery.begin_scheduled(generation).is_some());
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(40), false),
            RecoveryDecision::Ignore(RecoverySkip::Exhausted)
        );
        assert!(recovery.can_retry_from_fallback());
    }

    #[test]
    fn fallback_renderer_exit_is_bounded_and_never_loops_forever() {
        let mut recovery = state();
        let now = Instant::now();
        reach_fallback(&mut recovery, now);
        let (generation, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_secs(32), false));
        assert_eq!(
            (target, attempt, delay),
            (RecoveryTarget::Fallback, 1, Duration::from_secs(5))
        );
        assert!(recovery.begin_scheduled(generation).is_some());
        assert_eq!(
            recovery.on_timeout(generation, now + Duration::from_secs(60)),
            RecoveryDecision::Ignore(RecoverySkip::Exhausted)
        );
        assert!(recovery.can_retry_from_fallback());
        assert_eq!(
            recovery.on_process_gone(now + Duration::from_secs(61), false),
            RecoveryDecision::Ignore(RecoverySkip::Exhausted)
        );
        assert!(recovery.retry_from_fallback().is_some());
    }

    #[test]
    fn normal_load_events_outside_recovery_are_inert() {
        let mut recovery = state();
        let now = Instant::now();
        assert_eq!(recovery.on_load_started(now), RecoveryDecision::Noop);
        assert_eq!(
            recovery.on_load_finished(now, false),
            RecoveryDecision::Noop
        );
        assert_eq!(recovery.on_load_failed(now), RecoveryDecision::Noop);
        assert_eq!(recovery.on_timeout(0, now), RecoveryDecision::Noop);
        assert!(recovery.begin_scheduled(0).is_none());
        assert!(!recovery.can_retry_from_fallback());
    }

    #[test]
    fn recovery_page_identity_requires_local_origin_and_is_not_remembered() {
        let local = tauri::Url::parse("http://tauri.localhost/recovery.html").unwrap();
        assert!(same_page(
            &local,
            "http://tauri.localhost/recovery.html?t=2#frag"
        ));
        assert!(rememberable_document(&local, TOKEN_URL));
        assert!(!rememberable_document(
            &local,
            "http://tauri.localhost/recovery.html?t=2"
        ));
        assert!(rememberable_document(
            &local,
            "http://127.0.0.1:3080/recovery.html"
        ));
        assert!(rememberable_document(
            &local,
            "https://tauri.localhost/recovery.html"
        ));
        assert!(!same_page(&local, "https://tauri.localhost/recovery.html"));
        assert!(!rememberable_document(&local, "about:blank"));
        let linux = tauri::Url::parse("tauri://localhost/recovery.html").unwrap();
        assert!(same_page(&linux, "tauri://localhost/recovery.html"));
        assert!(!same_page(&linux, "http://127.0.0.1:3080/recovery.html"));
        assert!(!same_page(&linux, "tauri://localhost/recovery.html/extra"));

        let mut recovery = state();
        recovery.remember_document(TOKEN_URL);
        recovery.remember_document("about:blank");
        assert_eq!(recovery.document_url(), Some(TOKEN_URL));
        recovery.remember_document("http://127.0.0.1:3080/recovery.html");
        assert_eq!(
            recovery.document_url(),
            Some("http://127.0.0.1:3080/recovery.html")
        );
    }

    #[test]
    fn manual_menu_reload_from_idle_resets_budget_and_is_rejected_while_busy() {
        let mut recovery = state();
        let now = Instant::now();
        let generation = recovery
            .begin_manual_reload()
            .expect("idle window allows manual reload");
        assert_eq!(generation, 1);
        assert_eq!(
            recovery.on_load_finished(now, false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 0,
            }
        );
        let (first, ..) = reload(recovery.on_process_gone(now, false));
        assert!(recovery.begin_scheduled(first).is_some());
        recovery.on_load_finished(now + Duration::from_secs(1), false);
        let generation = recovery
            .begin_manual_reload()
            .expect("idle window allows manual reload after recovery");
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(2), false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 0,
            }
        );
        let (_, target, attempt, delay) =
            reload(recovery.on_process_gone(now + Duration::from_secs(3), false));
        assert_eq!(
            (target, attempt, delay),
            (RecoveryTarget::Document, 1, Duration::ZERO)
        );
        assert!(recovery.begin_manual_reload().is_none());
        assert!(generation > first);
    }

    #[test]
    fn log_endpoint_redaction_strips_credentials_path_query_and_fragment() {
        let raw = "http://user:secret@127.0.0.1:3080/private/path?token=topsecret#frag";
        let redacted = redact_endpoint(raw);
        assert_eq!(redacted, "http://127.0.0.1:3080");
        assert!(!redacted.contains("user"));
        assert!(!redacted.contains("secret"));
        assert!(!redacted.contains("token"));
        assert!(!redacted.contains("private"));
        assert_eq!(
            redact_endpoint("https://example.com/a?b=c#d"),
            "https://example.com"
        );
        assert_eq!(
            redact_endpoint("tauri://localhost/recovery.html?token=x"),
            "tauri://localhost"
        );
        assert_eq!(redact_endpoint("file:///home/user/secret"), "file");
        assert_eq!(redact_endpoint("not a url token=secret"), "unknown");
    }

    #[test]
    fn renderer_kill_script_embeds_exact_url_literal() {
        let raw = "http://127.0.0.1:3080/?t=\"q\"\\p\nline'${process.pid}`中文";
        let script = renderer_kill_script(raw);
        let literal_line = script
            .lines()
            .find_map(|line| line.strip_prefix("const targetUrl = ").and_then(|rest| rest.strip_suffix(';')))
            .expect("targetUrl assignment line exists");
        let decoded: String =
            serde_json::from_str(literal_line).expect("targetUrl literal is valid JSON string");
        assert_eq!(decoded, raw);
        assert!(script.contains("matches.length !== 1"));
        assert!(script.contains("pid === process.pid"));
        assert!(script.contains("process.kill(pid, 'SIGKILL')"));
    }

    #[test]
    fn killed_renderer_pid_parses_only_last_success_line() {
        assert_eq!(
            killed_renderer_pid(b"{\"ok\":true,\"pid\":4321}\n"),
            Some(4321)
        );
        assert_eq!(
            killed_renderer_pid(b"noise\n{\"ok\":true,\"pid\":42}\n\n"),
            Some(42)
        );
        assert_eq!(
            killed_renderer_pid(
                b"{\"ok\":true,\"pid\":123}\n{\"ok\":false,\"reason\":\"match-count\",\"count\":0}\n"
            ),
            None
        );
        for invalid in [
            &b""[..],
            b"   \n",
            b"not json\n",
            b"{\"ok\":true,\"pid\":0}",
            b"{\"ok\":true,\"pid\":-1}",
            b"{\"ok\":true,\"pid\":4294967296}",
            b"{\"ok\":true,\"pid\":\"123\"}",
            b"{\"ok\":true}",
            b"{\"ok\":1,\"pid\":123}",
            b"{\"ok\":false,\"pid\":123}\n{\"ok\":true,\"pid\":456}\nTRAILING",
        ] {
            assert_eq!(killed_renderer_pid(invalid), None, "input: {invalid:?}");
        }
    }

    #[test]
    fn manual_reload_kill_process_gone_schedules_reload_and_invalidates_safety_timeout() {
        let mut recovery = state();
        let now = Instant::now();
        let manual_generation = recovery
            .begin_manual_reload()
            .expect("idle recovery accepts manual reload");
        assert_eq!(manual_generation, 1);

        assert_eq!(
            recovery.on_process_gone(now, false),
            RecoveryDecision::Reload {
                generation: 2,
                target: RecoveryTarget::Document,
                attempt: 1,
                delay: Duration::ZERO,
            }
        );
        assert_eq!(
            recovery.on_timeout(manual_generation, now + Duration::from_secs(30)),
            RecoveryDecision::Noop
        );
        assert!(recovery.begin_scheduled(2).is_some());
        assert_eq!(
            recovery.on_timeout(manual_generation, now + Duration::from_secs(60)),
            RecoveryDecision::Noop
        );
        assert!(recovery.begin_manual_reload().is_none());
        assert_eq!(
            recovery.on_load_finished(now + Duration::from_secs(2), false),
            RecoveryDecision::Recovered {
                target: RecoveryTarget::Document,
                attempt: 1,
            }
        );
    }

    #[test]
    fn manual_reload_missing_process_gone_falls_back_via_safety_timeout() {
        let mut recovery = state();
        let now = Instant::now();
        let manual_generation = recovery
            .begin_manual_reload()
            .expect("idle recovery accepts manual reload");
        assert_eq!(manual_generation, 1);

        assert_eq!(
            recovery.on_timeout(manual_generation, now + Duration::from_secs(30)),
            RecoveryDecision::Reload {
                generation: 2,
                target: RecoveryTarget::Document,
                attempt: 1,
                delay: Duration::ZERO,
            }
        );
        assert_eq!(
            recovery.on_process_gone(now + Duration::from_secs(31), false),
            RecoveryDecision::Ignore(RecoverySkip::Duplicate)
        );
    }

    #[test]
    fn manual_reload_failed_kill_fallback_dispatch_failure_uses_existing_budget() {
        let mut recovery = state();
        let manual_generation = recovery
            .begin_manual_reload()
            .expect("idle recovery accepts manual reload");
        assert_eq!(
            recovery.on_dispatch_failed(manual_generation),
            RecoveryDecision::Reload {
                generation: 2,
                target: RecoveryTarget::Document,
                attempt: 1,
                delay: Duration::ZERO,
            }
        );
    }
}
