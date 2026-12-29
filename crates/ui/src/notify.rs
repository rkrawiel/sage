//! System notifications, for task reminders. Windows shows a toast through
//! WinRT; elsewhere `notify-send` (libnotify) is asked to, when it is
//! installed. A notification that is clicked comes back through [`listen`] as
//! the token it was shown with, so the app can open the task and raise its
//! window. Showing blocks briefly, so callers run it off the UI thread. A
//! failure comes back as a sentence for the status bar; the reminder has
//! shown in Sage's own toast by then.

use iced::futures::channel::mpsc::UnboundedSender;
use std::sync::Mutex;

/// Where clicks are sent: set by the subscription that listens for them.
static CLICKS: Mutex<Option<UnboundedSender<String>>> = Mutex::new(None);

/// Sends clicks on notifications to `sender` from now on.
pub fn listen(sender: UnboundedSender<String>) {
    if let Ok(mut slot) = CLICKS.lock() {
        *slot = Some(sender);
    }
}

/// Tells the app that the notification shown with `token` was clicked.
fn clicked(token: &str) {
    let sender = CLICKS.lock().ok().and_then(|slot| slot.clone());
    if let Some(sender) = sender {
        let _ = sender.unbounded_send(token.to_owned());
    }
}

/// The AppUserModelID the installer and `install.ps1` register for Sage's
/// toasts, under `HKCU\Software\Classes\AppUserModelId`.
#[cfg(windows)]
const APP_ID: &str = "Sage.Sage";

/// Shows a notification with `title` and `body`; clicking it sends `token`
/// to [`listen`].
#[cfg(windows)]
pub fn show(title: &str, body: &str, token: String) -> Result<(), String> {
    use tauri_winrt_notification::Toast;
    // Without the registration, Windows drops toasts from an unknown app id
    // silently, so a build that was never installed borrows PowerShell's.
    let app_id = if registered() { APP_ID } else { Toast::POWERSHELL_APP_ID };
    Toast::new(app_id)
        .title(title)
        .text1(body)
        .on_activated(move |_| {
            clicked(&token);
            Ok(())
        })
        .show()
        .map_err(|e| format!("Notification failed: {e}"))
}

/// Whether Sage's app id is registered for the current user.
#[cfg(windows)]
fn registered() -> bool {
    use windows_sys::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
    let key: Vec<u16> = format!(r"Software\Classes\AppUserModelId\{APP_ID}").encode_utf16().chain(Some(0)).collect();
    let mut handle: HKEY = std::ptr::null_mut();
    // SAFETY: `key` is NUL-terminated UTF-16 that outlives the call, and
    // `handle` is a valid out pointer; an opened key is closed at once.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_READ, &mut handle) != 0 {
            return false;
        }
        RegCloseKey(handle);
    }
    true
}

/// Shows a notification with `title` and `body`; clicking it sends `token`
/// to [`listen`].
#[cfg(not(windows))]
pub fn show(title: &str, body: &str, token: String) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    // `--` keeps a task that starts with `-` from reading as an option. The
    // default action is what a click on the notification itself runs; with
    // `--wait` notify-send stays until the notification closes and prints the
    // action's name if one was taken. Versions before 0.7.10 know neither
    // option, so a failure to start with them shows the plain notification.
    let mut child = Command::new("notify-send")
        .args(["--app-name=Sage", "--action=default=Open", "--wait", "--", title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Notification failed: notify-send: {e}"))?;
    let (title, body) = (title.to_owned(), body.to_owned());
    // The wait is on a thread of its own: a notification can stay for a long time.
    std::thread::spawn(move || {
        let mut said = String::new();
        if let Some(mut out) = child.stdout.take() {
            let _ = out.read_to_string(&mut said);
        }
        match child.wait() {
            Ok(status) if status.success() => {
                if said.trim() == "default" {
                    clicked(&token);
                }
            }
            _ => {
                let _ = Command::new("notify-send")
                    .args(["--app-name=Sage", "--", &title, &body])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    });
    Ok(())
}
