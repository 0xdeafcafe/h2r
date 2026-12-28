//! Personal shortcuts live with this user's editor preferences, outside a
//! project, the disc, and any package exported to another person.
#[cfg(all(feature = "native", not(test)))]
mod local {
    fn path() -> Result<std::path::PathBuf, ()> {
        host_dirs::config().map(|root| root.join("ick-shortcuts.json")).ok_or(())
    }

    pub(crate) fn load() -> Result<Option<String>, ()> {
        match std::fs::read_to_string(path()?) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(()),
        }
    }

    pub(crate) fn save(text: &str) -> Result<(), ()> {
        content::store::write_atomic(&path()?, text.as_bytes()).map_err(|_| ())
    }
}

#[cfg(all(feature = "web", target_arch = "wasm32", not(feature = "native"), not(test)))]
mod local {
    use js_sys::{Function, Reflect};
    use wasm_bindgen::{JsCast, JsValue};

    const KEY: &str = "h2r.studio.shortcuts";
    fn method(name: &str) -> Result<(JsValue, Function), ()> {
        let window = web_sys::window().ok_or(())?;
        let storage = Reflect::get(window.as_ref(), &"localStorage".into()).map_err(|_| ())?;
        let f = Reflect::get(&storage, &name.into()).map_err(|_| ())?.dyn_into().map_err(|_| ())?;
        Ok((storage, f))
    }
    pub(crate) fn load() -> Result<Option<String>, ()> {
        let (storage, get) = method("getItem")?;
        get.call1(&storage, &KEY.into()).map(|value| value.as_string()).map_err(|_| ())
    }
    pub(crate) fn save(text: &str) -> Result<(), ()> {
        let (storage, set) = method("setItem")?;
        set.call2(&storage, &KEY.into(), &text.into()).map(|_| ()).map_err(|_| ())
    }
}

// Headless tests must neither read nor replace a person's real preferences,
// and a build with neither a disk nor a browser has nowhere to keep them.
#[cfg(any(test, not(any(feature = "native", all(feature = "web", target_arch = "wasm32")))))]
mod local {
    thread_local! { static SAVED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }
    pub(crate) fn load() -> Result<Option<String>, ()> {
        Ok(SAVED.with_borrow(Clone::clone))
    }
    pub(crate) fn save(text: &str) -> Result<(), ()> {
        SAVED.set(Some(text.to_owned()));
        Ok(())
    }
}
pub(crate) use local::{load, save};
