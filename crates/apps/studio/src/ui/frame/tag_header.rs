//! A tag's head on the Bench, the same in every lens
//! (docs/apps/studio/tag-editing.md, "The tag sheet"): navigation, name and
//! actions; the group and the whole path, selectable, with Copy; whether an
//! edit is possible, what it reaches and where it is saved; the lens tabs.
//! Actions give way before the name does, and the path and destination rows
//! are always drawn.
use dear_imgui_rs::StyleColor;

use super::*;
use crate::app::frame::Scope;
use crate::app::live::Target;
use crate::app::tag_api;
use crate::app::tag_doc::Access;
use crate::theme::icon;

const PAD: f32 = 8.0;
const TAG_ACTIONS: &str = "Tag actions";
const ASK: &str = "Ask Agent";
const BESIDE: &str = "World beside";

/// At small widths the destination gets its own row so the path remains usable.
fn destination_shares_path(width: f32) -> bool {
    width >= 600.0
}

fn actions_share_title(width: f32) -> bool {
    width >= 440.0
}

/// Whether an edit is possible, what it reaches and where it is saved.
/// `access` is none until the tag's document is read; `maps` is how many
/// maps hold the tag, none while the index is not ready.
fn destination(
    browsing: Option<&str>,
    access: Option<&Access>,
    scope: &Scope,
    maps: Option<usize>,
    package: &str,
) -> String {
    let first = |why: &str| {
        why.split([':', '('])
            .next()
            .unwrap_or(why)
            .trim_end()
            .to_owned()
    };
    if let Some(map) = browsing {
        return format!("Read-only \u{b7} browsing {map}");
    }
    match access {
        None => return "Opening the tag\u{2026}".to_owned(),
        Some(Access::Read(why)) => return format!("Read-only \u{b7} {}", first(why)),
        Some(Access::None(why)) => return format!("Not editable \u{b7} {}", first(why)),
        Some(Access::Edit) => {}
    }
    let reach = match (scope, maps) {
        (Scope::Level(map), Some(n)) if n > 1 => {
            format!("Editable for {map} only \u{b7} shared by {n} maps")
        }
        (Scope::Level(map), _) => format!("Editable for {map} only"),
        (Scope::Everywhere, Some(1)) => "Editable \u{b7} used by 1 map".to_owned(),
        (Scope::Everywhere, Some(n)) => format!("Shared \u{b7} edits reach all {n} maps"),
        (Scope::Everywhere, None) => "Shared \u{b7} edits reach every map that uses it".to_owned(),
    };
    format!("{reach} \u{b7} saved in {package}")
}

fn group_code(key: &tags::repo::TagKey) -> String {
    tags::defs::fourcc_text(key.group)
}

/// `path` as lines no wider than `max`, broken after a separator where one
/// fits, inside a part only when the part alone is wider. The lines join
/// back to `path`.
fn wrap_path(path: &str, max: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for part in path.split_inclusive(['\\', '/']) {
        if !line.is_empty() && measure(&format!("{line}{part}")) > max {
            lines.push(std::mem::take(&mut line));
        }
        if line.is_empty() && measure(part) > max {
            for c in part.chars() {
                line.push(c);
                if line.chars().count() > 1 && measure(&line) > max {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, c.to_string()));
                }
            }
        } else {
            line.push_str(part);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

fn path_lines(ui: &Ui, key: &tags::repo::TagKey, width: f32) -> Vec<String> {
    let spacing = ui.clone_style().item_spacing()[0];
    let pad = 2.0 * ui.clone_style().frame_padding()[0];
    let used = ui.calc_text_size(group_code(key))[0] + theme::control_h() + 2.0 * spacing + pad;
    wrap_path(&key.path, (width - used).max(40.0), |s| {
        ui.calc_text_size(s)[0]
    })
}

/// Keep short paths next to the edit destination. Long ones use the
/// whole row before wrapping, so the end of a tag name stays visible.
fn detail(ui: &Ui, key: &tags::repo::TagKey, width: f32) -> (bool, Vec<String>) {
    if destination_shares_path(width) {
        let lines = path_lines(ui, key, width * 0.52);
        if lines.len() == 1 {
            return (true, lines);
        }
    }
    (false, path_lines(ui, key, width))
}

/// The head's height in a Bench `width` points wide.
pub(super) fn height(ui: &Ui, link: &frame::Link, width: f32) -> f32 {
    let Address::Tag { key, .. } = &link.address else {
        return HEAD_ROW;
    };
    let inner = width - 2.0 * ui.clone_style().window_padding()[0];
    let (inline, paths) = detail(ui, key, inner);
    let detail_rows = (paths.len() + usize::from(!inline)) as f32;
    let action_rows = if actions_share_title(inner) { 0.0 } else { 1.0 };
    (2.0 + action_rows) * HEAD_ROW + detail_rows * ui.frame_height()
}

/// This describes the transport. A connected game can still have edits
/// that need the next spawn, a rebuild, or the owner's intervention.
fn delivery(
    target: Target,
    issue: Option<crate::play::issues::Kind>,
) -> (&'static str, &'static str) {
    use crate::play::issues::Kind;
    match (target, issue) {
        (_, Some(Kind::Mismatch | Kind::Refused)) => (
            "Blocked",
            "The game refused an edit. See Pending edits for details.",
        ),
        (_, Some(Kind::Reload)) => (
            "Reload needed",
            "The game needs a map reload to apply this edit.",
        ),
        (Target::Off, _) => (
            "Draft",
            "Local preview only. Open the same map in the game to see live edits.",
        ),
        (Target::Attached { edit: false }, _) => {
            ("View only", "Sending edits to the attached game is off.")
        }
        (_, Some(Kind::Waiting)) => ("Pending", "An edit is waiting for the game."),
        _ => (
            "Live edits",
            "Sending supported edits as you work. Some fields take effect at the next use or spawn.",
        ),
    }
}

impl Studio {
    pub(super) fn tag_head_rows(
        &mut self,
        ui: &Ui,
        app: &mut App,
        l: &frame::Link,
        actions: &mut Vec<Action>,
    ) {
        let Address::Tag { key, .. } = &l.address else {
            return;
        };
        let here = app.loaded_map().map(str::to_owned);
        let name = frame::display_name(&l.address, here.as_deref());
        let tag = ::workspace::edits::key_text(key);
        let width = ui.content_region_avail()[0];
        // The identity band is distinct from the editor and its lens tabs.
        let (x0, y0) = (ui.cursor_pos()[0], ui.cursor_pos()[1]);
        let screen = ui.cursor_screen_pos();
        let (inline, paths) = detail(ui, key, width);
        let detail_rows = (paths.len() + usize::from(!inline)) as f32;
        let action_rows = if actions_share_title(width) { 0.0 } else { 1.0 };
        let band_h = (1.0 + action_rows) * HEAD_ROW + detail_rows * ui.frame_height();
        ui.get_window_draw_list()
            .add_rect(
                screen,
                [screen[0] + width, screen[1] + band_h],
                theme::INPUT,
            )
            .filled(true)
            .build();
        let centred = ((HEAD_ROW - ui.frame_height()) * 0.5).round();
        let square = ((HEAD_ROW - theme::control_h()) * 0.5).round();
        ui.set_cursor_pos([x0, y0 + square]);
        for (id, tip, forward, dir) in [
            (
                "bench-back",
                "Back to the tag before (Cmd+[, mouse button 4)",
                false,
                theme::Chevron::Left,
            ),
            (
                "bench-forward",
                "Forward (Cmd+], mouse button 5)",
                true,
                theme::Chevron::Right,
            ),
        ] {
            let off = ui.begin_disabled_with_cond(!can_step(app, forward));
            if theme::chevron_button(ui, id, tip, dir) {
                step(app, forward);
            }
            off.end();
            ui.same_line_with_spacing(0.0, 2.0);
        }
        let x = ui.cursor_pos()[0] + 4.0;
        let back = match (app.browsing().map(str::to_owned), &here) {
            (Some(map), _) => Some((format!("Open {map}"), Some(map))),
            (None, Some(map)) if app.session.is_open() => Some((format!("Back to {map}"), None)),
            _ => None,
        };
        let world = !repository(app) && (map_is_visible(app) || app.loaded_halo1().is_some());
        let mut beside = !home_parked(app);
        // The request chip, when present, follows the Ask button.
        let ask_w = controls::button_width(ui, &format!("{} {ASK}", icon::SPARKLES)) + 100.0;
        let more_w = controls::menu_width(ui, TAG_ACTIONS) + PAD;
        let right = ask_w + more_w;
        let glyph = theme::type_glyph::tag(key.group);
        let glyph_w = ui.calc_text_size(glyph.0)[0] + 4.0;
        let title_actions = if actions_share_title(width) {
            right
        } else {
            0.0
        };
        let name_room = (width - (x - x0) - glyph_w - title_actions - PAD).max(0.0);
        ui.set_cursor_pos([x, y0 + ((HEAD_ROW - ui.text_line_height()) * 0.5).round()]);
        theme::type_glyph::lead(ui, glyph);
        {
            let _title = ui.push_font(self.fonts.title);
            ui.set_cursor_pos([
                x + glyph_w,
                y0 + ((HEAD_ROW - ui.text_line_height()) * 0.5).round(),
            ]);
            let shown = controls::fit_text(ui, &name, name_room);
            ui.text_colored(theme::TEXT, &shown);
        }
        ui.set_item_tooltip(&name);

        let behind = app
            .frame
            .chain
            .cursor
            .filter(|c| *c > 0)
            .and_then(|c| app.frame.chain.links.get(c - 1))
            .map(|link| {
                crate::app::crumbs::own_name(link, here.as_deref()).map_or_else(
                    || frame::display_name(&link.address, here.as_deref()),
                    str::to_owned,
                )
            });
        let mut open_map = false;
        let mut go_behind = false;
        let mut toggled = false;
        let action_y = y0 + action_rows * HEAD_ROW + centred;
        ui.set_cursor_pos([x0 + (width - right).max(0.0), action_y]);
        if let Some(_menu) = controls::menu(ui, TAG_ACTIONS, "tag-head-more", "Tag and World actions") {
            if world
                && ui
                    .selectable_config(format!("{BESIDE}###tag-world-beside"))
                    .selected(beside)
                    .build()
            {
                beside = !beside;
                toggled = true;
            }
            if let Some((label, _)) = &back {
                open_map = ui
                    .selectable_config(format!("{label}###bench-back-to-map"))
                    .build();
            }
            if let Some(label) = &behind {
                go_behind = ui
                    .selectable_config(format!("Back to {label}###bench-crumb-behind"))
                    .build();
            }
            crate::ui::bring::strip(ui, app, &tag);
        }
        ui.set_cursor_pos([x0 + (width - ask_w).max(more_w), action_y]);
        crate::ui::console::ask_about_tag(ui, app, actions);
        if go_behind {
            step(app, false);
        }
        if toggled {
            app.frame.world_beside = Some(beside);
        }
        if open_map {
            match back.and_then(|(_, map)| map) {
                Some(map) => app.dispatch(Action::SelectMap(map)),
                None => show_map(app),
            }
        }

        // One read-only field keeps the entire path selectable, including
        // when the field scrolls horizontally in a narrow window.
        let row = ui.frame_height();
        let mut y = y0 + (1.0 + action_rows) * HEAD_ROW;
        let group = group_code(key);
        ui.set_cursor_pos([x0, y]);
        ui.align_text_to_frame_padding();
        ui.text_disabled(&group);
        let kind = crate::app::kinds::group_word(key.group).unwrap_or(&group);
        ui.set_item_tooltip(format!("{kind} ({group})"));
        let left = x0 + ui.item_rect_size()[0] + ui.clone_style().item_spacing()[0];
        let path_end = if inline {
            x0 + width * 0.52
        } else {
            x0 + width
        };
        let copy_w = theme::control_h() + ui.clone_style().item_spacing()[0];
        {
            let _bare = ui.push_style_color(StyleColor::FrameBg, [0.0; 4]);
            for (i, mut shown) in paths.into_iter().enumerate() {
                if i > 0 {
                    y += row;
                }
                ui.set_cursor_pos([left, y]);
                ui.set_next_item_width((path_end - left - copy_w).max(1.0));
                ui.input_text(format!("##tag-path-{i}"), &mut shown)
                    .read_only(true)
                    .build();
                ui.set_item_tooltip(&key.path);
            }
            ui.same_line();
            if controls::tool(ui, icon::COPY, "tag-path-copy", false, false) {
                crate::ui::interact::set_system_text(ui, &key.path);
            }
            ui.set_item_tooltip("Copy the path");
        }
        let dest_x = if inline {
            path_end + PAD
        } else {
            y += row;
            x0
        };

        // What an edit does.
        let maps = app
            .index()
            .ok()
            .and_then(|ix| ix.reach(&l.address))
            .map(|m| m.len());
        let package = app.write_target_name();
        let text = {
            let doc = app.shown_tags();
            let access = tag_api::find_tag(doc, &tag)
                .and_then(|id| doc.tag(id))
                .map(|t| &t.access);
            destination(app.browsing(), access, &l.scope, maps, &package)
        };
        ui.set_cursor_pos([dest_x, y]);
        ui.align_text_to_frame_padding();
        let room = (x0 + width - dest_x).max(0.0);
        let id = tag_api::find_tag(app.shown_tags(), &tag);
        let link = app.pairing.link.clone();
        let issue = id.and_then(|id| {
            link.as_ref()?
                .issues
                .iter()
                .filter(|r| r.target["tag"].as_u64() == Some(u64::from(id.0)))
                .max_by_key(|r| match r.kind {
                    crate::play::issues::Kind::Waiting => 0,
                    crate::play::issues::Kind::Reload => 1,
                    _ => 2,
                })
        });
        let (label, tip) = delivery(app.live.target(), issue.map(|r| r.kind));
        let live_w = controls::menu_width(ui, label) + PAD;
        let status = app.browsing().is_none() && id.is_some() && room >= live_w;
        let shown = controls::fit_text(
            ui,
            &text,
            (room - if status { live_w } else { 0. }).max(0.0),
        );
        controls::readout(ui, &shown, Some(theme::DIM));
        ui.set_item_tooltip(&text);
        if status {
            ui.set_cursor_pos([dest_x + room - live_w, y]);
            if let Some(_menu) = controls::menu(ui, label, "tag-game-delivery", tip) {
                ui.dummy([280., 0.]);
                let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + 280.);
                ui.text_wrapped(tip);
                if let Some(row) = issue {
                    ui.text_wrapped(&row.text);
                }
                if let Some(view) = link.as_ref() {
                    ui.text_wrapped(&view.text);
                    if matches!(app.live.target(), Target::Attached { .. }) {
                        self.play.edit_switch(ui, view);
                    }
                }
                if ui.selectable_config("Show pending edits").build() {
                    app.frame.drawer = Some(Drawer::Patches);
                }
            }
        }
        y += row;

        // The lenses.
        let lenses = lenses(&l.address);
        let labels: Vec<&str> = lenses.iter().map(|(_, label)| *label).collect();
        let on = lenses.iter().position(|(id, _)| l.lens == *id).unwrap_or(0);
        ui.set_cursor_pos([x0, y + square]);
        if let Some(i) = inspector_views(ui, &labels, "lens", on)
            && let Some(c) = app.frame.chain.cursor
            && let Some(link) = app.frame.chain.links.get_mut(c)
        {
            link.lens = lenses[i].0.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_routing_never_hides_a_reload_or_rejection() {
        use crate::play::issues::Kind;
        assert_eq!(delivery(Target::Own, None).0, "Live edits");
        assert_eq!(delivery(Target::Off, None).0, "Draft");
        assert_eq!(
            delivery(Target::Attached { edit: false }, None).0,
            "View only"
        );
        assert_eq!(delivery(Target::Own, Some(Kind::Reload)).0, "Reload needed");
        assert_eq!(delivery(Target::Own, Some(Kind::Mismatch)).0, "Blocked");
    }

    #[test]
    fn a_long_path_wraps_at_its_separators_and_loses_nothing() {
        let path = r"objects\vehicles\warthog\bitmaps\tires_bump";
        let chars = |s: &str| s.chars().count() as f32;
        let lines = wrap_path(path, 20.0, chars);
        assert_eq!(
            lines,
            [r"objects\vehicles\", r"warthog\bitmaps\", "tires_bump"]
        );
        assert_eq!(wrap_path(path, 100.0, chars), [path]);
        let narrow = wrap_path(path, 5.0, chars);
        assert_eq!(narrow.concat(), path);
        assert!(narrow.iter().all(|l| chars(l) <= 5.0));
    }

    #[test]
    fn destination_moves_below_the_path_in_narrow_windows() {
        assert!(!destination_shares_path(599.0));
        assert!(destination_shares_path(600.0));
        assert!(destination_shares_path(1200.0));
        assert!(!actions_share_title(439.0));
        assert!(actions_share_title(440.0));
    }

    #[test]
    fn the_destination_tells_editable_from_shared_and_read_only() {
        let level = Scope::Level("outskirts".into());
        let access = Access::Edit;
        let edit = Some(&access);
        assert_eq!(
            destination(None, edit, &level, Some(3), "pass"),
            "Editable for outskirts only \u{b7} shared by 3 maps \u{b7} saved in pass"
        );
        assert_eq!(
            destination(None, edit, &Scope::Everywhere, Some(3), "pass"),
            "Shared \u{b7} edits reach all 3 maps \u{b7} saved in pass"
        );
        assert_eq!(
            destination(Some("lockout"), edit, &level, None, "pass"),
            "Read-only \u{b7} browsing lockout"
        );
        assert!(!destination(None, None, &level, None, "pass").contains("saved in"));
    }
}
