//! Button icons for the device in use (`docs/platform/input/button-icons.md`).
//!
//! Two parts. [`Icons::patch_font`] gives the disc's font files extra glyphs
//! (the `glyphs` kit runs it on every font the game opens,
//! `workspace::kits`): each icon set of `font::icons` at code units of its
//! own, next to the retail button glyphs. [`install`] hooks the game's glyph lookups and, for
//! a button's code unit, substitutes the unit of the set that is showing. It
//! also keeps the icons for the native text path ([`shown_unit_now`]), which
//! lays out and draws menu and HUD strings from the fonts without the
//! guest's lookups.
//! The glyph cache is keyed by code unit, so changing set needs no flush: the
//! next string drawn looks up the other units.
mod package;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

/// One bit per (set, button) alias glyph that every font holds, then one
/// per menu keycap: five sets of 18 need more than one word.
#[derive(Debug)]
struct Available([AtomicU64; 2]);

impl Available {
    fn all() -> Self {
        Available([AtomicU64::new(u64::MAX), AtomicU64::new(u64::MAX)])
    }
    fn has(&self, bit: u128) -> bool {
        let (lo, hi) = (bit as u64, (bit >> 64) as u64);
        self.0[0].load(Ordering::Relaxed) & lo != 0 || self.0[1].load(Ordering::Relaxed) & hi != 0
    }
    fn keep(&self, mask: u128) {
        self.0[0].fetch_and(mask as u64, Ordering::Relaxed);
        self.0[1].fetch_and((mask >> 64) as u64, Ordering::Relaxed);
    }
}

use font::icons::{
    BUTTON_UNITS, Button, IconChoice, IconSet, KeyIcon, KeyLabels, MENU_KEY_UNITS, MouseIcon,
    key_label, menu_key_unit, menu_replacements, replacements, shown_unit,
};
use input::active::{ActiveDevice, DeviceKind};
use input::bindings::{Bindings, Control, Input, MENU_KEYS, MouseButton};

// 0x22dcbc turns a bound stick press into an animated token. 0x22e1ed
// expands it to one of three frames before either text path sees it.
fn stick_press(unit: u16) -> Option<u16> {
    match unit {
        0xe12c..=0xe12e => Some(0xe110),
        0xe12f..=0xe131 => Some(0xe111),
        _ => None,
    }
}

/// Whether a menu owns the pad (`input::pointer::menu_up`; tests inject
/// one).
pub type MenuFlag = Arc<dyn Fn() -> bool + Send + Sync>;

/// Glyph lookup, `0x1407d0`: `eax` is the font id, `[esp+4]` the code unit,
/// `[esp+8]` flags. The measuring and drawing routines and the glyph
/// precache all come through it.
pub const GLYPH_LOOKUP: u32 = 0x0014_07d0;
/// A second path into the glyph cache, `0x1f490`, reached through a function
/// pointer: its third stack argument (`[esp+0xc]`) is the code unit.
pub const GLYPH_LOOKUP_CALLBACK: u32 = 0x0001_f490;

/// The `icons` setting as a host passes it in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconOptions {
    pub choice: IconChoice,
    /// Physical pads are enabled (fallback when no keyboard is available).
    pub gamepads: bool,
}

impl IconOptions {
    /// `auto`: the last-used device's set (`docs/platform/input/button-icons.md`).
    pub fn auto(gamepads: bool) -> Self {
        IconOptions { choice: IconChoice::Auto, gamepads }
    }
}

/// `H2_ICONS`: `auto`, `xbox`, `xbox360`, `playstation`, `keyboard`, `remote` or `steam`.
/// `Ok(None)` when unset.
pub fn choice_from_env() -> anyhow::Result<Option<IconChoice>> {
    match std::env::var("H2_ICONS") {
        Ok(v) => v
            .parse()
            .map(Some)
            .map_err(|e: String| anyhow::anyhow!("H2_ICONS: {e}")),
        Err(_) => Ok(None),
    }
}

/// What the keyboard set shows for each button, from the bindings: the first
/// input bound to the control. A stick shows its four keys together when
/// each has a one-character label ("WASD"), otherwise its "up" key; the right
/// stick shows the mouse when mouse look drives it. An unbound control
/// draws a dash cap instead of suggesting a nonexistent button.
pub fn key_labels(bindings: &Bindings) -> KeyLabels {
    use Control as C;
    let first = |c: Control| -> Option<KeyIcon> {
        Some(match bindings.inputs(c).first()? {
            Input::Key(k) => KeyIcon::Key(key_label(k)),
            Input::Mouse(m) => KeyIcon::Mouse(match m {
                MouseButton::Left => MouseIcon::Left,
                MouseButton::Right => MouseIcon::Right,
                MouseButton::Middle => MouseIcon::Middle,
                MouseButton::Back => MouseIcon::Back,
                MouseButton::Forward => MouseIcon::Forward,
            }),
        })
    };
    let stick = |dirs: [Control; 4]| -> Option<KeyIcon> {
        let icons: Vec<Option<KeyIcon>> = dirs.iter().map(|c| first(*c)).collect();
        let letters: Option<String> = icons
            .iter()
            .map(|i| match i {
                Some(KeyIcon::Key(l)) if l.chars().count() == 1 => Some(l.as_str()),
                _ => None,
            })
            .collect();
        letters
            .map(KeyIcon::Key)
            .or_else(|| icons.into_iter().flatten().next())
    };
    let mut out = KeyLabels::new();
    let mut put = |b: Button, icon: Option<KeyIcon>| {
        out.insert(b, icon.unwrap_or_else(|| KeyIcon::Key("-".into())));
    };
    for (b, c) in [
        (Button::A, C::A),
        (Button::B, C::B),
        (Button::X, C::X),
        (Button::Y, C::Y),
        (Button::Black, C::Black),
        (Button::White, C::White),
        (Button::LeftTrigger, C::LeftTrigger),
        (Button::RightTrigger, C::RightTrigger),
        (Button::DpadUp, C::DpadUp),
        (Button::DpadDown, C::DpadDown),
        (Button::DpadLeft, C::DpadLeft),
        (Button::DpadRight, C::DpadRight),
        (Button::Start, C::Start),
        (Button::Back, C::Back),
        (Button::LeftStickClick, C::LeftThumb),
        (Button::RightStickClick, C::RightThumb),
    ] {
        put(b, first(c));
    }
    // Up, left, down, right: the order the letters read in ("WASD").
    put(
        Button::LeftStick,
        stick([
            C::LeftStickUp,
            C::LeftStickLeft,
            C::LeftStickDown,
            C::LeftStickRight,
        ]),
    );
    let right = stick([
        C::RightStickUp,
        C::RightStickLeft,
        C::RightStickDown,
        C::RightStickRight,
    ]);
    put(
        Button::RightStick,
        right.or_else(|| {
            bindings
                .mouse
                .look
                .then_some(KeyIcon::Mouse(MouseIcon::Move))
        }),
    );
    out
}

/// What the keyboard set shows for the buttons the menu key layer presses
/// with keys of its own (`input::bindings::MENU_KEYS`, the buttons of
/// `font::icons::MENU_KEY_UNITS`): the first menu key of each, so Back
/// shows ESC in a menu.
pub fn menu_key_labels() -> KeyLabels {
    MENU_KEY_UNITS
        .iter()
        .filter_map(|&(_, button)| {
            let control = match button {
                Button::A => Control::A,
                Button::B => Control::B,
                _ => return None,
            };
            let (key, _) = MENU_KEYS.iter().find(|(_, c)| *c == control)?;
            Some((button, KeyIcon::Key(key_label(key))))
        })
        .collect()
}

/// Which icon set is showing, and what each set draws.
pub struct Icons {
    choice: IconChoice,
    /// What `auto` shows until a device has been used.
    initial: IconSet,
    active: Option<ActiveDevice>,
    keys: KeyLabels,
    /// The keyboard set's caps while a menu owns the pad
    /// ([`menu_key_labels`]); empty without a keyboard.
    menu_keys: KeyLabels,
    menu: MenuFlag,
    available: Arc<Available>,
    // Packages are installed before the fonts are opened. Resolve these
    // aliases on first patch, not while the host is being assembled.
    package: OnceLock<package::Package>,
}

impl Icons {
    /// `keyboard` is the player-one keyboard pad when there is one: its
    /// bindings label the keycaps and its last-used device drives `auto`.
    pub fn new(
        options: IconOptions,
        keyboard: Option<&input::backend::keyboard::KeyboardMouse>,
    ) -> Self {
        Self::with_parts(
            options,
            keyboard.map(|k| k.bindings()).as_ref(),
            keyboard.map(|k| k.active_device()),
        )
    }

    pub fn with_parts(
        options: IconOptions,
        bindings: Option<&Bindings>,
        active: Option<ActiveDevice>,
    ) -> Self {
        Icons {
            choice: options.choice,
            initial: options
                .choice
                .resolve(None, options.gamepads, bindings.is_some()),
            active,
            keys: bindings.map(key_labels).unwrap_or_default(),
            menu_keys: bindings.map(|_| menu_key_labels()).unwrap_or_default(),
            menu: Arc::new(input::pointer::menu_up),
            available: Arc::new(Available::all()),
            package: OnceLock::new(),
        }
    }

    /// The same icons asking `menu` whether a menu owns the pad, in place
    /// of `input::pointer::menu_up`.
    pub fn with_menu_flag(mut self, menu: MenuFlag) -> Self {
        self.menu = menu;
        self
    }

    /// The keyboard set with `keys` on its caps, whatever device is in use:
    /// for a page that reads keys of its own (the Theater's playback page,
    /// `theater_ui::playback_icons`).
    pub fn keyboard(keys: KeyLabels) -> Self {
        Icons {
            choice: IconChoice::Set(IconSet::Keyboard),
            initial: IconSet::Keyboard,
            active: None,
            keys,
            menu_keys: KeyLabels::new(),
            menu: Arc::new(|| false),
            available: Arc::new(Available::all()),
            package: OnceLock::new(),
        }
    }

    /// False when the retail glyphs are all that can ever show, so nothing
    /// needs installing.
    pub fn enabled(&self) -> bool {
        self.choice != IconChoice::Set(IconSet::Xbox)
    }

    /// The built-in set for the last-used device. In auto mode a matched
    /// package takes priority over this choice in both text paths.
    pub fn current(&self) -> IconSet {
        match (
            self.choice,
            self.active.as_ref().and_then(ActiveDevice::get),
        ) {
            (IconChoice::Set(set), _) => set,
            (IconChoice::Auto, Some(DeviceKind::Keyboard)) => IconSet::Keyboard,
            (IconChoice::Auto, Some(DeviceKind::Xbox)) => IconSet::Xbox360,
            (IconChoice::Auto, Some(DeviceKind::PlayStation)) => IconSet::PlayStation,
            (IconChoice::Auto, Some(DeviceKind::Remote)) => IconSet::Remote,
            (IconChoice::Auto, Some(DeviceKind::Steam)) => IconSet::Steam,
            (IconChoice::Auto, None) => self.initial,
        }
    }

    /// The code unit to draw for `unit` right now. On the keyboard, while
    /// a menu owns the pad, a button the menu layer presses with a key of
    /// its own shows that key's cap (Back: ESC).
    pub fn shown(&self, unit: u16) -> u16 {
        let button = stick_press(unit).unwrap_or(unit);
        if !(BUTTON_UNITS[0].0..=BUTTON_UNITS[BUTTON_UNITS.len() - 1].0).contains(&button) {
            return unit;
        }
        self.shown_for(unit, self.active_package())
    }

    fn active_package(&self) -> Option<usize> {
        if self.choice == IconChoice::Auto && !self.package.get()?.is_empty() {
            input::control_sets::active()
        } else {
            None
        }
    }

    fn shown_for(&self, unit: u16, active: Option<usize>) -> u16 {
        if self.choice == IconChoice::Auto
            && let Some(index) = active
            && let Some(package) = self.package.get()
        {
            let button = stick_press(unit).unwrap_or(unit);
            if let Some(slot) = button.checked_sub(font::icons::FIRST_BUTTON_UNIT)
                && let Some(alias) = package.shown(index, usize::from(slot), &self.available)
            {
                return if alias == button { unit } else { alias };
            }
        }
        let set = self.current();
        if set == IconSet::Keyboard
            && !self.menu_keys.is_empty()
            && let Some(menu) = menu_key_unit(unit)
            && alias_bit(menu).is_some_and(|bit| self.available.has(bit))
            && (self.menu)()
        {
            return menu;
        }
        let button = if set == IconSet::Keyboard {
            stick_press(unit).unwrap_or(unit)
        } else {
            unit
        };
        let shown = shown_unit(set, button, &self.keys);
        if shown == button || alias_bit(shown).is_some_and(|bit| !self.available.has(bit)) {
            unit
        } else {
            shown
        }
    }

    /// The word for the key that selects (A) when the keyboard set is
    /// showing: its keycap label (`SPACE`), or the A button's code unit
    /// when A is a mouse button, which draws as the mouse. `None` on
    /// another set or with A unbound.
    pub fn keyboard_select_word(&self) -> Option<String> {
        if self.active_package().is_some() || self.current() != IconSet::Keyboard {
            return None;
        }
        match self.keys.get(&Button::A)? {
            KeyIcon::Key(label) if label == "-" => None,
            KeyIcon::Key(label) => Some(label.clone()),
            KeyIcon::Mouse(_) => Some(char::from_u32(u32::from(BUTTON_UNITS[0].0))?.to_string()),
        }
    }

    /// The font with the icon sets added, or `None` if it is not a font or
    /// has nothing to add.
    pub fn patch_font(&self, original: &[u8]) -> Option<Vec<u8>> {
        let package = (self.choice == IconChoice::Auto).then(|| {
            self.package.get_or_init(|| package::Package::new(crate::pointer_cursor::buttons(), &self.keys))
        });
        let patched = (|| {
            let font = font::Font::parse(original).ok()?;
            let mut new = replacements(&font, &self.keys);
            new.extend(menu_replacements(&font, &self.menu_keys));
            if let Some(package) = package {
                package.append(&font, &mut new);
            }
            if new.is_empty() {
                return None;
            }
            let out = font::patch::apply(original, &new).ok()?;
            font::Font::parse(&out).ok()?.validate().ok()?;
            let mask = new
                .iter()
                .filter_map(|r| alias_bit(r.unit))
                .fold(0u128, |mask, bit| mask | bit);
            Some((out, mask))
        })();
        // Every opened font must support a substitution. A missing glyph or
        // declined rewrite disables it globally; never draw a filler or a
        // mod's unrelated glyph. Existing original code points remain intact.
        self.available
            .keep(patched.as_ref().map_or(0, |(_, mask)| *mask));
        if patched.is_none() && let Some(package) = package {
            package.disable();
        }
        patched.map(|(out, _)| out)
    }
}

fn alias_bit(unit: u16) -> Option<u128> {
    let sets = font::icons::ALIAS_BASES.len() * BUTTON_UNITS.len();
    font::icons::ALIAS_BASES
        .iter()
        .enumerate()
        .find_map(|(set, (_, base))| {
            let offset = unit.checked_sub(*base)?;
            (offset < BUTTON_UNITS.len() as u16)
                .then(|| 1u128 << (set * BUTTON_UNITS.len() + usize::from(offset)))
        })
        .or_else(|| {
            let i = MENU_KEY_UNITS.iter().position(|(u, _)| *u == unit)?;
            Some(1u128 << (sets + i))
        })
}

/// The icons the native text path swaps button units with: set by
/// [`install`], read by [`shown_unit_now`].
static SHOWING: std::sync::Mutex<Option<Arc<Icons>>> = std::sync::Mutex::new(None);

/// The code unit the native text path lays out and draws for `unit` right
/// now: a button's unit becomes the showing set's. Any other unit, and
/// every unit while no icons are installed (retail, headless), is unchanged.
pub fn shown_unit_now(unit: u16) -> u16 {
    let showing = SHOWING.lock().unwrap_or_else(|e| e.into_inner());
    showing.as_ref().map_or(unit, |icons| icons.shown(unit))
}

/// [`Icons::keyboard_select_word`] of the installed icons; `None` while
/// none are installed.
pub fn keyboard_select_word_now() -> Option<String> {
    let showing = SHOWING.lock().unwrap_or_else(|e| e.into_inner());
    showing.as_ref()?.keyboard_select_word()
}

/// The fonts' part on a VFS of its own: wraps a disc backend
/// (`vfs::RewriteBackend::new(disc, FontIcons(icons))`) so every font file
/// under `maps\fonts` (not the `.txt` table) is served with the icon sets
/// [`Icons::patch_font`] adds; everything else passes through. For a host
/// with no `workspace` kits (the browser's web runtime); boot's `glyphs`
/// kit does the same through its rewrite.
pub struct FontIcons(pub Arc<Icons>);

impl FontIcons {
    const FONTS: &'static str = "maps\\fonts\\";

    fn is_font_file(path: &str) -> bool {
        let p = path.to_ascii_lowercase();
        p.starts_with(Self::FONTS) && !p.ends_with(".txt")
    }
}

impl vfs::Rewrite for FontIcons {
    fn wants(&self, path: &str) -> bool {
        Self::is_font_file(path)
    }

    fn rewrite(&mut self, _path: &str, original: &[u8]) -> Option<Vec<u8>> {
        self.0.patch_font(original)
    }
}

/// Hook the glyph lookups so a button's code unit draws the showing set's
/// glyph. Each hook rewrites the code-unit argument on the guest stack and
/// then runs the original function.
pub fn install(rt: &runtime::Runtime, icons: Arc<Icons>) -> anyhow::Result<()> {
    *SHOWING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&icons));
    let (first, last) = (BUTTON_UNITS[0].0, BUTTON_UNITS[BUTTON_UNITS.len() - 1].0);
    for (addr, name, arg, required) in [
        (GLYPH_LOOKUP, "boot:icons-glyph-lookup", 4u32, true),
        // The push-buffer glyph callback runs only on the guest text draw.
        // The native text path swaps units itself ([`shown_unit_now`]), and
        // a pruned image drops this function (nothing live calls it), so
        // there is nothing to hook.
        (GLYPH_LOOKUP_CALLBACK, "boot:icons-glyph-callback", 0xc, false),
    ] {
        let Some(original) = rt.resolve_original(addr) else {
            if required {
                anyhow::bail!("icons: no generated function at {addr:#x}");
            }
            continue;
        };
        let icons = Arc::clone(&icons);
        rt.edit_dispatch(|d| {
            d.register_override(addr, name, move |cpu, ctx, selector| {
                let slot = cpu.esp.wrapping_add(arg);
                let value = ctx.memory().u32(slot)?;
                let unit = value as u16;
                if (first..=last).contains(&unit) || stick_press(unit).is_some() {
                    let shown = icons.shown(unit);
                    if shown != unit {
                        ctx.memory()
                            .set_u32(slot, (value & 0xffff_0000) | u32::from(shown))?;
                    }
                }
                Ok(original.invoke(cpu, ctx, selector))
            });
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(choice: &str, gamepads: bool) -> IconOptions {
        IconOptions {
            choice: choice.parse().unwrap(),
            gamepads,
        }
    }

    #[test]
    fn default_bindings_label_every_button() {
        let k = key_labels(&Bindings::default());
        let key = |s: &str| KeyIcon::Key(s.to_owned());
        assert_eq!(k[&Button::A], key("SPACE"));
        assert_eq!(k[&Button::B], key("V"));
        assert_eq!(k[&Button::Start], key("ESC"));
        assert_eq!(k[&Button::LeftStickClick], key("CTRL"));
        assert_eq!(k[&Button::DpadUp], key("\u{2191}"));
        assert_eq!(k[&Button::RightTrigger], KeyIcon::Mouse(MouseIcon::Left));
        assert_eq!(
            k[&Button::RightStickClick],
            KeyIcon::Mouse(MouseIcon::Right)
        );
        // The stick's four keys read as one cap; mouse look is the right stick.
        assert_eq!(k[&Button::LeftStick], key("WASD"));
        assert_eq!(k[&Button::RightStick], KeyIcon::Mouse(MouseIcon::Move));
        assert_eq!(k.len(), BUTTON_UNITS.len());
    }

    #[test]
    fn labels_follow_the_users_bindings() {
        let b = Bindings::from_toml(
            r#"
            [mouse]
            look = false
            [bind]
            a = ["MouseForward", "Space"]
            b = []
            left_stick_up = ["ArrowUp"]
            left_stick_left = ["ShiftLeft"]
            right_stick_up = ["I"]
            right_stick_left = ["J"]
            right_stick_down = ["K"]
            right_stick_right = ["L"]
            "#,
        )
        .unwrap();
        let k = key_labels(&b);
        // The first input listed is the one shown.
        assert_eq!(k[&Button::A], KeyIcon::Mouse(MouseIcon::Forward));
        // Unbound: show a dash instead of a nonexistent physical button.
        assert_eq!(k[&Button::B], KeyIcon::Key("-".into()));
        // A stick with a long-named key shows its up key alone.
        assert_eq!(k[&Button::LeftStick], KeyIcon::Key("\u{2191}".into()));
        assert_eq!(k[&Button::RightStick], KeyIcon::Key("IJKL".into()));
        // No keys and no mouse look: the right stick is unbound.
        let none = Bindings::from_toml("[mouse]\nlook = false").unwrap();
        assert_eq!(
            key_labels(&none)[&Button::RightStick],
            KeyIcon::Key("-".into())
        );
    }

    #[test]
    fn animated_stick_presses_follow_the_click_binding_on_keyboard() {
        let active = ActiveDevice::default();
        let icons = Icons::with_parts(
            options("auto", true),
            Some(&Bindings::default()),
            Some(active.clone()),
        );
        active.set(DeviceKind::Keyboard);
        for frame in 0..3 {
            assert_eq!(icons.shown(0xe12c + frame), 0xe250); // CTRL
            assert_eq!(icons.shown(0xe12f + frame), 0xe251); // right mouse
        }
        assert_eq!(icons.shown(0xe10e), 0xe24e); // WASD
        assert_eq!(icons.shown(0xe10f), 0xe24f); // mouse movement
        assert_eq!(icons.shown(0xe12b), 0xe12b);
        assert_eq!(icons.shown(0xe132), 0xe132);

        icons.available.keep(!alias_bit(0xe250).unwrap());
        assert_eq!(
            icons.shown(0xe12d),
            0xe12d,
            "missing cap keeps the actual frame"
        );
        active.set(DeviceKind::Xbox);
        for frame in 0xe12c..=0xe131 {
            assert_eq!(icons.shown(frame), frame);
        }
    }

    #[test]
    fn fixed_choice_ignores_the_device_and_xbox_installs_nothing() {
        let active = ActiveDevice::default();
        active.set(DeviceKind::Keyboard);
        let b = Bindings::default();
        let ps = Icons::with_parts(options("playstation", true), Some(&b), Some(active.clone()));
        assert!(ps.enabled());
        assert_eq!(ps.current(), IconSet::PlayStation);
        assert_eq!(ps.shown(0xe100), 0xe220);
        // The trigger pair is labelled L2/R2 on a PlayStation pad.
        assert_eq!(ps.shown(0xe106), 0xe226);
        let xbox = Icons::with_parts(options("xbox", true), Some(&b), Some(active));
        assert!(!xbox.enabled());
        assert_eq!(xbox.shown(0xe100), 0xe100);
    }

    #[test]
    fn auto_follows_the_last_used_device() {
        let active = ActiveDevice::default();
        let b = Bindings::default();
        let icons = Icons::with_parts(options("auto", true), Some(&b), Some(active.clone()));
        assert!(icons.enabled());
        // Until device discovery runs, show the available keyboard.
        assert_eq!(icons.current(), IconSet::Keyboard);
        assert_eq!((icons.shown(0xe104), icons.shown(0xe100)), (0xe244, 0xe240));
        active.set(DeviceKind::Keyboard);
        assert_eq!((icons.shown(0xe104), icons.shown(0xe100)), (0xe244, 0xe240));
        active.set(DeviceKind::PlayStation);
        assert_eq!((icons.shown(0xe104), icons.shown(0xe100)), (0xe224, 0xe220));
        active.set(DeviceKind::Xbox);
        assert_eq!(icons.current(), IconSet::Xbox360);
        active.set(DeviceKind::Remote);
        assert_eq!(icons.current(), IconSet::Remote);
        assert_eq!(
            (icons.shown(0xe100), icons.shown(0xe10c)),
            (0xe260, 0xe26c),
            "A and Start"
        );
        assert_eq!(
            icons.shown(0xe102),
            0xe102,
            "X: the remote has none, so Xbox"
        );
        active.set(DeviceKind::Steam);
        assert_eq!(icons.current(), IconSet::Steam);
        assert_eq!(
            (
                icons.shown(0xe104),
                icons.shown(0xe10c),
                icons.shown(0xe10f)
            ),
            (0xe284, 0xe28c, 0xe28f),
            "Black, Start, right stick"
        );
        assert_eq!(icons.shown(0xe100), 0xe100, "A stays Xbox");
        active.set(DeviceKind::Xbox);
        // Units that are not buttons are never touched.
        for unit in [0x41, 0xe0ff, 0xe112, 0xe200] {
            assert_eq!(icons.shown(unit), unit);
        }
        // Without pads, auto starts on the keyboard; with neither, on retail.
        let kb = Icons::with_parts(options("auto", false), Some(&b), None);
        assert_eq!(kb.current(), IconSet::Keyboard);
        let headless = Icons::with_parts(options("auto", false), None, None);
        assert_eq!(headless.current(), IconSet::Xbox);
    }

    #[test]
    fn the_menu_layer_labels_back_esc() {
        let menu = menu_key_labels();
        assert_eq!(menu.len(), 1);
        assert_eq!(menu[&Button::B], KeyIcon::Key("ESC".into()));
    }

    /// Auto icons on the default bindings, with a menu flag the test sets.
    fn menu_icons() -> (Icons, ActiveDevice, Arc<std::sync::atomic::AtomicBool>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        let active = ActiveDevice::default();
        let up = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&up);
        let icons = Icons::with_parts(options("auto", true), Some(&Bindings::default()), Some(active.clone()))
            .with_menu_flag(Arc::new(move || flag.load(Ordering::Relaxed)));
        (icons, active, up)
    }

    #[test]
    fn back_shows_esc_on_the_keyboard_while_a_menu_owns_the_pad() {
        use std::sync::atomic::Ordering;
        let (icons, active, up) = menu_icons();
        active.set(DeviceKind::Keyboard);
        // In gameplay B is V's cap, the keyboard set's B.
        assert_eq!(icons.shown(0xe101), 0xe241);
        up.store(true, Ordering::Relaxed);
        assert_eq!(icons.shown(0xe101), 0xe292, "ESC in a menu");
        // A keeps its binding's cap (SPACE) in menus too.
        assert_eq!(icons.shown(0xe100), 0xe240);
        // A pad in a menu keeps its own glyphs.
        active.set(DeviceKind::Xbox);
        assert_eq!(icons.shown(0xe101), 0xe101);
        active.set(DeviceKind::PlayStation);
        assert_eq!(icons.shown(0xe101), 0xe221);
        // The Theater's own keyboard page has no menu layer.
        let theater = Icons::keyboard(key_labels(&Bindings::default()));
        assert_eq!(theater.shown(0xe101), 0xe241);
    }

    #[test]
    fn a_font_without_the_menu_cap_keeps_the_bindings_cap() {
        use std::sync::atomic::Ordering;
        let (icons, active, up) = menu_icons();
        active.set(DeviceKind::Keyboard);
        up.store(true, Ordering::Relaxed);
        // A font with every button but no room for the menu cap.
        let bytes = synthetic_font(&[0xe101, 0xe292]);
        icons.patch_font(&bytes);
        assert_eq!(icons.shown(0xe101), 0xe241, "V's cap: the menu cap was refused");
        let (icons, active, up) = menu_icons();
        active.set(DeviceKind::Keyboard);
        up.store(true, Ordering::Relaxed);
        let patched = icons.patch_font(&synthetic_font(&[0xe100, 0xe101])).unwrap();
        let f = font::Font::parse(&patched).unwrap();
        assert_ne!(f.glyph_index(0xe292), 0);
        assert_eq!(icons.shown(0xe101), 0xe292);
    }

    #[test]
    fn the_select_word_is_the_keyboards_a() {
        let (icons, active, _) = menu_icons();
        active.set(DeviceKind::Keyboard);
        assert_eq!(icons.keyboard_select_word().as_deref(), Some("SPACE"));
        active.set(DeviceKind::Xbox);
        assert_eq!(icons.keyboard_select_word(), None, "a pad keeps the retail prompt");
        let mouse = Bindings::from_toml("[bind]\na = [\"MouseForward\"]").unwrap();
        let icons = Icons::with_parts(options("keyboard", false), Some(&mouse), None);
        assert_eq!(icons.keyboard_select_word().as_deref(), Some("\u{e100}"));
        let none = Bindings::from_toml("[bind]\na = []").unwrap();
        let icons = Icons::with_parts(options("keyboard", false), Some(&none), None);
        assert_eq!(icons.keyboard_select_word(), None);
    }

    #[test]
    fn availability_covers_every_set_past_the_first_word() {
        let a = Available::all();
        // The remote's right stick click: bit 3 * 18 + 17 = 71.
        let remote_a = alias_bit(0xe271).unwrap();
        let ps_a = alias_bit(0xe220).unwrap();
        assert!(
            remote_a >> 64 != 0,
            "the fourth set's last bits are in the second word"
        );
        assert!(a.has(remote_a) && a.has(ps_a));
        a.keep(!remote_a);
        assert!(!a.has(remote_a) && a.has(ps_a));
        a.keep(0);
        assert!(!a.has(ps_a));
        let units = font::icons::ALIAS_BASES.len() * BUTTON_UNITS.len();
        assert!(units <= 128);
        let mut seen = 0u128;
        for (_, base) in font::icons::ALIAS_BASES {
            for i in 0..BUTTON_UNITS.len() as u16 {
                let bit = alias_bit(base + i).unwrap();
                assert_eq!(seen & bit, 0, "{:#x}", base + i);
                seen |= bit;
            }
        }
        assert_eq!(seen.count_ones() as usize, units);
        // The menu caps follow the sets.
        for (unit, _) in MENU_KEY_UNITS {
            let bit = alias_bit(unit).unwrap();
            assert_eq!(seen & bit, 0, "{unit:#x}");
            seen |= bit;
        }
        assert!(units + MENU_KEY_UNITS.len() <= 128);
    }

    #[test]
    fn the_patch_leaves_non_fonts_alone() {
        let icons = Icons::with_parts(options("auto", true), None, None);
        assert_eq!(icons.patch_font(b"not a font"), None);
        assert_eq!(icons.patch_font(&[]), None);
    }
    // A synthetic font, with blank record 0 and solid button records. No
    // disc data is used by the rewrite/hook contract tests.
    fn synthetic_font(units: &[u16]) -> Vec<u8> {
        let end = font::RECORDS_OFFSET + (units.len() + 1) * font::RECORD_LEN;
        let mut data = vec![0; end];
        let put = |data: &mut Vec<u8>, at: usize, n: u32| {
            data[at..at + 4].copy_from_slice(&n.to_le_bytes())
        };
        put(&mut data, font::HEADER_OFFSET, font::MAGIC);
        put(&mut data, font::HEADER_OFFSET + 4, 18);
        put(
            &mut data,
            font::HEADER_OFFSET + 0xc,
            (units.len() + 1) as u32,
        );
        for (i, unit) in units.iter().enumerate() {
            put(
                &mut data,
                font::CHARMAP_OFFSET + usize::from(*unit) * 4,
                (i + 1) as u32,
            );
            let at = font::RECORDS_OFFSET + (i + 1) * font::RECORD_LEN;
            let stream = font::encode::encode_pixels(&[0xffff; 16 * 18]);
            for (off, n) in [
                (0, 16u16),
                (2, stream.len() as u16),
                (4, 16),
                (6, 18),
                (10, 18),
            ] {
                data[at + off..at + off + 2].copy_from_slice(&n.to_le_bytes());
            }
            let offset = data.len() as u32;
            put(&mut data, at + 12, offset);
            data.extend(stream);
        }
        let size = (data.len() - end) as u32;
        put(&mut data, font::HEADER_OFFSET + 0x18, size);
        data
    }

    fn package_set(colour: [u8; 4]) -> content::controls::ButtonSet {
        let mut png = Vec::new();
        crate::png_out::encode_png(&mut png, &colour, 1, 1).unwrap();
        let mut set = content::controls::ButtonSet {
            name: "Violet".into(),
            device: "Test Pad".into(),
            mapping: std::array::from_fn(|i| i as u8),
            pictures: Default::default(),
            copied: Default::default(),
        };
        set.pictures[0] = Some(png.clone());
        set.pictures[16] = Some(png);
        set.copied[1] = Some("playstation".into());
        set
    }

    fn package_icons(choice: &str) -> Icons {
        let icons = Icons::with_parts(options(choice, true), Some(&Bindings::default()), None);
        let red = package_set([255, 0, 0, 255]);
        let blue = package_set([0, 0, 255, 255]);
        let sets = Arc::new(vec![red.clone(), red, blue]);
        assert!(icons.package.set(package::Package::new(sets, &icons.keys)).is_ok());
        icons
    }

    #[test]
    fn package_prompts_follow_the_active_set_and_keep_unassigned_xbox_tiles() {
        let icons = package_icons("auto");
        let original = synthetic_font(&[0xe100, 0xe101, 0xe102, 0xe110]);
        let bytes = icons.patch_font(&original).unwrap();
        let f = font::Font::parse(&bytes).unwrap();
        let red = icons.shown_for(0xe100, Some(0));
        assert_eq!(red, 0xe300);
        assert_eq!(red, icons.shown_for(0xe100, Some(1)), "same tile reused");
        let blue = icons.shown_for(0xe100, Some(2));
        assert_eq!(f.glyph(red).unwrap().pixels, vec![0xff00; 18 * 18]);
        assert_eq!(f.glyph(blue).unwrap().pixels, vec![0xf00f; 18 * 18]);
        assert_eq!(f.glyph(0xe100).unwrap().pixels, vec![0xffff; 16 * 18]);
        assert_eq!(icons.shown_for(0xe101, Some(0)), 0xe221, "copied B");
        assert_eq!(icons.shown_for(0xe102, Some(0)), 0xe102, "missing X");
        assert_eq!(icons.shown_for(0xe12d, Some(0)), 0xe301, "custom stick click");
        assert_eq!(icons.shown_for(0xe130, Some(0)), 0xe130, "retail frame");
        assert_eq!(icons.shown_for(0xe100, Some(99)), icons.shown_for(0xe100, None));
        let fixed = package_icons("playstation");
        let bytes = fixed.patch_font(&original).unwrap();
        assert_eq!(font::Font::parse(&bytes).unwrap().glyph_index(red), 0);
        assert_eq!(fixed.shown_for(0xe100, Some(0)), 0xe220);
    }

    #[test]
    fn package_overflow_uses_xbox_and_preserves_the_filler_marker() {
        let template = package_set([255, 0, 0, 255]);
        let sets = (0..256u16).map(|id| {
            let mut set = template.clone();
            set.device = format!("Pad {id}");
            set.pictures[16] = None;
            set.pictures[0] = Some(id.to_le_bytes().to_vec());
            set
        }).collect();
        // Allocation only needs distinct bytes, no decoding or disc data.
        let package = package::Package::new(Arc::new(sets), &KeyLabels::new());
        let allowed = Available::all();
        assert_eq!(package.shown(254, 0, &allowed), Some(0xe3fe));
        assert_eq!(package.shown(255, 0, &allowed), Some(0xe100));
    }

    #[test]
    fn package_aliases_respect_collisions_and_cross_font_availability() {
        let icons = package_icons("auto");
        let ordinary = synthetic_font(&[0xe100, 0xe101, 0xe110]);
        icons.patch_font(&ordinary).unwrap();
        let occupied = synthetic_font(&[0xe100, 0xe300, 0xe110]);
        let bytes = icons.patch_font(&occupied).unwrap();
        let f = font::Font::parse(&bytes).unwrap();
        assert_eq!(f.glyph(0xe300).unwrap().pixels, vec![0xffff; 16 * 18]);
        icons.patch_font(&ordinary).unwrap();
        assert_eq!(icons.shown_for(0xe100, Some(0)), 0xe100, "occupied");
        assert_eq!(icons.shown_for(0xe101, Some(0)), 0xe101, "no B");
        assert_eq!(icons.shown_for(0xe110, Some(0)), 0xe301, "other alias");
        assert!(icons.patch_font(b"bad font").is_none());
        assert_eq!(icons.shown_for(0xe110, Some(0)), 0xe110);
    }

    #[test]
    fn failed_rewrite_disables_alias_lookup() {
        let icons = Icons::with_parts(options("playstation", false), None, None);
        assert_eq!(icons.shown(0xe100), 0xe220);
        assert!(icons.patch_font(b"invalid font").is_none());
        assert_eq!(icons.shown(0xe100), 0xe100);
    }

    #[test]
    fn only_successfully_written_aliases_are_selected() {
        let icons = Icons::with_parts(options("playstation", false), None, None);
        let bytes = icons.patch_font(&synthetic_font(&[0xe100])).unwrap();
        let f = font::Font::parse(&bytes).unwrap();
        f.validate().unwrap();
        assert_eq!(icons.shown(0xe100), 0xe220);
        assert_ne!(f.glyph_index(icons.shown(0xe100)), 0);
        assert_eq!(icons.shown(0xe101), 0xe101);
        // A later font must not re-enable an alias absent from an earlier one.
        icons
            .patch_font(&synthetic_font(&[0xe100, 0xe101]))
            .unwrap();
        assert_eq!(icons.shown(0xe101), 0xe101);
    }

    #[test]
    fn occupied_alias_keeps_original_lookup_and_file() {
        let icons = Icons::with_parts(options("playstation", false), None, None);
        let bytes = synthetic_font(&[0xe100, 0xe220]);
        assert!(icons.patch_font(&bytes).is_none());
        assert_eq!(icons.shown(0xe100), 0xe100);
    }

    /// A pruned image drops the push-buffer glyph callback: the install
    /// hooks the lookup alone; without the lookup it refuses by name.
    #[test]
    fn a_pruned_glyph_callback_is_not_hooked_and_a_missing_lookup_refuses() {
        use runtime::guest::Permissions;
        use runtime::{CpuAbi, Dispatch, ExecCtxOpaque, Guest, Runtime, TransferAbi};
        unsafe extern "C" fn original(_: *mut CpuAbi, _: *mut ExecCtxOpaque, _: u32) -> TransferAbi {
            TransferAbi::stop(0)
        }
        let icons = || Arc::new(Icons::with_parts(options("playstation", false), None, None));
        let mut dispatch = Dispatch::default();
        // SAFETY: the synthetic original follows the generated-handler ABI.
        unsafe { dispatch.register_generated(GLYPH_LOOKUP, runtime::cpu::ABI_VERSION, original) }.unwrap();
        let mut guest = Guest::new();
        guest.map_zeroed(0x140000, 0x1000, Permissions::RX).unwrap();
        install(&Runtime::new(guest, dispatch), icons()).unwrap();

        let mut dispatch = Dispatch::default();
        // SAFETY: as above.
        unsafe { dispatch.register_generated(GLYPH_LOOKUP_CALLBACK, runtime::cpu::ABI_VERSION, original) }.unwrap();
        let err = install(&Runtime::new(Guest::new(), dispatch), icons()).unwrap_err();
        assert!(err.to_string().contains("0x1407d0"), "{err}");
    }

    #[test]
    fn hooks_rewrite_only_the_code_unit_and_delegate_to_the_original() {
        use runtime::guest::Permissions;
        use runtime::{
            CpuAbi, Dispatch, ExecCtx, ExecCtxOpaque, Guest, Runner, Runtime, TransferAbi,
        };
        unsafe extern "C" fn original(
            cpu: *mut CpuAbi,
            _: *mut ExecCtxOpaque,
            selector: u32,
        ) -> TransferAbi {
            // SAFETY: the runtime supplies its live CPU for the call.
            unsafe {
                (*cpu).ecx = selector;
            }
            TransferAbi::stop(0)
        }
        let mut guest = Guest::new();
        guest.map_zeroed(0x1000, 0x1000, Permissions::RW).unwrap();
        guest.map_zeroed(0x140000, 0x1000, Permissions::RX).unwrap();
        guest.map_zeroed(0x1f000, 0x1000, Permissions::RX).unwrap();
        let mut dispatch = Dispatch::default();
        for addr in [GLYPH_LOOKUP, GLYPH_LOOKUP_CALLBACK] {
            // SAFETY: the synthetic original follows the generated-handler ABI.
            unsafe { dispatch.register_generated(addr, runtime::cpu::ABI_VERSION, original) }
                .unwrap();
        }
        let rt = Runtime::new(guest, dispatch);
        let active = ActiveDevice::default();
        let icons = Arc::new(Icons::with_parts(
            options("auto", true),
            Some(&Bindings::default()),
            Some(active.clone()),
        ));
        install(&rt, icons).unwrap();
        for kind in [
            DeviceKind::PlayStation,
            DeviceKind::Keyboard,
            DeviceKind::Xbox,
            DeviceKind::Remote,
            DeviceKind::Steam,
        ] {
            active.set(kind);
            let expected = match kind {
                DeviceKind::PlayStation => 0xe220,
                DeviceKind::Keyboard => 0xe240,
                DeviceKind::Xbox => 0xe100,
                DeviceKind::Remote => 0xe260,
                // Steam keeps the retail A.
                DeviceKind::Steam => 0xe100,
            };
            for (addr, arg) in [(GLYPH_LOOKUP, 4), (GLYPH_LOOKUP_CALLBACK, 12)] {
                for unit in [0xe100, 0x41] {
                    for offset in [4, 8, 12, 16] {
                        rt.memory().set_u32(0x1800 + offset, 0x1234).unwrap();
                    }
                    rt.memory()
                        .set_u32(0x1800 + arg, 0xabcd0000 | unit)
                        .unwrap();
                    let mut cpu = CpuAbi {
                        esp: 0x1800,
                        eax: 7,
                        ..Default::default()
                    };
                    let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
                    Runner::default().run(&mut cpu, &mut ctx, addr);
                    assert_eq!(
                        cpu.ecx, addr,
                        "original must execute with its entry selector"
                    );
                    assert_eq!((cpu.eax, cpu.esp), (7, 0x1800));
                    for offset in [4, 8, 12, 16] {
                        let want = if offset == arg {
                            0xabcd0000 | if unit == 0xe100 { expected } else { unit }
                        } else {
                            0x1234
                        };
                        assert_eq!(rt.memory().u32(0x1800 + offset).unwrap(), want);
                    }
                }
            }
        }
    }
}
