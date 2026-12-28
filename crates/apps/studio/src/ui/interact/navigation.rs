//! Navigation is in visible order. The caller maps the result back to its
//! stable key, so a filter or sort never changes what a key refers to.
use dear_imgui_rs::{Key, Ui};

use super::Panel;
use crate::app::shell::Page;
use crate::app::shortcuts::Context;

/// A tab outside the visible strip may only be drawn next frame.
/// Scope the request to that frame and that group in that window.
pub(crate) fn tab_focus(ui: &Ui, group: &str, index: usize) {
    let target = super::with(|state| state.tab);
    if let Some((frame, id, n)) = target
        && frame == ui.frame_count() && index == n && ui.get_id(group).raw() == id
        && crate::ui::kit::keys::steering() && !super::text_active(ui)
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
    {
        super::with(|state| state.tab = None);
        ui.set_keyboard_focus_here();
    }
}

pub(crate) fn tab_step(
    ui: &Ui, group: &str, focused: bool, at: usize, count: usize, enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    if !focused || crate::ui::kit::touch::posed().is_some() || super::text_active(ui)
        || ui.io().key_ctrl() || ui.io().key_super() || ui.io().key_alt()
    {
        return None;
    }
    let key = [Key::LeftArrow, Key::RightArrow, Key::Home, Key::End].into_iter().find(|&k| ui.is_key_pressed(k))?;
    let to = next_tab(key, at, count, enabled)?;
    let target = (ui.frame_count() + 1, ui.get_id(group).raw(), to);
    super::with(|state| state.tab = Some(target));
    crate::perf::keep_drawing("tab focus");
    Some(to)
}

fn next_tab(key: Key, at: usize, count: usize, enabled: impl Fn(usize) -> bool) -> Option<usize> {
    match key {
        Key::LeftArrow => (0..at).rev().find(|&i| enabled(i)),
        Key::RightArrow => (at + 1..count).find(|&i| enabled(i)),
        Key::Home => (0..count).find(|&i| enabled(i)),
        Key::End => (0..count).rev().find(|&i| enabled(i)),
        _ => None,
    }.filter(|&i| i != at)
}

/// Explicit pane focus wins over a picture under the pointer. The Library
/// can stand beside every page, including a document without a level.
pub(crate) fn pane_context(page: Page, panel: Option<Panel>) -> Option<Context> {
    if !matches!(panel, Some(Panel::Library | Panel::TagData)) {
        match page {
            Page::Link(crate::app::shell::LinkPage::Settings) => return Some(Context::Settings),
            Page::Link(crate::app::shell::LinkPage::Shortcuts) => return Some(Context::Shortcuts),
            Page::Doc(crate::app::Doc::Skulls) => return Some(Context::Skulls),
            _ => {}
        }
    }
    match panel? {
        Panel::Library => Some(Context::Browser),
        Panel::TagData => Some(Context::TagData),
        Panel::Outliner if page == Page::World => Some(Context::Outliner),
        Panel::Scripts => Some(Context::LevelScripts),
        _ => None,
    }
}

/// Move within a list that owns the keys. A search box may lend Up and
/// Down to its results, keeping Home and End for the text.
pub(crate) fn list_step(ui: &Ui, current: Option<usize>, len: usize, page: usize) -> Option<usize> {
    if super::text_active(ui) || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP) {
        return None;
    }
    result_step(ui, current, len, page)
}

pub(crate) fn result_step(ui: &Ui, current: Option<usize>, len: usize, page: usize) -> Option<usize> {
    let io = ui.io();
    if io.key_ctrl() || io.key_super() || io.key_alt() || (io.want_text_input() && io.key_shift()) {
        return None;
    }
    let key = [Key::UpArrow, Key::DownArrow, Key::PageUp, Key::PageDown, Key::Home, Key::End]
        .into_iter()
        .find(|&key| ui.is_key_pressed(key))?;
    destination(key, current, len, page, io.want_text_input())
}

fn destination(key: Key, current: Option<usize>, len: usize, page: usize, typing: bool) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let at = current.unwrap_or(0).min(last);
    match key {
        Key::Home if !typing => Some(0),
        Key::End if !typing => Some(last),
        Key::UpArrow => Some(at.saturating_sub(1)),
        Key::DownArrow => Some(if current.is_none() { 0 } else { (at + 1).min(last) }),
        Key::PageUp => Some(at.saturating_sub(page.max(1))),
        Key::PageDown => Some(at.saturating_add(page.max(1)).min(last)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell::{Doc, LinkPage};
    use crate::app::shortcuts::{Chord, Command, resolve};

    #[test]
    fn every_link_page_is_in_the_shared_cases() {
        // Check both directions. Adding a variant requires naming it here,
        // and adding it here without registering it also fails.
        macro_rules! links {
            ($($name:ident),+ $(,)?) => {{
                let position = |link: LinkPage| match link {
                    $(LinkPage::$name => stringify!($name)),+
                };
                let named = [$(LinkPage::$name),+];
                assert_eq!(LinkPage::ALL.len(), named.len());
                for link in named {
                    assert!(pages().any(|page| page == Page::Link(link)), "{}", position(link));
                }
            }}
        }
        links!(
            Home, GettingReady, Vr, Session, Rendering, Objects, Profiler, Devices, Guide, Games, Pose, Extract,
            Films, Strings, Fonts, Controls, Make, History, Shortcuts, NewPicture,
            GenerateLightmaps, Training, LevelChecks, Mocap, ShortFilm, Settings, Kit,
        );
    }

    fn pages() -> impl Iterator<Item = Page> {
        use crate::app::shell::Doc::{Asset, Campaigns, Forge, GameContent, Hud, Map, Material, Package, Playlists,
            Rules, Skulls, Sound, SourceAsset, Tag, Ui, Voice};
        // The same cases build the fixtures and check exhaustiveness.
        // A new document or kind of page must have a representative here.
        macro_rules! cases {
            ($($pattern:pat => $example:expr),+ $(,)?) => {{
                let check = |page: Page| match page { $($pattern => ()),+ };
                [$($example),+].into_iter().inspect(move |page| check(*page))
            }}
        }
        cases!(
            Page::World => Page::World, Page::Tag => Page::Tag, Page::Scripts => Page::Scripts,
            Page::Cinematics => Page::Cinematics, Page::Sky => Page::Sky,
            Page::Link(_) => Page::Link(LinkPage::Home),
            Page::Doc(Map) => Page::Doc(Map), Page::Doc(Playlists) => Page::Doc(Playlists),
            Page::Doc(Ui) => Page::Doc(Ui), Page::Doc(Hud) => Page::Doc(Hud),
            Page::Doc(Rules) => Page::Doc(Rules), Page::Doc(Voice) => Page::Doc(Voice),
            Page::Doc(Forge) => Page::Doc(Forge), Page::Doc(Skulls) => Page::Doc(Skulls),
            Page::Doc(Campaigns) => Page::Doc(Campaigns), Page::Doc(GameContent) => Page::Doc(GameContent),
            Page::Doc(Package) => Page::Doc(Package), Page::Doc(Tag(_)) => Page::Doc(Tag(map::TagId(1))),
            Page::Doc(SourceAsset(_)) => Page::Doc(SourceAsset(0)), Page::Doc(Material(_)) => Page::Doc(Material(0)),
            Page::Doc(Sound(_)) => Page::Doc(Sound(0)), Page::Doc(Asset(_)) => Page::Doc(Asset(0)),
        ).chain(LinkPage::ALL.into_iter().filter(|p| *p != LinkPage::Home).map(Page::Link))
    }

    #[test]
    fn a_text_row_never_takes_a_tools_copy_command() {
        use crate::app::shortcuts::{TABLE, row_can_copy};
        for context in Context::ALL {
            let claimed = TABLE.iter().any(|row| context.within(row.context)
                && row.chord == Chord { key: "C", cmd: true, ctrl: false, alt: false, shift: false });
            assert_eq!(row_can_copy(context), !claimed, "{context:?}");
        }
    }

    #[test]
    fn tab_navigation_skips_unavailable_targets_without_wrapping() {
        for (key, from, expected) in [
            (Key::RightArrow, 1, Some(3)), (Key::LeftArrow, 3, Some(1)),
            (Key::LeftArrow, 1, None), (Key::RightArrow, 3, None),
            (Key::End, 1, Some(3)), (Key::Home, 3, Some(1)),
            (Key::Home, 1, None), (Key::End, 3, None),
        ] {
            assert_eq!(next_tab(key, from, 5, |n| matches!(n, 1 | 3)), expected);
        }
    }

    #[test]
    fn outliner_navigation_never_edits_the_scene_or_moves_the_camera() {
        for (key, tool) in [("Home", Command::FrameAll), ("End", Command::SnapToGround)] {
            let chord = Chord { key, cmd: false, ctrl: false, alt: false, shift: false };
            assert_eq!(resolve(Context::Outliner, chord), None);
            assert_eq!(resolve(Context::Viewport, chord), Some(tool));
        }
    }

    #[test]
    fn side_panes_own_their_edit_commands_on_every_page() {
        for page in pages() {
            for (panel, context) in [(Panel::Library, Context::Browser), (Panel::TagData, Context::TagData)] {
                assert_eq!(pane_context(page, Some(panel)), Some(context), "{page:?}");
                for (key, shift, command) in [
                    ("C", false, Command::Copy), ("X", false, Command::Cut),
                    ("V", false, Command::Paste), ("D", false, Command::Duplicate),
                    ("Z", false, Command::Undo), ("Z", true, Command::Redo), ("Y", false, Command::Redo),
                ] {
                    let chord = Chord { key, cmd: true, ctrl: false, alt: false, shift };
                    let allowed = panel == Panel::TagData || matches!(command, Command::Copy | Command::Undo | Command::Redo);
                    assert_eq!(resolve(context, chord), allowed.then_some(command), "{page:?} {panel:?} {key}");
                }
            }
            let expected = match page {
                Page::World => Some(Context::Outliner),
                Page::Link(crate::app::shell::LinkPage::Settings) => Some(Context::Settings),
                Page::Link(crate::app::shell::LinkPage::Shortcuts) => Some(Context::Shortcuts),
                Page::Doc(crate::app::Doc::Skulls) => Some(Context::Skulls),
                _ => None,
            };
            assert_eq!(pane_context(page, Some(Panel::Outliner)), expected);
        }
    }

    #[test]
    fn a_popup_keeps_its_page_context_and_owns_the_closing_press() {
        use super::super::{begin_frame, enter_page, focused, with};
        for page in pages() {
            enter_page(page, 1);
            with(|s| s.focus = Some(Panel::Library));
            begin_frame(false);
            begin_frame(true);
            assert_eq!(focused(), Some(Panel::Library), "{page:?}");
            begin_frame(false);
            assert!(with(|s| s.popup_held_keys), "{page:?}");
            begin_frame(false);
            assert!(!with(|s| s.popup_held_keys), "{page:?}");
        }
    }

    #[test]
    fn changing_pages_cannot_paste_into_the_previous_document() {
        for page in pages() {
            let other = if page == Page::World { Page::Scripts } else { Page::World };
            super::super::enter_page(other, 1);
            super::super::pick_field(map::TagId(1), "health", false);
            super::super::with(|s| s.focused = Some(Panel::TagData));
            super::super::enter_page(page, 1);
            assert_eq!(super::super::focused(), None, "{page:?}");
            assert_eq!(super::super::picked_field(), None, "{page:?}");
            super::super::with(|s| s.focused = Some(Panel::Library));
            super::super::enter_page(other, 1);
            assert_eq!(super::super::focused(), Some(Panel::Library), "{page:?}");
        }
    }

    #[test]
    fn copying_rows_and_cancelling_a_drop_are_independent_on_every_page() {
        use super::super::{begin_frame, cancel_drag, copy_table, dragged, enter_page, take_row_copy, with};
        use crate::app::Action;
        use crate::app::interact::{ClipAction, Payload, Source};
        for page in pages() {
            begin_frame(false);
            enter_page(page, 1);
            with(|s| {
                s.drag = Some(Payload::Tag("tag:weap:x".into()));
                s.dragging = true;
            });
            copy_table([vec!["one".into(), "two".into()], vec!["three".into(), String::new()]]);
            assert!(cancel_drag(), "{page:?}");
            assert!(dragged().is_none(), "{page:?}");
            assert!(matches!(take_row_copy(), Some(Action::Clipboard(ClipAction::Copy(Source::Text(text))))
                if text == "one\ttwo\nthree\t"), "{page:?}");
            assert!(take_row_copy().is_none(), "{page:?}");
            copy_table([vec!["old".into()]]);
            begin_frame(false);
            assert!(take_row_copy().is_none(), "{page:?}");
        }
    }

    #[test]
    fn replacing_the_level_on_the_same_page_keeps_only_the_copy() {
        use super::super::{enter_page, focused, pick_field, picked_elements, picked_field, set_elements, with};
        for page in pages() {
            let tag = map::TagId(7);
            enter_page(page, 1);
            pick_field(tag, "objects", true);
            set_elements(tag, "objects", vec![3, 1]);
            with(|s| {
                s.focused = Some(Panel::Library);
                s.value_clip = true;
            });
            enter_page(page, 1);
            assert_eq!(picked_elements(tag, "objects"), [1, 3], "{page:?}");
            enter_page(page, 2);
            assert_eq!(focused(), None, "{page:?}");
            assert_eq!(picked_field(), None, "{page:?}");
            assert!(picked_elements(tag, "objects").is_empty(), "{page:?}");
            assert!(with(|s| s.value_clip), "{page:?}");
        }
    }

    #[test]
    fn list_keys_stay_in_visible_order_and_leave_the_caret_alone() {
        for (key, from, len, page, typing, expected) in [
            (Key::UpArrow, None, 3, 4, false, Some(0)),
            (Key::DownArrow, None, 3, 4, true, Some(0)),
            (Key::DownArrow, Some(0), 3, 4, false, Some(1)),
            (Key::DownArrow, Some(2), 3, 4, false, Some(2)),
            (Key::UpArrow, Some(0), 3, 4, false, Some(0)),
            (Key::PageDown, Some(5), 12, 4, false, Some(9)),
            (Key::PageUp, Some(1), 12, 4, false, Some(0)),
            (Key::PageDown, Some(11), 3, 4, false, Some(2)),
            (Key::Home, Some(11), 12, 0, false, Some(0)),
            (Key::End, None, 12, 0, false, Some(11)),
            (Key::End, None, 0, 0, false, None),
            (Key::Home, Some(5), 12, 4, true, None),
            (Key::End, Some(5), 12, 4, true, None),
        ] {
            assert_eq!(destination(key, from, len, page, typing), expected, "{key:?}");
        }
    }
}

/// Fold navigation needs the tree shape only on a press. Paging and
/// jumping to either end use the same visible order as a flat list.
pub(crate) fn tree_step(
    ui: &Ui, at: Option<usize>, len: usize, page: usize, shape: impl FnOnce() -> Vec<(usize, Option<bool>)>,
) -> Option<Step> {
    let io = ui.io();
    if super::text_active(ui) || io.key_ctrl() || io.key_super() || io.key_alt()
        || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
    {
        return None;
    }
    for (key, arrow) in [
        (Key::UpArrow, Arrow::Up), (Key::DownArrow, Arrow::Down),
        (Key::LeftArrow, Arrow::Left), (Key::RightArrow, Arrow::Right),
    ] {
        if ui.is_key_pressed(key) {
            return step(&shape(), at, arrow);
        }
    }
    list_step(ui, at, len, page).map(Step::Move)
}

/// An arrow key on the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

/// What an arrow does from row `at` of rows shaped `(depth, open)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Move(usize),
    Open(usize),
    Close(usize),
}

/// Up and Down move a row; Right opens a closed fold or goes into an open
/// one; Left closes an open fold or goes to the head it is under. With no
/// row yet, any arrow takes the first.
pub(crate) fn step(shape: &[(usize, Option<bool>)], at: Option<usize>, arrow: Arrow) -> Option<Step> {
    let n = shape.len();
    if n == 0 {
        return None;
    }
    let Some(at) = at.filter(|&i| i < n) else { return Some(Step::Move(0)) };
    let (depth, open) = shape[at];
    match arrow {
        Arrow::Up => at.checked_sub(1).map(Step::Move),
        Arrow::Down => (at + 1 < n).then_some(Step::Move(at + 1)),
        Arrow::Right => match open {
            Some(false) => Some(Step::Open(at)),
            Some(true) => (at + 1 < n && shape[at + 1].0 > depth).then_some(Step::Move(at + 1)),
            None => None,
        },
        Arrow::Left => match open {
            Some(true) => Some(Step::Close(at)),
            _ => (0..at).rev().find(|&i| shape[i].0 < depth).map(Step::Move),
        },
    }
}
