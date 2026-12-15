//! A tag's head on the Bench, the same in every lens
//! (docs/apps/studio/tag-editing.md, "The tag sheet"), on the page kit's
//! write chip (`controls::write_chip`): the identity (the group's mark,
//! the name, the group and the whole path, selectable, with Copy), then
//! navigation and **Tag actions**; the destination (the write chip: the
//! package and the maps edits reach, the unsaved count, or **Read only**
//! and why, beside how edits reach a game); then one row with the view
//! switch (the lenses, and a group's own editors in place of its Fields
//! lens), the one search of the form and the preview fold. Actions give
//! way before the name does, and the path and destination are always drawn.
use dear_imgui_rs::StyleColor;

use super::*;
use crate::app::frame::Scope;
use crate::app::live::Target;
use crate::app::tag_api;
use crate::app::tag_doc::Access;
use crate::fields::rich;
use crate::theme::icon;
use crate::ui::console::TagRequest;
use crate::ui::tags as sheet;

const PAD: f32 = theme::STRIP_INSET_X;
const MARK: f32 = 30.0;
const NAV_GAP: f32 = 2.0;
const MIN_TITLE: f32 = MARK + PAD + 112.0 + PAD;
const MIN_REQUEST: f32 = 48.0;
const TAG_ACTIONS: &str = "Tag actions";
const BESIDE: &str = "World beside";
const SAVE: &str = "Save";
/// The room the destination asks at the right of the path row before it
/// takes a row of its own: the write chip cuts its target in the middle
/// to fit what it gets.
const DEST_MIN: f32 = 320.0;
/// The least the write chip keeps beside how edits reach a game.
const CHIP_MIN: f32 = 96.0;
/// The search's least and most width on the view row, before its menu.
const SEARCH: (f32, f32) = (120.0, 320.0);

/// Measure the buttons in their actual faces. Reserve enough title to
/// recognise the document before putting actions on the same line.
struct Commands {
    nav: f32,
    menu: f32,
    ask: f32,
    space: f32,
}

impl Commands {
    fn measure(ui: &Ui) -> Self {
        Self {
            nav: 2.0 * theme::control_h() + NAV_GAP,
            menu: theme::menu_button_width(ui, TAG_ACTIONS, false),
            ask: TagRequest::button_width(ui),
            space: ui.clone_style().item_spacing()[0],
        }
    }

    fn full(&self) -> f32 {
        self.nav + self.menu + self.ask + 2.0 * self.space
    }

    fn share_title(&self, width: f32) -> bool {
        width >= MIN_TITLE + self.full() + self.space + MIN_REQUEST
    }

    /// Right-align the actual commands. The menu keeps its chevron and
    /// tooltip when the full label would crowd out a request.
    fn place(&self, width: f32, request: f32, square: f32) -> CommandRow {
        let available = if self.share_title(width) {
            width - MIN_TITLE
        } else {
            width
        };
        let reserve = if request > 0.0 {
            self.space + request.min(MIN_REQUEST)
        } else {
            0.0
        };
        let compact = self.full() + reserve > available;
        let buttons = self.full() - if compact { self.menu - square } else { 0.0 };
        let chip = request.min((available - buttons - self.space).max(0.0));
        let used = buttons + if chip > 0.0 { self.space + chip } else { 0.0 };
        let start = (width - used).max(0.0);
        CommandRow {
            start,
            ask: start + buttons - self.ask,
            chip,
            compact,
        }
    }
}

struct CommandRow {
    start: f32,
    ask: f32,
    chip: f32,
    compact: bool,
}

/// What the write chip says, owned: the maps edits reach (the package is
/// the write target's), or why nothing here can be changed.
#[derive(Clone, Debug, PartialEq)]
enum Writes {
    To(String),
    ReadOnly(String),
}

/// Where an edit goes. `access` is none until the tag's document is read
/// (the chip names the target meanwhile); `maps` is how many maps hold the
/// tag, none while the index is not ready.
fn writes(browsing: Option<&str>, access: Option<&Access>, scope: &Scope, maps: Option<usize>) -> Writes {
    if let Some(map) = browsing {
        return Writes::ReadOnly(format!(
            "Browsing {map}, read-only. Edit in a map, over the form, opens a map that can write it."
        ));
    }
    match access {
        Some(Access::Read(why)) | Some(Access::None(why)) => return Writes::ReadOnly((*why).to_owned()),
        None | Some(Access::Edit) => {}
    }
    Writes::To(match (scope, maps) {
        (Scope::Level(map), _) => format!("{map} only"),
        (Scope::Everywhere, Some(1)) => "1 map".to_owned(),
        (Scope::Everywhere, Some(n)) => format!("all {n} maps"),
        (Scope::Everywhere, None) => "every map".to_owned(),
    })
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

/// The two identity lines share one type mark. The destination can
/// occupy the right of the breadcrumb only when the whole path fits.
struct Header {
    paths: Vec<String>,
    path_left: f32,
    path_room: f32,
    destination_x: f32,
    commands: Commands,
    title_y: f32,
    actions_y: f32,
    destination_y: f32,
    height: f32,
}

impl Header {
    fn measure(ui: &Ui, key: &tags::repo::TagKey, width: f32) -> Self {
        Self::layout(
            width,
            theme::control_h(),
            Commands::measure(ui),
            &group_code(key),
            &key.path,
            |s| theme::caption_width(ui, s),
        )
    }

    fn layout(
        width: f32,
        row: f32,
        commands: Commands,
        group: &str,
        path: &str,
        measure: impl Fn(&str) -> f32,
    ) -> Self {
        let path_left = MARK + PAD + measure(group) + 2.0 * PAD;
        let fixed = path_left + row + PAD;
        let needed = fixed + measure(path);
        let inline = commands.share_title(width) && width - needed >= DEST_MIN + PAD;
        let path_room = (width - fixed).max(1.0);
        let mut paths = if needed <= width {
            vec![path.to_owned()]
        } else {
            wrap_path(path, path_room, measure)
        };
        // Keep the fields usable even with a deep path in a narrow dock.
        // The second read-only input scrolls to select the rest.
        if paths.len() > 2 {
            let rest = paths[1..].concat();
            paths.truncate(1);
            paths.push(rest);
        }
        let title_y = theme::STRIP_INSET_Y + paths.len() as f32 * row;
        let actions_y = title_y
            + if commands.share_title(width) {
                0.0
            } else {
                row
            };
        let destination_x = if inline { needed + PAD } else { 0.0 };
        let destination_y = if inline {
            theme::STRIP_INSET_Y
        } else {
            actions_y + row
        };
        let height = actions_y.max(destination_y) + row + theme::STRIP_INSET_Y;
        Self {
            paths,
            path_left,
            path_room,
            destination_x,
            commands,
            title_y,
            actions_y,
            destination_y,
            height,
        }
    }
}

/// The head's height in a Bench `width` points wide.
pub(super) fn height(ui: &Ui, link: &frame::Link, width: f32) -> f32 {
    let Address::Tag { key, .. } = &link.address else {
        return HEAD_ROW;
    };
    let inner = width - 2.0 * theme::space().window_padding[0];
    Header::measure(ui, key, inner).height + HEAD_ROW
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
        // The tag's own view comes to the front before anything reads it.
        self.tags.show_view(app, &Address::tag(key).to_string());
        let here = app.loaded_map().map(str::to_owned);
        let name = frame::display_name(&l.address, here.as_deref());
        let tag = ::workspace::edits::key_text(key);
        let width = ui.content_region_avail()[0];
        let [x0, y0] = ui.cursor_pos();
        let [sx, sy] = ui.cursor_screen_pos();
        let head = Header::measure(ui, key, width);
        let row = theme::control_h();
        let request = TagRequest::current(app);
        let commands = head.commands.place(width, request.chip_width(ui), row);
        let inset = theme::space().window_padding[0];
        let dl = ui.get_window_draw_list();
        dl.add_rect(
            [sx - inset, sy],
            [sx + width + inset, sy + head.height],
            theme::INPUT,
        )
        .filled(true)
        .build();
        let rule = sy + head.height - 0.5;
        dl.add_line([sx, rule], [sx + width, rule], theme::RULE)
            .build();
        drop(dl);

        // One mark spans the breadcrumb and document name. The group
        // code remains visible even when two types share the same mark.
        let (glyph, colour) = theme::type_glyph::tag(key.group);
        let group = group_code(key);
        let kind = crate::app::kinds::group_word(key.group).unwrap_or(&group);
        let top = y0 + theme::STRIP_INSET_Y;
        {
            let _icon = theme::icon_size(ui, MARK);
            let [w, h] = ui.calc_text_size(glyph);
            ui.set_cursor_pos([
                x0 + ((MARK - w) * 0.5).round(),
                y0 + ((theme::STRIP_INSET_Y + head.title_y + row - h) * 0.5).round(),
            ]);
            ui.text_colored(colour, glyph);
        }
        ui.set_item_tooltip(format!("{kind} ({group})"));
        let left = x0 + MARK + PAD;
        let title_end = if head.actions_y == head.title_y {
            commands.start - PAD
        } else {
            width
        };
        {
            let _title = ui.push_font(self.fonts.title);
            ui.set_cursor_pos([
                left,
                y0 + head.title_y + ((row - ui.text_line_height()) * 0.5).round(),
            ]);
            let shown = controls::fit_text(ui, &name, (x0 + title_end - left).max(0.0));
            let cut = shown != name;
            ui.text_colored(theme::TEXT, shown);
            // Whole on hover only when cut: a tooltip that repeats the
            // title just covers the lens tabs under it.
            if cut {
                ui.set_item_tooltip(&name);
            }
        }

        // The path stays selectable as stored, with no input box around
        // it. Copy takes the entire path even when it wraps.
        let mut copy = [0.0; 2];
        {
            let _font = ui.push_font(self.fonts.caption);
            let offset = ((row - ui.text_line_height()) * 0.5).round();
            ui.set_cursor_pos([left, top + offset]);
            ui.text_colored(theme::DIM, &group);
            ui.set_item_tooltip(format!("{kind} ({group})"));
            theme::chevron_on(
                &theme::paint(),
                [
                    sx + head.path_left - PAD,
                    sy + theme::STRIP_INSET_Y + row * 0.5,
                ],
                theme::Chevron::Right,
                4.0,
                theme::FAINT,
            );
            let _bare = ui.push_style_color(StyleColor::FrameBg, [0.0; 4]);
            let _ink = ui.push_style_color(StyleColor::Text, theme::DIM);
            let _border = ui.push_style_var(StyleVar::FrameBorderSize(0.0));
            let _pad = ui.push_style_var(StyleVar::FramePadding([0.0, offset]));
            for (i, path) in head.paths.iter().enumerate() {
                let mut path = path.clone();
                let y = top + i as f32 * row;
                let x = x0 + head.path_left;
                let field = ui.calc_text_size(&path)[0].min(head.path_room);
                ui.set_cursor_pos([x, y]);
                ui.set_next_item_width(field + 2.0);
                ui.input_text(format!("##tag-path-{i}"), &mut path)
                    .read_only(true)
                    .build();
                // The whole path on hover only where it wraps or is cut.
                if head.paths.len() > 1 || field < ui.calc_text_size(&path)[0] {
                    ui.set_item_tooltip(&key.path);
                }
                copy = [x + field + PAD, y];
            }
        }
        ui.set_cursor_pos(copy);
        if controls::tool(ui, icon::COPY, "tag-path-copy", false, false) {
            crate::ui::interact::set_system_text(ui, &key.path);
        }
        ui.set_item_tooltip("Copy the path");

        let action_y = y0 + head.actions_y;
        ui.set_cursor_pos([x0 + commands.start, action_y]);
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
            history_menu(ui, app, here.as_deref());
            if !forward {
                ui.same_line_with_spacing(0.0, NAV_GAP);
            }
        }
        let back = match (app.browsing().map(str::to_owned), &here) {
            (Some(map), _) => Some((format!("Open {map}"), Some(map))),
            (None, Some(map)) if app.session.is_open() => Some((format!("Back to {map}"), None)),
            _ => None,
        };
        let world = !repository(app) && (map_is_visible(app) || app.loaded_halo1().is_some());
        let mut beside = !home_parked(app);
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
        let mut open_scenario = false;
        let id = tag_api::find_tag(app.shown_tags(), &tag);
        let entry = id.and_then(|id| app.shown_tags().tag(id).cloned());
        let editable = entry.as_ref().is_some_and(|t| t.access == Access::Edit) && app.browsing().is_none();
        let scenario = key.group.0 == *b"scnr" && l.lens != "primary";
        ui.set_cursor_pos([
            x0 + commands.start + head.commands.nav + head.commands.space,
            action_y,
        ]);
        let menu = if commands.compact { "" } else { TAG_ACTIONS };
        if let Some(_menu) = controls::menu(ui, menu, "tag-head-more", "The tag's facts, where edits reach, export and World") {
            // The facts the sheet no longer spends a row on: the size and
            // the BSP, the developer facts on hover, and a shared map's note.
            if let Some(t) = &entry {
                let (words, dev) = sheet::facts(app, t);
                ui.text_disabled(&words);
                ui.set_item_tooltip(&dev);
                if let Some(note) = app.tag_shared_note(t.id) {
                    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + 280.0);
                    ui.text_wrapped(format!("Shared: {note}"));
                }
                ui.separator();
            }
            if editable {
                sheet::scope_items(ui, app, &mut self.tags, key, &l.scope);
                ui.separator();
            }
            if scenario {
                open_scenario = ui.selectable_config("Open scenario###tag-open-scenario").build();
            }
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
            if ui.selectable_config("New tag\u{2026}###tag-head-new").build() {
                // The one New tag flow, seeded from this link (C10): the
                // scope its edits write to, its type and its folder, not the
                // map loaded behind it.
                let scope = match &l.scope {
                    Scope::Level(map) => crate::app::assets::NewTagScope::Map(map.clone()),
                    Scope::Everywhere => crate::app::assets::NewTagScope::Repository,
                };
                let folder = key.path.rsplit_once('\\').map(|(folder, _)| format!("{folder}\\"));
                let context = crate::app::assets::NewTagContext { package: None, folder, group: Some(key.group) };
                crate::ui::new_tag::open_with(app, scope, context);
            }
            crate::ui::bring::strip(ui, app, &tag);
            if let Some(t) = &entry {
                ui.separator();
                sheet::tag_menu_items(ui, app, &mut self.tags, t, self.dialogs, actions);
            }
        }
        ui.set_cursor_pos([x0 + commands.ask, action_y]);
        request.draw(ui, commands.chip, actions);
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
        // A scenario's tag lenses lead back to the level, its World view.
        if open_scenario {
            if let Some(map) = app.browsing() {
                actions.push(Action::SelectMap(map.into()));
            } else if let Some(c) = app.frame.chain.cursor
                && let Some(link) = app.frame.chain.links.get_mut(c)
            {
                link.lens = "primary".into();
            }
        }

        self.tag_destination(ui, app, l, id, &head, [x0, y0], width);
        self.tag_view_row(ui, app, l, key, id, [x0, y0 + head.height], width);
        self.tags.drawn.top = sy;
        self.tags.drawn.bottom = sy + head.height + HEAD_ROW;
    }

    /// The destination: the page kit's write chip (the package and the
    /// maps edits reach, the unsaved count, or **Read only** with the
    /// reason as its tooltip), then how edits reach a game. At the right of
    /// the path row when it has [`DEST_MIN`], else on a row of its own;
    /// the chip cuts its target to fit and is never left out.
    #[allow(clippy::too_many_arguments)]
    fn tag_destination(
        &mut self,
        ui: &Ui,
        app: &mut App,
        l: &frame::Link,
        id: Option<map::TagId>,
        head: &Header,
        [x0, y0]: [f32; 2],
        width: f32,
    ) {
        let row = theme::control_h();
        let dest_x = x0 + head.destination_x;
        let y = y0 + head.destination_y;
        let maps = app
            .index()
            .ok()
            .and_then(|ix| ix.reach(&l.address))
            .map(|m| m.len());
        // The write target as the page kit names it ("Local scratch"), and
        // the last patch written there for this tag: shown apart from the
        // map's own changes, which a save to a package never clears.
        let target_id = app.write_target_name();
        let package = crate::app::patch_store::package_label(&target_id).to_owned();
        let patch = match &l.address {
            Address::Tag { key, .. } => app
                .edited_for(&::workspace::edits::key_text(key), &target_id)
                .patches
                .last()
                .map(|p| p.id.clone()),
            _ => None,
        };
        let (target, editable) = {
            let doc = app.shown_tags();
            let entry = id.and_then(|id| doc.tag(id));
            let target = writes(app.browsing(), entry.map(|t| &t.access), &l.scope, maps);
            (target, entry.is_some_and(|t| t.access == Access::Edit))
        };
        // The Changes account's count (`tags::changes`): the drawer's and the
        // lens's number too.
        let unsaved = match id {
            Some(id) if editable => sheet::changes::unsaved(app, &mut self.tags.changes, id),
            _ => 0,
        };
        let (chip, words) = match &target {
            Writes::To(scope) => (
                match patch.as_deref() {
                    Some(patch) if unsaved != controls::UNCOUNTED => {
                        controls::WriteChip::Patched { package: &package, scope: scope.as_str(), changes: unsaved, patch }
                    }
                    _ => controls::WriteChip::To { package: &package, scope: scope.as_str(), unsaved },
                },
                format!("{package} \u{b7} {scope}"),
            ),
            Writes::ReadOnly(why) => (controls::WriteChip::ReadOnly(why.as_str()), "Read only".to_owned()),
        };
        let room = (x0 + width - dest_x).max(0.0);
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
        let live_w = theme::menu_button_width(ui, label, false);
        let status = app.browsing().is_none() && id.is_some() && room >= live_w + PAD + CHIP_MIN;
        // **Save** stands after the chip of a tag edits reach: it writes the
        // tag's unsaved changes to the package the chip names.
        let save_w = theme::action_width(ui, SAVE, theme::ButtonKind::Secondary);
        let taken_live = if status { live_w + PAD } else { 0.0 };
        let save = matches!(target, Writes::To(_)) && id.is_some() && room >= save_w + PAD + CHIP_MIN + taken_live;
        let chip_room = (room - taken_live - if save { save_w + PAD } else { 0.0 }).max(1.0);
        let chip_w = controls::write_chip_width(ui, &chip).min(chip_room);
        let offset = if head.destination_x > 0.0 {
            (chip_room - chip_w).max(0.0)
        } else {
            0.0
        };
        ui.set_cursor_pos([dest_x + offset, y]);
        let [cx, cy] = ui.cursor_screen_pos();
        controls::write_chip(ui, &chip, chip_w);
        self.tags.drawn.chip = Some(([cx, cy, cx + chip_w, cy + row], words));
        if save {
            ui.set_cursor_pos([dest_x + offset + chip_w + PAD, y]);
            let none = unsaved == 0;
            let off = ui.begin_disabled_with_cond(none);
            let pressed = theme::ButtonKind::Secondary.draw(ui, format!("{SAVE}###tag-save"));
            off.end();
            ui.set_item_tooltip(if none { "No unsaved changes" } else { "Save this tag's changes to the package (Cmd+S)" });
            if pressed {
                app.dispatch(Action::Save);
            }
        }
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
    }

    /// The view row under the head's rule: the view switch at the left
    /// (the lenses, a group's own editors standing in for its Fields lens),
    /// and, while the form shows, its one search and **Filter** at the
    /// right, then the fold of the preview and Links on a wide sheet. With
    /// too little room for the search the sheet draws it above the rows.
    #[allow(clippy::too_many_arguments)]
    fn tag_view_row(
        &mut self,
        ui: &Ui,
        app: &mut App,
        l: &frame::Link,
        key: &tags::repo::TagKey,
        id: Option<map::TagId>,
        [x0, y0]: [f32; 2],
        width: f32,
    ) {
        let row = theme::control_h();
        let y = y0 + ((HEAD_ROW - row) * 0.5).round();
        let gap = ui.clone_style().item_spacing()[0];
        let form = form_lens(&l.address, &l.lens);
        let st = &mut self.tags;
        st.panel.follow(app);
        let shown_tab = rich::tab(key.group, &st.panel.settings.tab);
        let views = views(&l.address, key.group);
        let labels: Vec<&str> = views.iter().map(|v| v.label.as_str()).collect();
        let on = views
            .iter()
            .position(|v| v.lens == l.lens && v.tab.is_none_or(|t| t == shown_tab))
            .unwrap_or(0);
        // A narrow page has no aside: its parts are buttons with counts that
        // open the drawer (`tags::drawer`).
        let drawer = (form && width < sheet::WIDE && id.is_some()).then(|| sheet::drawer::counts(app, st, &Address::tag(key), id));
        let aside_w = match &drawer {
            Some(labels) => sheet::drawer::width(ui, labels) + gap,
            None if form && width >= sheet::WIDE => row + gap,
            None => 0.0,
        };
        let filter_w = controls::menu_width(ui, &sheet::filter_label(&st.panel.settings));
        let owned: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
        let tabs_w = if labels.len() < 2 { 0.0 } else { controls::segmented_width(ui, &owned) };
        let picker_w = if labels.len() < 2 { 0.0 } else { theme::menu_button_width(ui, labels[on], false) };
        let search = form
            && id.is_some()
            && width - aside_w - tabs_w.min(picker_w) - gap >= SEARCH.0 + filter_w;
        let views_room = if search {
            width - aside_w - SEARCH.0 - filter_w - gap
        } else {
            width - aside_w
        };
        let views_w = if tabs_w <= views_room { tabs_w } else { picker_w.min(views_room) };
        ui.set_cursor_pos([x0, y]);
        if let Some(i) = view_switch(ui, &labels, on, views_room) {
            let v = &views[i];
            if let Some(tab) = v.tab {
                let mut settings = st.panel.settings.clone();
                settings.tab = tab.to_owned();
                st.panel.set_settings(settings);
            }
            if let Some(c) = app.frame.chain.cursor
                && let Some(link) = app.frame.chain.links.get_mut(c)
            {
                link.lens = v.lens.to_owned();
            }
        }
        if search && let Some(id) = id {
            // Cmd+F and the Edit menu reach the form's search here too.
            crate::ui::interact::panel(ui, crate::ui::interact::Panel::Fields);
            let room = width - aside_w - views_w - gap;
            let search_w = room.min(SEARCH.1 + filter_w);
            ui.set_cursor_pos([x0 + width - aside_w - search_w, y]);
            sheet::search_row(ui, st, id, search_w);
        }
        st.panel.store(app);
        st.in_head = search;
        if let Some(labels) = &drawer {
            ui.set_cursor_pos([x0 + width - aside_w + gap, y]);
            sheet::drawer::buttons(ui, app, labels);
        } else if aside_w > 0.0 {
            ui.set_cursor_pos([x0 + width - row, y]);
            let hidden = &mut app.frame.widths.links_hidden;
            let (id, tip, dir) = if *hidden {
                ("tag-aside-show", "Show the preview and Links", theme::Chevron::Left)
            } else {
                ("tag-aside-hide", "Fold the preview and Links away", theme::Chevron::Right)
            };
            if theme::chevron_button(ui, id, tip, dir) {
                *hidden = !*hidden;
            }
        }
    }
}

/// The chain's links as a menu on Back and Forward (a right-click): the
/// last [`frame::Chain::CAP`] places this page was at, newest first, each
/// as its tag and lens (`battle_rifle › Model`); a pick goes there.
fn history_menu(ui: &Ui, app: &mut App, here: Option<&str>) {
    let Some(_menu) = ui.begin_popup_context_item() else { return };
    let chain = &app.frame.chain;
    let mut go = None;
    for (i, link) in chain.links.iter().enumerate().rev() {
        let name = crate::app::crumbs::own_name(link, here)
            .map_or_else(|| frame::display_name(&link.address, here), str::to_owned);
        let lens = lenses(&link.address)
            .into_iter()
            .find(|(id, _)| *id == link.lens)
            .map(|(_, label)| label);
        let text = match lens {
            Some(lens) => format!("{name} \u{203a} {lens}"),
            None => name,
        };
        if ui.selectable_config(format!("{text}###tag-history-{i}")).selected(chain.cursor == Some(i)).build() {
            go = Some(i);
        }
    }
    if chain.links.is_empty() {
        ui.text_disabled("Nothing visited yet");
    }
    if let Some(i) = go {
        app.frame.chain.restore(Some(i));
    }
}

/// Whether `lens` of `a` shows the tag's field form (`tags::fields`): a
/// Fields lens, or a primary lens that has no editor of its own.
fn form_lens(a: &Address, lens: &str) -> bool {
    matches!(a, Address::Tag { .. }) && (lens == "fields" || (lens == "primary" && !own_primary(a)))
}

/// One choice of the view switch: a lens, and the group's tag view when
/// the lens is the form and the group has views of its own.
struct View {
    lens: &'static str,
    tab: Option<&'static str>,
    label: String,
}

/// The view switch's choices: the lenses in order, the form's lens taking
/// one choice per tab of a group with tag views (`fields::rich`): the
/// form under the lens's own name, each view as its editor (a shader's
/// is its **Program**), so no word repeats.
fn views(a: &Address, group: map::FourCC) -> Vec<View> {
    let tabs = rich::tabs(group);
    let mut out = Vec::new();
    for (lens, label) in lenses(a) {
        if tabs.len() < 2 || !form_lens(a, lens) {
            out.push(View { lens, tab: None, label: label.to_owned() });
            continue;
        }
        for t in &tabs {
            let label = match t.id {
                rich::FIELDS_TAB => label.to_owned(),
                _ if t.label == "Shader" => "Program".to_owned(),
                _ => format!("{} editor", t.label),
            };
            out.push(View { lens, tab: Some(t.id), label });
        }
    }
    out
}

/// The view switch in `room`: segmented while every choice fits, else one
/// picker naming the choice on. The index picked.
fn view_switch(ui: &Ui, labels: &[&str], on: usize, room: f32) -> Option<usize> {
    if labels.len() < 2 {
        return None;
    }
    let owned: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
    if controls::segmented_width(ui, &owned) <= room {
        return controls::segmented(ui, labels, "lens", on);
    }
    let current = controls::fit_text(ui, labels[on], (room - 34.0).max(0.0));
    let _picker = controls::menu(ui, &current, "lens", "View")?;
    labels.iter().enumerate().find_map(|(i, label)| {
        ui.selectable_config(label).selected(i == on).build().then_some(i)
    })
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

    fn layout(width: f32, path: &str) -> Header {
        let commands = Commands {
            nav: 54.0,
            menu: 92.0,
            ask: 99.0,
            space: 6.0,
        };
        Header::layout(width, 26.0, commands, "bitm", path, |s| {
            s.chars().count() as f32 * 6.0
        })
    }

    #[test]
    fn identity_shares_two_lines_and_keeps_the_existing_wide_height() {
        let wide = layout(860.0, r"objects\test\material");
        assert!(wide.destination_x > wide.path_left);
        assert_eq!(wide.destination_y, theme::STRIP_INSET_Y);
        assert_eq!(wide.actions_y, wide.title_y);
        assert_eq!(wide.height, HEAD_ROW + 26.0);
        let narrow = layout(400.0, r"objects\test\material");
        assert_eq!(narrow.destination_x, 0.0);
        assert_eq!(narrow.actions_y, narrow.title_y + 26.0);
        assert_eq!(narrow.destination_y, narrow.actions_y + 26.0);
        assert_eq!(
            narrow.height,
            narrow.destination_y + 26.0 + theme::STRIP_INSET_Y
        );
    }

    #[test]
    fn narrow_breadcrumb_keeps_the_entire_path_in_at_most_two_fields() {
        let path = r"objects\test\materials\detail\surfaces\metal\matte\worn\test_detail";
        let head = layout(240.0, path);
        assert_eq!(head.paths.len(), 2);
        assert_eq!(head.paths.concat(), path);
        assert!(head.path_left + head.path_room + PAD + 26.0 <= 240.0);
        assert_eq!(head.title_y, theme::STRIP_INSET_Y + 52.0);
    }

    #[test]
    fn idle_and_busy_commands_fit_their_row_without_covering_the_title() {
        for w in 200..=1200 {
            let width = w as f32;
            let head = layout(width, "test");
            for request in [0.0, 71.0, 350.0] {
                let row = head.commands.place(width, request, 26.0);
                let right = row.ask
                    + head.commands.ask
                    + if row.chip > 0.0 {
                        row.chip + head.commands.space
                    } else {
                        0.0
                    };
                assert_eq!(right, width);
                assert!(row.chip <= request);
                if head.title_y == head.actions_y {
                    assert!(row.start >= MIN_TITLE);
                    assert!(!row.compact);
                }
            }
        }
    }

    #[test]
    fn the_write_chip_tells_this_map_from_every_map_and_read_only() {
        let level = Scope::Level("outskirts".into());
        let access = Access::Edit;
        let edit = Some(&access);
        assert_eq!(writes(None, edit, &level, Some(3)), Writes::To("outskirts only".into()));
        assert_eq!(writes(None, edit, &Scope::Everywhere, Some(3)), Writes::To("all 3 maps".into()));
        assert_eq!(writes(None, edit, &Scope::Everywhere, Some(1)), Writes::To("1 map".into()));
        assert_eq!(writes(None, edit, &Scope::Everywhere, None), Writes::To("every map".into()));
        // Before the document is read, the chip still names the target.
        assert_eq!(writes(None, None, &level, None), Writes::To("outskirts only".into()));
        // Read-only says why, whole, never cut to a first clause.
        let why = "Shipped tags are read-only (the disc's). Copy it to a package to change it.";
        let read = Access::Read(why);
        assert_eq!(writes(None, Some(&read), &level, Some(3)), Writes::ReadOnly(why.into()));
        let Writes::ReadOnly(browse) = writes(Some("lockout"), edit, &level, None) else {
            panic!("a browsed map's tag is read-only");
        };
        assert!(browse.contains("lockout"), "{browse}");
    }

    #[test]
    fn a_group_with_tag_views_shows_them_in_the_view_switch() {
        let shader = tags::repo::TagKey::new(crate::app::shader::SHAD, r"shaders\test");
        let a = Address::tag(&shader);
        let words: Vec<String> = views(&a, shader.group).into_iter().map(|v| v.label).collect();
        assert_eq!(words[..2], ["Fields", "Program"], "{words:?}");
        assert!(words.contains(&"Bytes".to_owned()));
        // A weapon has the Model view: its editor follows the form.
        let weap = tags::repo::TagKey::new(map::FourCC(*b"weap"), r"objects\test\blaster");
        let a = Address::tag(&weap);
        let shown: Vec<String> = views(&a, weap.group).into_iter().map(|v| v.label).collect();
        assert_eq!(shown, ["Fields", "Model editor", "VR poses", "Bytes", "Live", "Patches"]);
        // A group with no views: the lenses as they are.
        let proj = tags::repo::TagKey::new(map::FourCC(*b"proj"), r"objects\test\bolt");
        let a = Address::tag(&proj);
        let lenses: Vec<&str> = lenses(&a).into_iter().map(|(_, label)| label).collect();
        let shown: Vec<String> = views(&a, proj.group).into_iter().map(|v| v.label).collect();
        assert_eq!(shown, lenses);
        assert!(form_lens(&a, "primary"));
        assert!(!form_lens(&a, "bytes"));
    }
}
