use std::sync::Mutex;

#[cfg(target_os = "linux")]
mod x11_owner {
    use std::sync::mpsc::{self, SyncSender};
    use std::sync::Mutex as StdMutex;

    struct Request {
        text: String,
        reply: SyncSender<Result<(), String>>,
    }

    static SENDER: StdMutex<Option<mpsc::Sender<Request>>> = StdMutex::new(None);

    pub(super) fn initialize<T: Clone>(
        slot: &mut Option<T>,
        create: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        if let Some(existing) = slot.as_ref() {
            return Ok(existing.clone());
        }
        let value = create()?;
        *slot = Some(value.clone());
        Ok(value)
    }

    fn spawn_owner() -> Result<mpsc::Sender<Request>, String> {
        let (sender, receiver) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("x11-clipboard-owner".into())
            .spawn(move || {
                let mut clipboard = None;
                for request in receiver {
                    if clipboard.is_none() {
                        match arboard::Clipboard::new() {
                            Ok(created) => clipboard = Some(created),
                            Err(error) => {
                                let _ = request
                                    .reply
                                    .send(Err(format!("CLIPBOARD_TEXT_ACCESS: {error}")));
                                continue;
                            }
                        }
                    }
                    let result = match clipboard.as_mut() {
                        Some(active) => active.set_text(request.text).map_err(|error| {
                            format!("CLIPBOARD_TEXT_WRITE: {error}")
                        }),
                        None => Err("CLIPBOARD_TEXT_ACCESS: clipboard unavailable".into()),
                    };
                    if result.is_err() {
                        clipboard = None;
                    }
                    let _ = request.reply.send(result);
                }
            })
            .map_err(|error| format!("CLIPBOARD_X11_OWNER_FAILED: {error}"))?;
        Ok(sender)
    }

    pub(super) fn write(text: String) -> Result<(), String> {
        let mut guard = SENDER
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let sender = initialize(&mut *guard, spawn_owner)?;
        let (reply, result) = mpsc::sync_channel(1);
        if sender.send(Request { text, reply }).is_err() {
            *guard = None;
            return Err("CLIPBOARD_TEXT_WRITE: X11 clipboard owner stopped".to_string());
        }
        drop(guard);
        result
            .recv()
            .map_err(|_| "CLIPBOARD_TEXT_WRITE: X11 clipboard owner stopped".to_string())?
    }
}

const PROTECTED_LIMIT: usize = 32;

#[derive(Default)]
struct ClipboardState {
    protected: Vec<String>,
}

impl ClipboardState {
    fn protect(&mut self, text: String) {
        if self.protected.contains(&text) {
            return;
        }
        if self.protected.len() >= PROTECTED_LIMIT {
            self.protected.remove(0);
        }
        self.protected.push(text);
    }

    fn hides(&self, text: &str) -> bool {
        self.protected.iter().any(|credential| credential == text)
    }
}

static STATE: Mutex<ClipboardState> = Mutex::new(ClipboardState {
    protected: Vec::new(),
});

fn visible_clipboard_text(text: Option<String>, state: &ClipboardState) -> Option<String> {
    match text {
        Some(text) if state.hides(&text) => None,
        other => other,
    }
}

#[tauri::command]
pub async fn read_clipboard_text() -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(|| {
        let state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        let mut clipboard =
            arboard::Clipboard::new().map_err(|error| format!("CLIPBOARD_TEXT_ACCESS: {error}"))?;
        let text = match clipboard.get_text() {
            Ok(text) => Some(text),
            Err(arboard::Error::ContentNotAvailable) => None,
            Err(error) => return Err(format!("CLIPBOARD_TEXT_READ: {error}")),
        };
        Ok(visible_clipboard_text(text, &state))
    })
    .await
    .map_err(|error| format!("CLIPBOARD_TEXT_TASK: {error}"))?
}

fn write_text(text: String) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return x11_owner::write(text);
    }
    let mut clipboard =
        arboard::Clipboard::new().map_err(|error| format!("CLIPBOARD_TEXT_ACCESS: {error}"))?;
    clipboard
        .set_text(text)
        .map_err(|error| format!("CLIPBOARD_TEXT_WRITE: {error}"))
}

#[tauri::command]
pub async fn write_clipboard_text(text: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let _state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        write_text(text)
    })
    .await
    .map_err(|error| format!("CLIPBOARD_TEXT_TASK: {error}"))?
}

pub(crate) async fn write_protected_clipboard_text(text: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        write_text(text.clone())?;
        state.protect(text);
        Ok(())
    })
    .await
    .map_err(|error| format!("CLIPBOARD_TEXT_TASK: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::{ClipboardState, PROTECTED_LIMIT, visible_clipboard_text};

    #[test]
    fn every_protected_login_link_stays_hidden_from_clipboard_readers() {
        let first = "http://127.0.0.1:3080/?token=first".to_string();
        let second = "http://127.0.0.1:3081/?token=second".to_string();
        let mut state = ClipboardState::default();
        state.protect(first.clone());
        state.protect(second.clone());
        assert_eq!(visible_clipboard_text(Some(first.clone()), &state), None);
        assert_eq!(
            visible_clipboard_text(Some(second.clone()), &state),
            None
        );
        assert_eq!(
            visible_clipboard_text(Some("plain text".into()), &state),
            Some("plain text".to_string())
        );
        assert_eq!(
            visible_clipboard_text(Some(first), &ClipboardState::default()),
            Some("http://127.0.0.1:3080/?token=first".to_string())
        );
        assert_eq!(visible_clipboard_text(None, &state), None);
        for index in 0..PROTECTED_LIMIT + 4 {
            state.protect(format!("http://127.0.0.1:3080/?token={index}"));
        }
        assert_eq!(state.protected.len(), PROTECTED_LIMIT);
        assert!(state.hides(&format!(
            "http://127.0.0.1:3080/?token={}",
            PROTECTED_LIMIT + 3
        )));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod x11_owner_tests {
    use super::x11_owner::initialize;

    #[test]
    fn x11_owner_initialization_retries_after_failure() {
        let mut slot = None;
        assert_eq!(
            initialize(&mut slot, || Err::<String, _>("temporary".into())).unwrap_err(),
            "temporary"
        );
        assert!(slot.is_none());
        assert_eq!(
            initialize(&mut slot, || Ok("owner".to_string())).unwrap(),
            "owner"
        );
        assert_eq!(
            initialize(&mut slot, || Ok("replacement".to_string())).unwrap(),
            "owner"
        );
        assert_eq!(slot.as_deref(), Some("owner"));
    }
}
