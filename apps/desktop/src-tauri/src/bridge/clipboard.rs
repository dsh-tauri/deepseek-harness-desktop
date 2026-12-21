#[cfg(target_os = "linux")]
mod x11_owner {
    use std::sync::mpsc::{self, SyncSender};
    use std::sync::{Mutex, OnceLock};

    struct Request {
        text: String,
        reply: SyncSender<Result<(), String>>,
    }

    static SENDER: OnceLock<Option<Mutex<mpsc::Sender<Request>>>> = OnceLock::new();

    fn sender() -> Option<&'static Mutex<mpsc::Sender<Request>>> {
        SENDER
            .get_or_init(|| {
                let (sender, receiver) = mpsc::channel::<Request>();
                let spawned = std::thread::Builder::new()
                    .name("x11-clipboard-owner".into())
                    .spawn(move || {
                        let mut clipboard = None;
                        for request in receiver {
                            if clipboard.is_none() {
                                match arboard::Clipboard::new() {
                                    Ok(created) => clipboard = Some(created),
                                    Err(error) => {
                                        let _ = request.reply.send(Err(format!(
                                            "CLIPBOARD_TEXT_ACCESS: {error}"
                                        )));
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
                    });
                match spawned {
                    Ok(_) => Some(Mutex::new(sender)),
                    Err(error) => {
                        log::warn!("CLIPBOARD_X11_OWNER_FAILED: {error}");
                        None
                    }
                }
            })
            .as_ref()
    }

    pub(super) fn write(text: String) -> Result<(), String> {
        let guard = sender()
            .ok_or_else(|| {
                "CLIPBOARD_X11_OWNER_FAILED: clipboard owner thread unavailable".to_string()
            })?
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let (reply, result) = mpsc::sync_channel(1);
        guard
            .send(Request { text, reply })
            .map_err(|_| "CLIPBOARD_TEXT_WRITE: X11 clipboard owner stopped".to_string())?;
        drop(guard);
        result
            .recv()
            .map_err(|_| "CLIPBOARD_TEXT_WRITE: X11 clipboard owner stopped".to_string())?
    }
}

#[tauri::command]
pub async fn read_clipboard_text() -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(|| {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|error| format!("CLIPBOARD_TEXT_ACCESS: {error}"))?;
        match clipboard.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(format!("CLIPBOARD_TEXT_READ: {error}")),
        }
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
    tokio::task::spawn_blocking(move || write_text(text))
        .await
        .map_err(|error| format!("CLIPBOARD_TEXT_TASK: {error}"))?
}
