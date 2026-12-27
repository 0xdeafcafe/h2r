//! Windows. A notice is a toast, which an app outside the Store may show once
//! it has a name in the registry (its AppUserModelID).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Color;
use windows::UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{ITaskbarList3, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, IsWindowVisible, SW_SHOWNORMAL};
use windows::core::{BOOL, HSTRING, IInspectable, w};

use crate::look::Look;
use crate::notice::{self, Notice, Standing};
use crate::progress::Progress;

pub(crate) fn apple_keys() -> bool {
    false
}

pub(crate) fn device_picture(_: &str, _: u32) -> Option<crate::Rgba> {
    None
}

pub(crate) fn look() -> Look {
    let Ok(settings) = UISettings::new() else { return Look::default() };
    let colour = |of| settings.GetColorValue(of).ok();
    Look {
        reduced_motion: settings.AnimationsEnabled().is_ok_and(|on| !on),
        // A dark system has a black background.
        dark: colour(UIColorType::Background).map(|c: Color| u16::from(c.R) + u16::from(c.G) + u16::from(c.B) < 384),
        accent: colour(UIColorType::Accent).map(|c| [c.R, c.G, c.B]),
    }
}

// ---------- notices ----------

/// The app's name in the registry, which its toasts are shown under.
fn named() -> bool {
    static NAMED: OnceLock<bool> = OnceLock::new();
    *NAMED.get_or_init(|| {
        let name: Vec<u16> = "ick\0".encode_utf16().collect();
        // SAFETY: the value is the `name` it points at, with its length in
        // bytes and the zero it ends in.
        unsafe {
            let kept = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Classes\\AppUserModelId\\red.forbes.h2recomp.ick"),
                w!("DisplayName"),
                REG_SZ.0,
                Some(name.as_ptr().cast()),
                std::mem::size_of_val(&name[..]) as u32,
            );
            kept.is_ok() && SetCurrentProcessExplicitAppUserModelID(w!("red.forbes.h2recomp.ick")).is_ok()
        }
    })
}

fn notifier() -> Option<ToastNotifier> {
    let id = HSTRING::from("red.forbes.h2recomp.ick");
    named().then(|| ToastNotificationManager::CreateToastNotifierWithId(&id).ok()).flatten()
}

pub(crate) fn notices() -> Standing {
    match notifier().map(|n| n.Setting()) {
        None => Standing::Lacking("Windows gave ick no name to show notifications under"),
        // One that was never shown a toast has no setting yet.
        Some(Err(_)) | Some(Ok(NotificationSetting::Enabled)) => Standing::Allowed,
        Some(Ok(_)) => Standing::Refused,
    }
}

pub(crate) fn ask_notices() {}

pub(crate) fn show_notice(n: u32, notice: Notice) -> Result<(), &'static str> {
    const FAILED: &str = "Windows did not show the notification";
    let toast = toast(n, notice).map_err(|_| FAILED)?;
    notifier().ok_or(FAILED)?.Show(&toast).map_err(|_| FAILED)?;
    // A press is only heard while its toast is held.
    static HELD: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.push_back(toast);
    if held.len() > 16 {
        held.pop_front();
    }
    Ok(())
}

fn toast(n: u32, notice: Notice) -> windows::core::Result<ToastNotification> {
    let text = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        text(notice.title),
        text(notice.words)
    )))?;
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
        notice::was_pressed(n);
        Ok(())
    }))?;
    Ok(toast)
}

// ---------- the taskbar ----------

/// This thread's first window that is seen.
fn window() -> Option<HWND> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the Option below, for as long as the windows are
        // gone through.
        unsafe {
            if !IsWindowVisible(window).as_bool() {
                return BOOL(1);
            }
            *(found.0 as *mut Option<HWND>) = Some(window);
        }
        BOOL(0)
    }
    let mut found: Option<HWND> = None;
    // SAFETY: as in `each`. It answers false when it was stopped early.
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(&raw mut found as isize));
    }
    found
}

pub(crate) fn nudge() {
    let Some(window) = window() else { return };
    let flash = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: window, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 0, dwTimeout: 0 };
    // SAFETY: the structure has the size its first field says.
    unsafe {
        let _ = FlashWindowEx(&flash);
    }
}

pub(crate) fn progress(now: Option<Progress>) {
    let Some(window) = window() else { return };
    // SAFETY: the window's own thread has COM, which winit began.
    unsafe {
        let Ok(bar) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) else { return };
        let _ = bar.HrInit();
        let _ = match now.map(Progress::percent) {
            None => bar.SetProgressState(window, TBPF_NOPROGRESS),
            Some(None) => bar.SetProgressState(window, TBPF_INDETERMINATE),
            Some(Some(percent)) => bar.SetProgressState(window, TBPF_NORMAL).and_then(|()| bar.SetProgressValue(window, percent.into(), 100)),
        };
    }
}

/// The state is the thread's: it is dropped on the thread that took it.
pub(crate) struct Awake;

pub(crate) fn stay_awake(_: &'static str) -> Awake {
    // SAFETY: a plain call.
    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
    }
    Awake
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: a plain call.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

// ---------- files ----------

/// `path` as Explorer takes it: absolute, with backslashes alone and no
/// `\\?\` in front.
fn for_explorer(path: &Path) -> String {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let text = full.to_string_lossy().replace('/', "\\");
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}

pub(crate) fn open(target: &str) -> Result<(), String> {
    let link = target.starts_with("https://") || target.starts_with("http://");
    let target = if link { target.to_owned() } else { for_explorer(Path::new(target)) };
    // SAFETY: the strings outlive the call.
    let done = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target.as_str()), None, None, SW_SHOWNORMAL) };
    // Its answer is a number, not a handle: 32 and under are errors, and 31
    // is "no app for this kind".
    match done.0 as usize {
        0..=30 | 32 => Err("Windows could not open it".into()),
        31 => Err("No app opens a file of this kind".into()),
        _ => Ok(()),
    }
}

pub(crate) fn reveal(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if !path.exists() {
        return Err("The file is gone".into());
    }
    // Explorer reads its line itself: the quotes go round the path and not
    // round the whole argument, as `arg` would put them. Its status says
    // nothing.
    let picked = format!("/select,\"{}\"", for_explorer(path));
    std::process::Command::new("explorer").raw_arg(picked).spawn().map(|_| ()).map_err(|e| format!("Explorer did not run: {e}"))
}

#[path = "windows/job.rs"]
pub(crate) mod job;
#[path = "windows/pictures.rs"]
pub(crate) mod pictures;
#[path = "windows/secrets.rs"]
mod secrets;

/// A credential has the service for its name, and no account.
pub(crate) mod vault {
    use super::secrets;

    pub(crate) fn read(service: &str, _: &str) -> Option<String> {
        secrets::get(service).ok()?
    }

    pub(crate) fn find(service: &str, _: bool) -> Result<Option<String>, String> {
        secrets::get(service).map_err(|e| format!("Windows Credential Manager: {e}"))
    }

    pub(crate) fn keep(service: &str, _: &str, secret: &str) -> Result<(), String> {
        secrets::set(service, secret).map_err(|e| format!("Could not keep the sign-in in Windows Credential Manager: {e}"))
    }

    pub(crate) fn forget(service: &str, _: &str) -> Result<(), String> {
        secrets::clear(service).map_err(|e| format!("Could not remove the sign-in from Windows Credential Manager: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_gets_plain_paths() {
        assert_eq!(for_explorer(Path::new(r"\\?\C:\a b/c.txt")), r"C:\a b\c.txt");
        assert_eq!(for_explorer(Path::new(r"\\?\UNC\host\share\c.txt")), r"\\host\share\c.txt");
    }
}
