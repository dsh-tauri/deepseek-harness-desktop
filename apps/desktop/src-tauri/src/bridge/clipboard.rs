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

struct ClipboardState {
    protected: Option<String>,
}

static STATE: Mutex<ClipboardState> = Mutex::new(ClipboardState { protected: None });

fn visible_clipboard_text(text: Option<String>, protected: Option<&str>) -> Option<String> {
    if let (Some(text), Some(protected)) = (&text, protected)
        && text == protected
    {
        return None;
    }
    text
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
        Ok(visible_clipboard_text(text, state.protected.as_deref()))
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
        state.protected = Some(text);
        Ok(())
    })
    .await
    .map_err(|error| format!("CLIPBOARD_TEXT_TASK: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::visible_clipboard_text;

    #[test]
    fn protected_login_link_is_hidden_from_clipboard_readers() {
        let link = "http://127.0.0.1:3080/?token=test".to_string();
        assert_eq!(
            visible_clipboard_text(Some(link.clone()), Some(&link)),
            None
        );
        assert_eq!(
            visible_clipboard_text(Some("plain text".into()), Some(&link)),
            Some("plain text".to_string())
        );
        assert_eq!(visible_clipboard_text(Some(link.clone()), None), Some(link));
        assert_eq!(visible_clipboard_text(None, Some("secret")), None);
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
