//! The menus as an NSMenu on the main menu bar (docs/apps/studio/native-menu.md).
//! The classes are reached by name with `msg_send!`, so no objc2-app-kit
//! feature is needed beyond what the app already links. Studio's target
//! ([`MenuTarget`]) queues the item's tag and its destination; the
//! window drains the queue each frame (`Studio::native_menu_frame`) and
//! sets each item's enabled and check state and its title from the same
//! frame's state.
//! The system's own items (Hide, Minimize ...) have no target: the
//! responder chain answers them.

use std::cell::RefCell;
use std::ffi::CStr;
use std::sync::Mutex;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSObject, NSString};

use super::{By, Entry, Item, Menu, MenuCommand, Pick, Row, Run, State, Std};
use crate::app::shortcuts::Command as K;

/// What was picked since the window last looked.
static PICKS: Mutex<Vec<Pick>> = Mutex::new(Vec::new());

/// How `sender` is being picked: AppKit runs an item's action while it
/// hands out the event that picked it, a key press for a key equivalent.
fn by(sender: &AnyObject) -> By {
    const KEY_DOWN: usize = 10;
    let Some(app) = class(c"NSApplication") else {
        return By::Item;
    };
    // SAFETY: on the main thread, where actions run. The shared application
    // answers its current NSEvent or nil; type and modifierFlags are
    // NSUIntegers any event has, keyCode and isARepeat a key event's alone,
    // and the sender is the NSMenuItem.
    unsafe {
        let app: Retained<AnyObject> = msg_send![app, sharedApplication];
        let event: Option<Retained<AnyObject>> = msg_send![&*app, currentEvent];
        let Some(event) = event else {
            return By::Item;
        };
        let kind: usize = msg_send![&*event, type];
        if kind != KEY_DOWN {
            return By::Item;
        }
        let held: usize = msg_send![&*event, modifierFlags];
        let code: u16 = msg_send![&*event, keyCode];
        let again: Bool = msg_send![&*event, isARepeat];
        let wants: usize = msg_send![sender, keyEquivalentModifierMask];
        By::pressed(held, wants, code, again.as_bool())
    }
}

fn pick(sender: &AnyObject, rules: bool) {
    // Capture the destination on the AppKit event; focus may move before
    // the event loop next drains the menu.
    // SAFETY: the sender is the NSMenuItem; tag returns NSInteger.
    let tag: isize = unsafe { msg_send![sender, tag] };
    if let (Ok(tag), Ok(mut picks)) = (usize::try_from(tag), PICKS.lock()) {
        picks.push(Pick { tag, rules, by: by(sender) });
    }
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(pick:))]
        fn pick(&self, sender: &AnyObject) {
            pick(sender, false);
        }

        #[unsafe(method(pickRules:))]
        fn pick_rules(&self, sender: &AnyObject) {
            pick(sender, true);
        }
    }
);

/// What the window keeps of the menu it built: the target (an NSMenuItem
/// does not retain its target), the items by tag, and the state last set.
struct Installed {
    keys: crate::app::shortcuts::bindings::Layout,
    target: Retained<MenuTarget>,
    entries: Vec<Entry>,
    rules_focus: bool,
    rules_front: bool,
    items: Vec<Retained<AnyObject>>,
    shown: Vec<State>,
}

thread_local! {
    static INSTALLED: RefCell<Option<Installed>> = const { RefCell::new(None) };
}

fn class(name: &CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

/// Name the process with the product's name, for the app menu's title
/// and the Dock: the unbundled editor is otherwise `h2studio`.
/// Called before the event loop makes the application.
pub(super) fn name_process() {
    let Some(info) = class(c"NSProcessInfo") else {
        return;
    };
    let name = NSString::from_str(crate::brand::PRODUCT);
    // SAFETY: processInfo answers the shared NSProcessInfo; setProcessName:
    // takes an NSString, which it copies.
    unsafe {
        let info: Retained<AnyObject> = msg_send![info, processInfo];
        let _: () = msg_send![&*info, setProcessName: &*name];
    }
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
    let ns = match item.entry.run() {
        Some(Run::System(std)) => new_item(&item.title, Some(system_action(std)), key)?,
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

/// Add `rows` to `menu`: each item tagged with its index in `items` (the
/// order of `native_menu::flat`), a submenu as an item holding an NSMenu
/// of its own rows.
fn fill(
    menu: &AnyObject,
    rows: &[Row],
    items: &mut Vec<Retained<AnyObject>>,
    target: &MenuTarget,
) -> Option<()> {
    for row in rows {
        match row {
            Row::Separator => {
                // SAFETY: a class method returning an NSMenuItem.
                let separator: Retained<AnyObject> =
                    unsafe { msg_send![class(c"NSMenuItem")?, separatorItem] };
                add(menu, &separator);
            }
            Row::Item(item) => {
                let ns = make_item(item, items.len(), target)?;
                add(menu, &ns);
                items.push(ns);
            }
            Row::Submenu(title, rows) => {
                let sub = new_menu(title)?;
                fill(&sub, rows, items, target)?;
                let holder = new_item(title, None, "")?;
                // SAFETY: setSubmenu: takes an NSMenu.
                unsafe {
                    let _: () = msg_send![&*holder, setSubmenu: &*sub];
                }
                add(menu, &holder);
            }
        }
    }
    Some(())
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
        fill(&submenu, &menu.rows, &mut items, &target)?;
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
    // A new NSMenuItem is enabled and unchecked, under its label.
    let entries = super::flat(menus);
    let shown = entries
        .iter()
        .map(|&entry| State { enabled: true, checked: false, title: super::title(entry), why: None })
        .collect();
    INSTALLED.with(|cell| {
        *cell.borrow_mut() = Some(Installed {
            keys: crate::app::shortcuts::bindings::current(),
            target,
            items,
            shown,
            entries,
            rules_focus: false,
            rules_front: false,
        });
    });
    Some(())
}

/// NSMenu inherits the application's appearance. Clear the override to
/// let AppKit report subsequent changes to the computer's appearance.
pub(super) fn appearance(choice: crate::theme::Theme) {
    use crate::theme::Theme;
    let (Some(app), Some(appearance)) = (class(c"NSApplication"), class(c"NSAppearance")) else { return };
    // SAFETY: sync runs on the main thread. NSApplication accepts a
    // nullable NSAppearance, retained for the duration of this call.
    unsafe {
        let app: Retained<AnyObject> = msg_send![app, sharedApplication];
        let value: Option<Retained<AnyObject>> = match choice {
            Theme::System => None,
            Theme::Dark | Theme::Light => {
                let name = NSString::from_str(if choice == Theme::Dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" });
                msg_send![appearance, appearanceNamed: &*name]
            }
        };
        let _: () = msg_send![&*app, setAppearance: value.as_deref()];
    }
}

/// Set the items that changed since the last call.
pub(super) fn sync(states: &[State], rules_front: bool) {
    INSTALLED.with(|cell| {
        let mut installed = cell.borrow_mut();
        let Some(installed) = installed.as_mut() else {
            return;
        };
        if installed.rules_front != rules_front {
            installed.rules_front = rules_front;
            installed.update_save();
        }
        // AppKit keeps a copy of each key. Update only after an edit, before
        // it can intercept a chord that now belongs to a different command.
        if !installed.rules_focus {
            let keys = crate::app::shortcuts::bindings::current();
            if keys != installed.keys {
                for (item, &entry) in installed.items.iter().zip(&installed.entries) {
                    if super::keeps_key_in_window(entry) { continue }
                    let key = super::Key::parse(&super::key_text(entry));
                    let shown = NSString::from_str(key.as_ref().map_or("", |k| k.chars.as_str()));
                    let mask = key.as_ref().map_or(0, super::Key::appkit_mask);
                    // SAFETY: installed items are NSMenuItems on the main thread.
                    unsafe {
                        let _: () = msg_send![&**item, setKeyEquivalent: &*shown];
                        let _: () = msg_send![&**item, setKeyEquivalentModifierMask: mask];
                    }
                }
                installed.keys = keys;
            }
        }
        let Installed { items, entries, shown, rules_focus, .. } = installed;
        for (((item, entry), shown), want) in
            items.iter().zip(entries.iter()).zip(shown.iter_mut()).zip(states)
        {
            if shown.enabled != want.enabled {
                // SAFETY: setEnabled: takes a BOOL.
                unsafe {
                    let enabled = want.enabled || (*rules_focus && rules_edit(*entry).is_some());
                    let _: () = msg_send![&**item, setEnabled: Bool::new(enabled)];
                }
            }
            if shown.checked != want.checked {
                // SAFETY: setState: takes an NSInteger; 1 is on, 0 off.
                unsafe {
                    let _: () = msg_send![&**item, setState: isize::from(want.checked)];
                }
            }
            // Only a changed title is set: most never change, and Undo's
            // only when its owner does.
            if shown.title != want.title {
                let title = NSString::from_str(&want.title);
                // SAFETY: setTitle: takes an NSString, which the item copies.
                unsafe {
                    let _: () = msg_send![&**item, setTitle: &*title];
                }
            }
            // An off item's tooltip says why it is off; an item that can
            // run has none.
            if shown.why != want.why {
                let tip = want.why.as_deref().map(NSString::from_str);
                // SAFETY: setToolTip: takes an NSString or nil, which the
                // item copies.
                unsafe {
                    let _: () = msg_send![&**item, setToolTip: tip.as_deref()];
                }
            }
            shown.clone_from(want);
        }
    });
}

/// The editor owns these chords only while its AppKit child is first
/// responder. Clipboard actions go straight down the responder chain.
fn rules_edit(entry: Entry) -> Option<(&'static str, usize, Option<Sel>)> {
    let cmd = 1 << 20;
    let shift = 1 << 17;
    Some(match entry.run() {
        _ if matches!(entry, Entry::RulesSelectAll) => ("a", cmd, Some(sel!(selectAll:))),
        _ if matches!(entry, Entry::RulesFind) => ("f", cmd, None),
        Some(Run::Clip(K::Cut)) => ("x", cmd, Some(sel!(cut:))),
        Some(Run::Clip(K::Copy)) => ("c", cmd, Some(sel!(copy:))),
        Some(Run::Clip(K::Paste)) => ("v", cmd, Some(sel!(paste:))),
        Some(Run::Command(MenuCommand::Undo)) => ("z", cmd, None),
        Some(Run::Command(MenuCommand::Redo)) => ("z", cmd | shift, None),
        _ => return None,
    })
}

impl Installed {
    fn update_save(&self) {
        let tag = self.entries.iter().position(|e| e.id() == Some("save"));
        if let Some(tag) = tag {
            let action = if self.rules_front || self.rules_focus {
                sel!(pickRules:)
            } else {
                sel!(pick:)
            };
            // SAFETY: the menu target implements both selectors.
            let item = &*self.items[tag];
            unsafe {
                let _: () = msg_send![item, setAction: action];
            }
        }
    }

    fn set_rules_focus(&mut self, focused: bool) {
        if self.rules_focus == focused {
            return;
        }
        self.rules_focus = focused;
        self.update_save();
        for ((item, entry), state) in self.items.iter().zip(&self.entries).zip(&self.shown) {
            let Some((key, mods, responder)) = rules_edit(*entry) else {
                continue;
            };
            let (action, target) = match (focused, responder) {
                (true, Some(action)) => (action, None),
                (true, None) => (sel!(pickRules:), Some(&*self.target)),
                (false, _) => (sel!(pick:), Some(&*self.target)),
            };
            let equivalent = NSString::from_str(if focused { key } else { "" });
            // SAFETY: each item is an NSMenuItem. A nil target asks AppKit
            // to find the responder for cut:/copy:/paste:/selectAll:.
            unsafe {
                let _: () = msg_send![&**item, setAction: action];
                let _: () = msg_send![&**item, setTarget: target];
                let _: () = msg_send![&**item, setKeyEquivalent: &*equivalent];
                let _: () = msg_send![&**item, setKeyEquivalentModifierMask: mods];
                let _: () = msg_send![&**item, setEnabled: Bool::new(focused || state.enabled)];
            }
        }
    }
}

pub(super) fn set_rules_focus(focused: bool) {
    INSTALLED.with(|cell| {
        if let Some(installed) = cell.borrow_mut().as_mut() {
            installed.set_rules_focus(focused);
        }
    });
}

/// What was picked since the last call, in order.
pub(super) fn take_picks() -> Vec<Pick> {
    PICKS
        .lock()
        .map(|mut picks| std::mem::take(&mut *picks))
        .unwrap_or_default()
}

pub(super) fn has_picks() -> bool {
    PICKS.lock().is_ok_and(|picks| !picks.is_empty())
}
