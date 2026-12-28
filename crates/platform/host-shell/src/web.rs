//! The browser. A page runs on one thread, so what it holds is a
//! `thread_local`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Notification, NotificationOptions, NotificationPermission};

use crate::look::Look;
use crate::notice::{self, Notice, Standing};
use crate::progress::Progress;

/// The visitor's keyboard: an Apple computer says `MacIntel`, whatever is in
/// it.
pub(crate) fn apple_keys() -> bool {
    let platform = web_sys::window().and_then(|w| w.navigator().platform().ok()).unwrap_or_default();
    ["Mac", "iPhone", "iPad"].iter().any(|apple| platform.starts_with(apple))
}

pub(crate) fn device_picture(_: &str, _: u32) -> Option<crate::Rgba> {
    None
}

pub(crate) fn look() -> Look {
    let says = |query: &str| web_sys::window().and_then(|w| w.match_media(query).ok().flatten()).map(|m| m.matches());
    Look { reduced_motion: says("(prefers-reduced-motion: reduce)").unwrap_or(false), dark: says("(prefers-color-scheme: dark)"), accent: None }
}

// ---------- notices ----------

pub(crate) fn notices() -> Standing {
    // A page that is not served over https has no such class.
    let there = web_sys::window().is_some_and(|w| js_sys::Reflect::has(&w, &JsValue::from_str("Notification")).unwrap_or(false));
    if !there {
        return Standing::Lacking("This browser has no notifications for this page");
    }
    match Notification::permission() {
        NotificationPermission::Granted => Standing::Allowed,
        NotificationPermission::Denied => Standing::Refused,
        _ => Standing::Unasked,
    }
}

pub(crate) fn ask_notices() {
    // The answer is read from `permission` when it is wanted.
    let _ = Notification::request_permission();
}

type Pressed = Closure<dyn FnMut()>;

pub(crate) fn show_notice(n: u32, notice: Notice) -> Result<(), &'static str> {
    thread_local! {
        /// A press is only heard while its closure is held.
        static HELD: RefCell<VecDeque<(Notification, Pressed)>> = const { RefCell::new(VecDeque::new()) };
    }
    let options = NotificationOptions::new();
    options.set_body(notice.words);
    options.set_tag(&format!("ick-{n}"));
    // A phone's browser shows them from a service worker only, and throws.
    let shown = Notification::new_with_options(notice.title, &options).map_err(|_| "This browser shows no notifications from a page")?;
    let of = shown.clone();
    let pressed = Closure::<dyn FnMut()>::new(move || {
        if let Some(window) = web_sys::window() {
            let _ = window.focus();
        }
        of.close();
        notice::was_pressed(n);
    });
    shown.set_onclick(Some(pressed.as_ref().unchecked_ref()));
    HELD.with_borrow_mut(|held| {
        held.push_back((shown, pressed));
        if held.len() > 8 {
            held.pop_front();
        }
    });
    Ok(())
}

pub(crate) fn nudge() {}

/// The tab's title says it ([`crate::progress::titled`]).
pub(crate) fn progress(_: Option<Progress>) {}

// ---------- awake ----------

/// The page's wake lock, once the browser gives it. web-sys has it only as an
/// unstable API, so it is reached by name.
#[derive(Default)]
struct Lock {
    held: Option<JsValue>,
    let_go: bool,
}

pub(crate) struct Awake(Rc<RefCell<Lock>>);

fn call(of: &JsValue, name: &str, with: &js_sys::Array) -> Option<JsValue> {
    let function: js_sys::Function = js_sys::Reflect::get(of, &JsValue::from_str(name)).ok()?.dyn_into().ok()?;
    function.apply(of, with).ok()
}

pub(crate) fn stay_awake(_: &'static str) -> Awake {
    let lock = Rc::new(RefCell::new(Lock::default()));
    let ask = || -> Option<js_sys::Promise> {
        let navigator = web_sys::window()?.navigator();
        let wake = js_sys::Reflect::get(&navigator, &JsValue::from_str("wakeLock")).ok().filter(|w| w.is_object())?;
        call(&wake, "request", &js_sys::Array::of1(&JsValue::from_str("screen")))?.dyn_into().ok()
    };
    if let Some(asked) = ask() {
        let kept = lock.clone();
        let given = Closure::once_into_js(move |held: JsValue| {
            let mut lock = kept.borrow_mut();
            if lock.let_go {
                release(&held);
            } else {
                lock.held = Some(held);
            }
        });
        // A page that is not in front is refused, which changes nothing.
        let refused = Closure::once_into_js(|_: JsValue| {});
        call(&asked, "then", &js_sys::Array::of2(&given, &refused));
    }
    Awake(lock)
}

fn release(held: &JsValue) {
    call(held, "release", &js_sys::Array::new());
}

impl Drop for Awake {
    fn drop(&mut self) {
        let mut lock = self.0.borrow_mut();
        lock.let_go = true;
        if let Some(held) = lock.held.take() {
            release(&held);
        }
    }
}

// ---------- files ----------

pub(crate) fn open(target: &str) -> Result<(), String> {
    let opened = web_sys::window().and_then(|w| w.open_with_url_and_target_and_features(target, "_blank", "noopener").ok());
    // With `noopener` a tab that opened answers null too.
    opened.map(|_| ()).ok_or_else(|| "The browser did not open the link".to_owned())
}

pub(crate) fn reveal(_: &Path) -> Result<(), String> {
    Err("A browser downloads its files, and shows them itself".into())
}

pub(crate) mod pictures {
    pub(crate) fn count() -> Option<isize> {
        None
    }

    pub(crate) fn put(_: &[u8]) -> Option<isize> {
        None
    }

    pub(crate) fn take() -> Option<Vec<u8>> {
        None
    }
}
