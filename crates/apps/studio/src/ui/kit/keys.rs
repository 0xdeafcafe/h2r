//! The keyboard over the whole window: steering (Tab gives a part the
//! ring, and the arrows, Space and Return are the parts' until the mouse
//! is used or Escape is pressed), the keys shown while Option is held, as
//! labels on the parts in view and a card of the others ([`super::works`]),
//! and typing a name in a list to jump to it.
//!
//! Dear ImGui's own keyboard navigation is off while nobody steers, so the
//! arrows and Space stay the World's.

pub(crate) mod cap;
pub(crate) mod keyboard;
mod under;

use std::cell::RefCell;

use dear_imgui_rs::{Key, MouseButton, Ui, sys};

use super::tokens as t;
use super::works::{self, Works};
use crate::theme;

/// How long Option is held alone before the labels show, in seconds.
const HOLD: f64 = 0.3;
/// The pause that starts a new name in a list, in seconds.
const TYPING: f64 = 0.8;

struct Label {
    chord: String,
    /// The keys work from anywhere on the page, so the card leaves them out.
    works: bool,
    /// The part writes its keys itself: no label says them again.
    written: bool,
    min: [f32; 2],
    max: [f32; 2],
}

#[derive(Default)]
struct Keys {
    steering: bool,
    /// Since when Option has been held alone; `None` once anything else
    /// was pressed, until it is let go.
    held: Option<f64>,
    spoiled: bool,
    up: bool,
    labels: Vec<Label>,
    works: Vec<Works>,
    /// The keys drawn last, on labels and in the card.
    #[cfg(test)]
    drawn: Vec<String>,
    typed: (String, f64),
    /// The frame the last letter was pressed in.
    typed_in: usize,
    /// Tab was a form's last frame ([`hold_tab`]).
    tab_held: bool,
    /// Tab, and the arrows, were an open window's own last frame ([`own`]).
    own: [bool; 2],
    /// The part that has the ring and is not drawn, and for how many frames.
    lost: (sys::ImGuiID, u8),
}

thread_local! {
    static KEYS: RefCell<Keys> = RefCell::default();
}

/// Whether the keyboard is steering: a part has the ring, and the bare
/// arrows, Space, Return and Tab are its.
pub(crate) fn steering() -> bool {
    KEYS.with(|k| k.borrow().steering)
}

/// Another window, in which nobody has pressed anything: the tests open one
/// after another on one thread.
#[cfg(test)]
pub(crate) fn afresh() {
    KEYS.with(|k| *k.borrow_mut() = Keys::default());
}

/// Whether the shortcut labels are up this frame.
pub(super) fn labels() -> bool {
    KEYS.with(|k| k.borrow().up)
}

pub(super) fn label(chord: String, min: [f32; 2], max: [f32; 2], works: bool) {
    if !chord.is_empty() {
        KEYS.with(|k| k.borrow_mut().labels.push(Label { chord, works, written: false, min, max }));
    }
}

/// The part just drawn has written its keys, `chord`, on itself.
pub(crate) fn wrote(chord: &str) {
    KEYS.with(|k| {
        if let Some(label) = k.borrow_mut().labels.iter_mut().rev().find(|l| l.chord == chord) {
            label.written = true;
        }
    });
}

/// The keys that work where the keyboard is, asked for only while Option
/// shows them: those no part in view has go on the card.
pub(crate) fn here(works: impl FnOnce() -> Vec<Works>) {
    if labels() {
        let works = works();
        KEYS.with(|k| k.borrow_mut().works = works);
    }
}

/// The keys on screen in the frame before.
#[cfg(test)]
pub(crate) fn drawn() -> Vec<String> {
    KEYS.with(|k| k.borrow().drawn.clone())
}

fn steer(on: bool) {
    KEYS.with(|k| k.borrow_mut().steering = on);
    let flag = sys::ImGuiConfigFlags_NavEnableKeyboard as sys::ImGuiConfigFlags;
    // SAFETY: edits the current context's IO on the UI thread, inside a
    // frame; Dear ImGui reads the flag as the next one begins.
    unsafe {
        let io = &mut *sys::igGetIO_Nil();
        if on {
            io.ConfigFlags |= flag;
        } else {
            io.ConfigFlags &= !flag;
            sys::igSetNavCursorVisible(false);
        }
    }
}

/// `draw` a part that is only seen: for it no key is pressed, no button is
/// down or let go, nothing is carried and no key's label is up. The pointer
/// and the wheel stay, so it scrolls and its tips show.
pub(crate) fn seen<T>(draw: impl FnOnce() -> T) -> T {
    let (up, tab_held, own) = KEYS.with(|k| {
        let k = &mut *k.borrow_mut();
        (std::mem::take(&mut k.up), k.tab_held, k.own)
    });
    let carried = super::drag::set_down();
    // SAFETY: edits the current context's IO on the UI thread, inside a
    // frame. Dear ImGui reads all of it from here as parts draw, and it is
    // put back before the frame goes on.
    let kept = unsafe {
        let io = &mut *sys::igGetIO_Nil();
        let kept = (io.KeysData, [io.KeyCtrl, io.KeyShift, io.KeyAlt, io.KeySuper], io.KeyMods);
        let buttons = (io.MouseDown, io.MouseClicked, io.MouseReleased, io.MouseDoubleClicked, io.MouseClickedCount, io.MouseDownDuration);
        for key in &mut io.KeysData {
            (key.Down, key.DownDuration, key.DownDurationPrev) = (false, -1.0, -1.0);
        }
        (io.KeyCtrl, io.KeyShift, io.KeyAlt, io.KeySuper, io.KeyMods) = (false, false, false, false, 0);
        (io.MouseDown, io.MouseClicked, io.MouseReleased, io.MouseDoubleClicked) = ([false; 5], [false; 5], [false; 5], [false; 5]);
        (io.MouseClickedCount, io.MouseDownDuration) = ([0; 5], [-1.0; 5]);
        (kept, buttons)
    };
    let out = draw();
    // SAFETY: as above.
    unsafe {
        let io = &mut *sys::igGetIO_Nil();
        let ((keys, held, mods), buttons) = kept;
        (io.KeysData, [io.KeyCtrl, io.KeyShift, io.KeyAlt, io.KeySuper], io.KeyMods) = (keys, held, mods);
        (io.MouseDown, io.MouseClicked, io.MouseReleased, io.MouseDoubleClicked, io.MouseClickedCount, io.MouseDownDuration) = buttons;
    }
    super::drag::pick_up(carried);
    KEYS.with(|k| {
        let k = &mut *k.borrow_mut();
        (k.up, k.tab_held, k.own) = (up, tab_held, own);
    });
    out
}

/// Give the keyboard to what a page's own key is opening (a menu, a pane),
/// so the arrows and Return are its rows'.
pub(crate) fn take() {
    if !steering() {
        steer(true);
    }
}

/// A form with a row cursor of its own is being drawn: Tab moves that, and
/// does not begin steering. Said each frame.
pub(crate) fn hold_tab() {
    KEYS.with(|k| k.borrow_mut().tab_held = true);
}

/// A popup has a use of its own for Tab, or for the arrows: they do not
/// begin steering. Said each frame it is drawn.
pub(crate) fn own(tab: bool, arrows: bool) {
    KEYS.with(|k| k.borrow_mut().own = [tab, arrows]);
}

/// Take the keyboard's ring as the window begins, before its parts draw.
pub(super) fn begin(ui: &Ui) {
    crate::ui::interact::begin_keys(ui);
    // Control and Tab go to the next document (`app::shortcuts`), not
    // through Dear ImGui's list of its windows.
    // SAFETY: edits the current context on the UI thread.
    unsafe {
        let ctx = &mut *sys::igGetCurrentContext();
        (ctx.ConfigNavWindowingKeyNext, ctx.ConfigNavWindowingKeyPrev) = (0, 0);
    }
    let io = ui.io();
    let clicked = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_clicked(b));
    let popup = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
    let mods = io.key_ctrl() || io.key_super() || io.key_alt();
    let [own_tab, own_arrows] = KEYS.with(|k| std::mem::take(&mut k.borrow_mut().own));
    let tab_held = KEYS.with(|k| std::mem::take(&mut k.borrow_mut().tab_held)) && !popup || own_tab;
    if steering() {
        let leave = !popup && ui.is_key_pressed_with_repeat(Key::Escape, false)
            && !ui.is_any_item_active() && !crate::ui::interact::text_active(ui);
        if clicked || leave {
            steer(false);
        }
    } else if !clicked && !mods && !io.want_text_input() && start_key(ui, popup && !own_arrows, tab_held) {
        steer(true);
        // Dear ImGui read this press before it was steering: the press is
        // sent again, so the first Tab already lands on a part.
        // SAFETY: queues input for the next frame on the UI thread's IO.
        unsafe {
            let io = sys::igGetIO_Nil();
            let key = Key::Tab as sys::ImGuiKey;
            if ui.is_key_pressed(Key::Tab) {
                sys::ImGuiIO_AddKeyEvent(io, key, false);
                sys::ImGuiIO_AddKeyEvent(io, key, true);
            }
        }
        crate::perf::keep_drawing("keys");
    }
    // Dear ImGui sends Tab to the next text field of the window even while
    // nobody steers. A page's own Tab is the page's, so it goes there only
    // from a field or in a menu.
    if !steering() && (!popup || own_tab) && !ui.io().want_text_input() {
        // SAFETY: names the key's owner on the UI thread's context; it holds
        // until the key is let go.
        unsafe { sys::igSetKeyOwner(Key::Tab as sys::ImGuiKey, ui.get_id("##keys-tab").raw(), 0) };
    }
    hold(ui, clicked);
}

/// The press that begins steering: Tab anywhere, an arrow in an open menu.
fn start_key(ui: &Ui, popup: bool, tab_held: bool) -> bool {
    (!tab_held && ui.is_key_pressed(Key::Tab)) || (popup && [Key::DownArrow, Key::UpArrow].into_iter().any(|k| ui.is_key_pressed(k)))
}

/// Option held alone.
fn hold(ui: &Ui, clicked: bool) {
    let now = ui.time();
    let alt = ui.io().key_alt();
    let other = alt && (clicked || ui.is_mouse_down(MouseButton::Left) || other_key());
    KEYS.with(|k| {
        let mut k = k.borrow_mut();
        k.labels.clear();
        if crate::paint_probe::pose::options() {
            (k.held, k.spoiled, k.up) = (None, false, true);
            return;
        }
        if !alt {
            (k.held, k.spoiled, k.up) = (None, false, false);
            return;
        }
        k.spoiled |= other;
        let since = *k.held.get_or_insert(now);
        k.up = shows(since, now, k.spoiled);
        if !k.spoiled && !k.up {
            crate::perf::keep_drawing("shortcut labels");
        }
    });
}

fn shows(since: f64, now: f64, spoiled: bool) -> bool {
    !spoiled && now - since >= HOLD
}

/// Whether a key other than Option is down.
fn other_key() -> bool {
    let option = [sys::ImGuiKey_LeftAlt as sys::ImGuiKey, sys::ImGuiKey_RightAlt as sys::ImGuiKey];
    let keys = sys::ImGuiKey_Tab as sys::ImGuiKey..sys::ImGuiKey_GamepadStart as sys::ImGuiKey;
    // SAFETY: reads named keys' state on the UI thread's context.
    keys.into_iter().any(|key| !option.contains(&key) && unsafe { sys::igIsKeyDown_Nil(key) })
}

/// The part with the ring went (a list let go of its row, a page changed):
/// Dear ImGui looks for the next part after it and never finds it, so Tab
/// does nothing. With the ring put away Tab begins at the window's first
/// part, and Shift+Tab at its last. Called once every window is drawn.
fn find_ring() {
    if !steering() {
        return;
    }
    // SAFETY: reads and edits the current context on the UI thread, inside
    // a frame.
    unsafe {
        let ctx = &*sys::igGetCurrentContext();
        let id = if ctx.NavIdIsAlive { 0 } else { ctx.NavId };
        let frames = KEYS.with(|k| {
            let lost = &mut k.borrow_mut().lost;
            *lost = match *lost {
                _ if id == 0 => (0, 0),
                (was, n) if was == id => (id, n.saturating_add(1)),
                _ => (id, 1),
            };
            lost.1
        });
        match frames {
            // A part may miss the one frame in which its page is changing.
            1 => crate::perf::keep_drawing("keys"),
            2 => sys::igSetNavCursorVisible(false),
            _ => {}
        }
    }
}

/// The labels over the parts drawn this frame, and the card of the keys no
/// part has. Called after the last window. An open menu shows its own rows'
/// keys and has the keyboard, so there is no card over it.
pub(super) fn draw(ui: &Ui) {
    find_ring();
    let (labels, mut works) = KEYS.with(|k| {
        let mut k = k.borrow_mut();
        #[cfg(test)]
        k.drawn.clear();
        (std::mem::take(&mut k.labels), std::mem::take(&mut k.works))
    });
    if ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP) {
        works.clear();
    }
    if labels.is_empty() && works.is_empty() {
        return;
    }
    let sizes: Vec<[f32; 2]> = {
        let _bold = crate::ui::kit::words::push_bold(ui);
        let _size = ui.push_font_with_size(None, theme::CAPTION_SIZE);
        labels.iter().map(|l| [cap::label_width(ui, &l.chord) + 2.0 * PAD, cap::COMPACT_HEIGHT]).collect()
    };
    let words = if labels.is_empty() { Vec::new() } else { under::letters() };
    let (card, places) = settle(&labels, &sizes, &works, &words, ui.io().display_size());
    if card.is_some() || !labels.is_empty() {
        crate::paint_probe::pose::options_drawn();
    }
    #[cfg(test)]
    KEYS.with(|k| {
        let card = card.iter().flat_map(|c| c.keys()).map(str::to_owned);
        k.borrow_mut().drawn = labels.iter().map(|l| l.chord.clone()).chain(card).collect();
    });
    if let Some(card) = &card {
        card.draw(ui);
    }
    let _bold = crate::ui::kit::words::push_bold(ui);
    let _size = ui.push_font_with_size(None, theme::CAPTION_SIZE);
    let dl = theme::paint_over_all();
    for (l, (a, b)) in labels.iter().zip(places).filter_map(|(l, at)| Some((l, at?))) {
        dl.add_rect(a, b, t::TEXT).filled(true).build();
        cap::label(ui, &l.chord, [a[0] + PAD, a[1]], cap::COMPACT_HEIGHT, |at, run| {
            dl.add_text(at, t::ON_LIGHT, run);
        });
    }
}

/// The space at each side of a label's keys.
const PAD: f32 = 4.0;

type Part = ([f32; 2], [f32; 2]);

/// The card, and where each label goes, `sizes` large: `None` for one that
/// is not drawn. A label that has no room clear of the `words` on screen and
/// of the others is left out, and its key is on the card.
fn settle<'a>(labels: &[Label], sizes: &[[f32; 2]], works: &'a [Works], words: &[Part], screen: [f32; 2]) -> (Option<works::Card<'a>>, Vec<Option<Part>>) {
    let parts: Vec<Part> = labels.iter().map(|l| (l.min, l.max)).collect();
    let again: Vec<bool> = (0..labels.len())
        .map(|n| labels[n + 1..].iter().any(|l| l.chord == labels[n].chord && same_key(parts[n], (l.min, l.max))))
        .collect();
    let mut left_out = vec![false; labels.len()];
    loop {
        let shown: Vec<works::Labelled<'_>> = labels
            .iter()
            .enumerate()
            .map(|(n, l)| (if l.works && !left_out[n] && !again[n] { l.chord.as_str() } else { "" }, [l.min, l.max]))
            .collect();
        let card = works::lay(works, &shown, screen);
        let mut taken: Vec<Part> = card.iter().map(|c| (c.min, c.max)).collect();
        let mut places = vec![None; labels.len()];
        let mut lost = left_out.clone();
        for (n, l) in labels.iter().enumerate() {
            if l.written || again[n] || left_out[n] || card.as_ref().is_some_and(|c| c.covered[n]) {
                continue;
            }
            places[n] = place(parts[n], sizes[n], in_strip(parts[n], &parts), screen, &taken, words);
            taken.extend(places[n]);
            lost[n] = places[n].is_none();
        }
        // Only more of them are left out each time, so this ends.
        if lost == left_out {
            return (card, places);
        }
        left_out = lost;
    }
}

/// Whether `a` and `b` have one key that is shown once, on `b`: `a` is the
/// name of the field `b`, just left of it on its line, or the two are tabs
/// of one strip.
fn same_key(a: Part, b: Part) -> bool {
    const NEAR: f32 = 24.0;
    let gap = b.0[0] - a.1[0];
    let line = gap >= 0.0 && a.0[1] < b.1[1] && b.0[1] < a.1[1];
    line && (gap <= NEAR || (a.0[1] == b.0[1] && a.1[1] == b.1[1]))
}

/// Whether `part` is a tool with another right under or over it, as in the
/// strip at the left of a picture: a label at its foot would be on that one.
fn in_strip(part: Part, parts: &[Part]) -> bool {
    let tall = part.1[1] - part.0[1];
    let same = |a: f32, b: f32| (a - b).abs() < 1.0;
    parts.iter().any(|p| {
        let off = (p.0[1] - part.0[1]).abs();
        same(p.0[0], part.0[0]) && same(p.1[0], part.1[0]) && off > 1.0 && off < tall * 1.5
    })
}

/// Whether two are less than `gap` apart.
fn meet(a: Part, b: Part, gap: f32) -> bool {
    (0..2).all(|n| a.0[n] < b.1[n] + gap && b.0[n] < a.1[n] + gap)
}

/// Where a label `size` big goes on a part: the first of its [`spots`] that
/// is in the window, on none of the `words` and clear of what is `taken`.
fn place(part: Part, size: [f32; 2], strip: bool, screen: [f32; 2], taken: &[Part], words: &[Part]) -> Option<Part> {
    /// A letter's corners stand this far off its ink.
    const ROUND: f32 = 1.0;
    let near: Vec<Part> = words.iter().copied().filter(|w| meet(*w, part, size[0].max(size[1]))).collect();
    spots(part, size, strip, screen).into_iter().map(|[x, y]| ([x, y], [x + size[0], y + size[1]])).find(|at| {
        at.0[0] >= 0.0 && at.0[1] >= 0.0 && at.1[0] <= screen[0] && at.1[1] <= screen[1]
            && !taken.iter().any(|t| meet(*at, *t, 1.0))
            && !near.iter().any(|w| meet(*at, *w, -ROUND))
    })
}

/// The places for a label `w` by `h` on a part, the best first: beside its
/// picture in a strip of tools, at the right inside a wide one and on
/// leftwards from there, else under its picture or over it, moved along no
/// further than it still touches the part.
fn spots((min, max): Part, [w, h]: [f32; 2], strip: bool, screen: [f32; 2]) -> Vec<[f32; 2]> {
    const WIDE: f32 = 120.0;
    /// What a tool has round its picture.
    const RIM: f32 = 2.0;
    /// A field's own mark at its right.
    const MARK: f32 = 24.0;
    const EDGE: f32 = 4.0;
    const MOST: f32 = 24.0;
    let across = max[0] - min[0];
    let middle = ((min[1] + max[1] - h) * 0.5).round();
    let mut out = Vec::new();
    if across > WIDE {
        let first = (max[0] - w - MARK).round();
        out.extend((0_u16..).map(|n| first - 8.0 * f32::from(n)).take_while(|x| *x >= min[0] + EDGE).map(|x| [x, middle]));
    } else if strip {
        return vec![[(max[0] - RIM).round(), middle], [(min[0] + RIM - w).round(), middle]];
    }
    let centre = ((min[0] + max[0] - w) * 0.5).clamp(0.0, (screen[0] - w).max(0.0)).round();
    let most = ((across + w) * 0.5 - EDGE).clamp(0.0, MOST);
    for y in [max[1] - RIM, min[1] + RIM - h] {
        out.push([centre, y.round()]);
        for n in (1_u16..).map(|n| 2.0 * f32::from(n)).take_while(|n| *n <= most) {
            out.extend([[centre + n, y.round()], [centre - n, y.round()]]);
        }
    }
    out
}

/// The letters and digits a list is typed in.
const LETTERS: [(Key, char); 36] = [
    (Key::A, 'a'), (Key::B, 'b'), (Key::C, 'c'), (Key::D, 'd'), (Key::E, 'e'), (Key::F, 'f'), (Key::G, 'g'), (Key::H, 'h'),
    (Key::I, 'i'), (Key::J, 'j'), (Key::K, 'k'), (Key::L, 'l'), (Key::M, 'm'), (Key::N, 'n'), (Key::O, 'o'), (Key::P, 'p'),
    (Key::Q, 'q'), (Key::R, 'r'), (Key::S, 's'), (Key::T, 't'), (Key::U, 'u'), (Key::V, 'v'), (Key::W, 'w'), (Key::X, 'x'),
    (Key::Y, 'y'), (Key::Z, 'z'), (Key::Key0, '0'), (Key::Key1, '1'), (Key::Key2, '2'), (Key::Key3, '3'), (Key::Key4, '4'),
    (Key::Key5, '5'), (Key::Key6, '6'), (Key::Key7, '7'), (Key::Key8, '8'), (Key::Key9, '9'),
];

/// The letter pressed this frame, with no modifier.
pub(super) fn letter(ui: &Ui) -> Option<char> {
    if ui.io().key_alt() { None } else { bare_letter(ui) }
}

/// The letter pressed this frame with Option held and nothing else.
pub(super) fn option_letter(ui: &Ui) -> Option<char> {
    if ui.io().key_alt() { bare_letter(ui) } else { None }
}

fn bare_letter(ui: &Ui) -> Option<char> {
    let io = ui.io();
    if io.key_ctrl() || io.key_super() || io.want_text_input() {
        return None;
    }
    LETTERS.iter().find(|(k, _)| ui.is_key_pressed(*k)).map(|(_, c)| *c)
}

/// Which of `names` the letters typed so far go to, from `on`: for a list
/// that has the keyboard.
pub(crate) fn jump<'a>(ui: &Ui, names: impl Iterator<Item = &'a str>, on: Option<usize>) -> Option<usize> {
    found(&typing(ui)?, names, on)
}

/// The letters typed so far, in the frame one of them is pressed.
pub(super) fn typing(ui: &Ui) -> Option<String> {
    let c = letter(ui)?;
    let (now, frame) = (ui.time(), ui.frame_count());
    Some(KEYS.with(|k| {
        let k = &mut *k.borrow_mut();
        // Each row of a list asks in the same frame.
        if k.typed_in != frame {
            if now - k.typed.1 > TYPING {
                k.typed.0.clear();
            }
            k.typed.0.push(c);
            (k.typed.1, k.typed_in) = (now, frame);
        }
        k.typed.0.clone()
    }))
}

/// The first name that begins with `typed`, looking on from `on`: one
/// letter goes to the next name, more stay on a name that still fits.
fn found<'a>(typed: &str, names: impl Iterator<Item = &'a str>, on: Option<usize>) -> Option<usize> {
    let names: Vec<bool> = names.map(|n| n.to_lowercase().starts_with(typed)).collect();
    let from = on.map_or(0, |on| if typed.len() == 1 { on + 1 } else { on });
    (0..names.len()).map(|n| (from + n) % names.len()).find(|n| names[*n])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_goes_to_a_name() {
        let names = || ["banshee", "ghost", "Gauss", "warthog"].into_iter();
        assert_eq!(found("g", names(), None), Some(1));
        assert_eq!(found("g", names(), Some(1)), Some(2), "one letter goes on to the next");
        assert_eq!(found("ga", names(), Some(2)), Some(2), "more stay while they fit");
        assert_eq!(found("z", names(), Some(1)), None);
        assert_eq!(found("z", std::iter::empty(), None), None);
    }

    #[test]
    fn labels_wait_for_option_alone() {
        assert!(!shows(1.0, 1.2, false));
        assert!(shows(1.0, 1.31, false));
        assert!(!shows(1.0, 5.0, true));
    }

    #[test]
    fn labels_stay_in_the_window_and_apart() {
        let screen = [200.0, 100.0];
        let first = place(([0.0, 80.0], [22.0, 100.0]), [30.0, 14.0], false, screen, &[], &[]).unwrap();
        assert!(first.0[0] >= 0.0 && first.1[1] <= 100.0);
        let next = place(([22.0, 80.0], [44.0, 100.0]), [30.0, 14.0], false, screen, &[first], &[]).unwrap();
        assert!(next.0[0] > first.1[0]);
    }

    #[test]
    fn a_label_keeps_off_the_words() {
        let screen = [1440.0, 900.0];
        // A row of a list with "5 min ago" at its end.
        let row = ([270.0, 300.0], [1130.0, 340.0]);
        let ago = ([1062.0, 314.0], [1118.0, 326.0]);
        let (a, b) = place(row, [12.0, 14.0], false, screen, &[], &[ago]).unwrap();
        assert!(b[0] <= ago.0[0] + 1.0 && a[0] > row.0[0], "before it, on the row");
        assert_eq!(a[1], 313.0);
        // A tool over a tab with a name, and words over it too.
        let tool = ([20.0, 54.0], [42.0, 76.0]);
        let tab = ([10.0, 80.0], [90.0, 94.0]);
        let (a, _) = place(tool, [26.0, 14.0], false, screen, &[], &[tab]).unwrap();
        assert!(a[1] < tool.0[1], "over it when its foot has no room");
        assert_eq!(place(tool, [26.0, 14.0], false, screen, &[], &[tab, ([0.0, 40.0], [90.0, 54.0])]), None);
    }

    fn told(chord: &str, min: [f32; 2], max: [f32; 2]) -> Label {
        Label { chord: chord.into(), works: true, written: false, min, max }
    }

    #[test]
    fn a_label_with_no_room_is_on_the_card_and_a_written_one_is_said_once() {
        let screen = [1440.0, 900.0];
        let works = [Works { place: "Everywhere", rows: [("S", "Save"), ("O", "Open"), ("K", "Find")].map(|(k, d)| (k.to_owned(), d.to_owned())).to_vec() }];
        let labels = [
            told("S", [100.0, 54.0], [122.0, 76.0]),
            told("O", [300.0, 54.0], [322.0, 76.0]),
            Label { written: true, ..told("K", [500.0, 54.0], [522.0, 76.0]) },
        ];
        let words = [([250.0, 30.0], [380.0, 100.0])];
        let (card, places) = settle(&labels, &[[14.0, 14.0]; 3], &works, &words, screen);
        assert!(places[0].is_some() && places[1].is_none() && places[2].is_none());
        assert_eq!(card.unwrap().keys().collect::<Vec<_>>(), ["O"]);
    }

    #[test]
    fn labels_side_by_side_are_never_on_one_another() {
        let screen = [1440.0, 900.0];
        let labels: Vec<Label> = (0..12_u8).map(|n| told(&format!("k{n}"), [20.0 + 24.0 * f32::from(n), 54.0], [42.0 + 24.0 * f32::from(n), 76.0])).collect();
        let (_, places) = settle(&labels, &[[30.0, 14.0]; 12], &[], &[], screen);
        let drawn: Vec<Part> = places.into_iter().flatten().collect();
        assert!(drawn.len() >= 9, "{}", drawn.len());
        for (n, a) in drawn.iter().enumerate() {
            assert!(drawn[n + 1..].iter().all(|b| !meet(*a, *b, 0.0)));
        }
    }

    #[test]
    fn a_label_keeps_off_the_pictures_of_the_tools() {
        let screen = [1440.0, 900.0];
        let tool = |x: f32, y: f32| ([x, y], [x + 22.0, y + 22.0]);
        let strip = [tool(250.0, 110.0), tool(250.0, 133.0), tool(250.0, 156.0)];
        for part in strip {
            assert!(in_strip(part, &strip));
            let (min, _) = place(part, [12.0, 14.0], true, screen, &[], &[]).unwrap();
            assert!(min[0] >= part.1[0] - 3.0 && min[1] > part.0[1], "beside its picture");
        }
        let bar = [tool(20.0, 55.0), tool(44.0, 55.0), tool(20.0, 110.0)];
        assert!(!in_strip(bar[0], &bar));
        let (min, _) = place(bar[0], [18.0, 14.0], false, screen, &[], &[]).unwrap();
        assert!(min[1] >= bar[0].1[1] - 3.0, "under its picture");
    }

    #[test]
    fn a_name_and_its_field_and_a_strip_of_tabs_show_their_key_once() {
        let name = ([1146.0, 170.0], [1190.0, 190.0]);
        let field = ([1198.0, 170.0], [1370.0, 190.0]);
        assert!(same_key(name, field) && !same_key(field, name));
        assert!(!same_key(name, ([1198.0, 200.0], [1370.0, 220.0])), "another line");
        let tab = |x: f32| ([x, 84.0], [x + 60.0, 106.0]);
        assert!(same_key(tab(30.0), tab(300.0)) && !same_key(tab(300.0), tab(30.0)));
    }
}
