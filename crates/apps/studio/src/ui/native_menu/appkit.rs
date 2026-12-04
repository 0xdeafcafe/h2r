//! The menus as an NSMenu on the main menu bar (docs/apps/studio/native-menu.md).
//! The classes are reached by name with `msg_send!`, so no objc2-app-kit
//! feature is needed beyond what the app already links. Every item of ours
//! has one target ([`MenuTarget`]) whose `pick:` queues the item's tag; the
//! window drains the queue each frame (`Studio::native_menu_frame`) and
//! sets each item's enabled and check state from the same frame's state.
//! The system's own items (Hide, Minimize ...) have no target: the
//! responder chain answers them.

use std::cell::RefCell;
use std::ffi::CStr;
use std::sync::Mutex;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSObject, NSString};

use super::{Entry, Item, Menu, Row, State, Std};

/// Tags picked since the window last looked.
static PICKS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(pick:))]
        fn pick(&self, sender: &AnyObject) {
            // SAFETY: the sender is the NSMenuItem; tag returns NSInteger.
            let tag: isize = unsafe { msg_send![sender, tag] };
            if let (Ok(tag), Ok(mut picks)) = (usize::try_from(tag), PICKS.lock()) {
                picks.push(tag);
            }
        }
    }
);

/// What the window keeps of the menu it built: the target (an NSMenuItem
/// does not retain its target), the items by tag, and the state last set.
struct Installed {
    _target: Retained<MenuTarget>,
    items: Vec<Retained<AnyObject>>,
    shown: Vec<State>,
}

thread_local! {
    static INSTALLED: RefCell<Option<Installed>> = const { RefCell::new(None) };
}

fn class(name: &CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

fn new_menu(title: &str) -> Option<Retained<AnyObject>> {
    let title = NSString::from_str(title);
    // SAFETY: NSMenu's designated initialiser takes the title; the setter
    // takes a BOOL.
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class(c"NSMenu")?, alloc];
        let menu: Retained<AnyObject> = msg_send![alloc, initWithTitle: &*title];
        // Studio sets each item's state itself.
        let _: () = msg_send![&*menu, setAutoenablesItems: Bool::NO];
        Some(menu)
    }
}

fn new_item(title: &str, action: Option<Sel>, key: &str) -> Option<Retained<AnyObject>> {
    let title = NSString::from_str(title);
    let key = NSString::from_str(key);
    // SAFETY: NSMenuItem's designated initialiser: a title, an optional
    // action selector and a key equivalent.
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class(c"NSMenuItem")?, alloc];
        let item: Retained<AnyObject> =
            msg_send![alloc, initWithTitle: &*title, action: action, keyEquivalent: &*key];
        Some(item)
    }
}

fn add(menu: &AnyObject, item: &AnyObject) {
    // SAFETY: addItem: takes an NSMenuItem and retains it.
    unsafe {
        let _: () = msg_send![menu, addItem: item];
    }
}

/// The responder-chain action of a system item.
fn system_action(item: Std) -> Sel {
    match item {
        Std::About => sel!(orderFrontStandardAboutPanel:),
        Std::Hide => sel!(hide:),
        Std::HideOthers => sel!(hideOtherApplications:),
        Std::ShowAll => sel!(unhideAllApplications:),
        Std::Minimize => sel!(performMiniaturize:),
        Std::Zoom => sel!(performZoom:),
        Std::BringAllToFront => sel!(arrangeInFront:),
    }
}

fn make_item(item: &Item, tag: usize, target: &MenuTarget) -> Option<Retained<AnyObject>> {
    let key = item.key.as_ref().map_or("", |k| k.chars.as_str());
    let ns = match item.entry {
        Entry::Std(std) => new_item(&item.title, Some(system_action(std)), key)?,
        _ => {
            let ns = new_item(&item.title, Some(sel!(pick:)), key)?;
            // SAFETY: setTarget: takes an object, which the item does not
            // retain ([`Installed`] does).
            unsafe {
                let _: () = msg_send![&*ns, setTarget: target];
            }
            ns
        }
    };
    // SAFETY: setTag: takes an NSInteger, the modifier mask an NSUInteger.
    unsafe {
        let _: () = msg_send![&*ns, setTag: tag as isize];
        if let Some(key) = &item.key {
            let _: () = msg_send![&*ns, setKeyEquivalentModifierMask: key.appkit_mask()];
        }
    }
    Some(ns)
}

/// Build the menus and make them the application's. False off the main
/// thread or where AppKit's classes are missing: the window draws its own.
pub(super) fn install(menus: &[Menu]) -> bool {
    if MainThreadMarker::new().is_none() {
        return false;
    }
    build(menus).is_some()
}

fn build(menus: &[Menu]) -> Option<()> {
    // SAFETY: sharedApplication and +new on our own class, from the main
    // thread (checked by `install`).
    let (app, target): (Retained<AnyObject>, Retained<MenuTarget>) = unsafe {
        (
            msg_send![class(c"NSApplication")?, sharedApplication],
            msg_send![MenuTarget::class(), new],
        )
    };
    let bar = new_menu("")?;
    let mut items = Vec::new();
    for menu in menus {
        let submenu = new_menu(menu.title)?;
        for row in &menu.rows {
            match row {
                Row::Separator => {
                    // SAFETY: a class method returning an NSMenuItem.
                    let separator: Retained<AnyObject> =
                        unsafe { msg_send![class(c"NSMenuItem")?, separatorItem] };
                    add(&submenu, &separator);
                }
                Row::Item(item) => {
                    let ns = make_item(item, items.len(), &target)?;
                    add(&submenu, &ns);
                    items.push(ns);
                }
            }
        }
        let top = new_item(menu.title, None, "")?;
        // SAFETY: setSubmenu: takes an NSMenu; the application's menu
        // setters take NSMenu too.
        unsafe {
            let _: () = msg_send![&*top, setSubmenu: &*submenu];
            match menu.title {
                "Window" => {
                    let _: () = msg_send![&*app, setWindowsMenu: &*submenu];
                }
                "Help" => {
                    let _: () = msg_send![&*app, setHelpMenu: &*submenu];
                }
                _ => {}
            }
        }
        add(&bar, &top);
    }
    // SAFETY: the main menu is an NSMenu of the items above.
    unsafe {
        let _: () = msg_send![&*app, setMainMenu: &*bar];
    }
    // A new NSMenuItem is enabled and unchecked.
    let shown = vec![State { enabled: true, checked: false }; items.len()];
    INSTALLED.with(|cell| {
        *cell.borrow_mut() = Some(Installed { _target: target, items, shown });
    });
    Some(())
}

/// Set the items that changed since the last call.
pub(super) fn sync(states: &[State]) {
    INSTALLED.with(|cell| {
        let mut installed = cell.borrow_mut();
        let Some(installed) = installed.as_mut() else {
            return;
        };
        let Installed { items, shown, .. } = installed;
        for ((item, shown), want) in items.iter().zip(shown.iter_mut()).zip(states) {
            if shown.enabled != want.enabled {
                // SAFETY: setEnabled: takes a BOOL.
                unsafe {
                    let _: () = msg_send![&**item, setEnabled: Bool::new(want.enabled)];
                }
            }
            if shown.checked != want.checked {
                // SAFETY: setState: takes an NSInteger; 1 is on, 0 off.
                unsafe {
                    let _: () = msg_send![&**item, setState: isize::from(want.checked)];
                }
            }
            *shown = *want;
        }
    });
}

/// The tags picked since the last call, in order.
pub(super) fn take_picks() -> Vec<usize> {
    PICKS
        .lock()
        .map(|mut picks| std::mem::take(&mut *picks))
        .unwrap_or_default()
}

pub(super) fn has_picks() -> bool {
    PICKS.lock().is_ok_and(|picks| !picks.is_empty())
}
