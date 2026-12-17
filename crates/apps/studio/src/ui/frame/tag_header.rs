//! A tag's head on the Bench, band A of the tag document
//! (docs/apps/studio/design-standards.md, "The tag document grid";
//! docs/apps/studio/tag-editing.md, "The tag sheet"), the same on every tab:
//! at the left the kind tile, the title, the kind chip, the scope chip
//! (where edits go, its menu sets it) and the unsaved count, the path as
//! crumbs under them with Copy; at the right, laid out from the right
//! edge leftwards, **Save**, **Tag actions**, **Ask Agent**, a divider and
//! Back and Forward, all on the title line's centre. How edits reach a
//! game is the Live tab's and the status bar's, not the head's.
use super::*;
use crate::app::frame::Scope;
use crate::app::live::Target;
use crate::app::tag_api;
use crate::app::tag_doc::Access;
use crate::theme::icon;
use crate::ui::console::TagRequest;
use crate::ui::tags as sheet;
use crate::ui::tags::grid::{EDGE, GAP, HEAD_H, HEAD_ROW2_H, HEAD_TWO_ROWS_UNDER};
use crate::ui::tags::keys;

/// The kind tile: its side, its top, its corner and its glyph's size.
const TILE: f32 = 32.0;
const TILE_TOP: f32 = 12.0;
const TILE_R: f32 = 8.0;
const TILE_GLYPH: f32 = 18.0;
/// The title line's top and height, and the path line's.
const TITLE_TOP: f32 = 8.0;
const TITLE_H: f32 = 26.0;
const PATH_TOP: f32 = TITLE_TOP + TITLE_H;
const PATH_H: f32 = 18.0;
/// The least of the title kept before the chips give way.
const MIN_TITLE: f32 = 112.0;
/// A chip's height, its corner and its inner padding.
const CHIP_H: f32 = 22.0;
const CHIP_R: f32 = 11.0;
const CHIP_PAD: f32 = 8.0;
/// A chip's dot and the gap after it; a chip's chevron and the gap before it.
const DOT: f32 = 6.0;
const DOT_GAP: f32 = theme::TIGHT;
const CHEVRON: f32 = 8.0;
/// The least the scope chip is cut to: it never drops.
const MIN_SCOPE: f32 = 72.0;
/// The commands: their height, Save's fixed width, the nav pair's buttons
/// and the gap between them, and the divider's height.
const COMMAND_H: f32 = 26.0;
const SAVE_W: f32 = 64.0;
const NAV: f32 = 26.0;
const NAV_GAP: f32 = theme::TIGHT;
const DIVIDER_H: f32 = 16.0;
/// Copy path's button side, and the gap before it.
const COPY: f32 = 18.0;
const COPY_GAP: f32 = 4.0;
/// Under these document widths the head gives way: the Ask and Tag
/// actions buttons go icon-only, then the path drops its middle crumbs and
/// the kind chip drops; under [`HEAD_TWO_ROWS_UNDER`] the commands take a
/// second row. The folded aside's rail took 12 pt more from the document
/// when every rail became one ([`theme::RAIL_W`], 28 pt before), so each
/// breakpoint moved with it: the head gives way where it used to.
const RAIL_GROWTH: f32 = theme::RAIL_W - 28.0;
const ICONS_UNDER: f32 = 900.0 + RAIL_GROWTH;
const SHORT_UNDER: f32 = 720.0 + RAIL_GROWTH;
const TAG_ACTIONS: &str = "Tag actions";
const SAVE: &str = "Save";
/// The scope chip's menu's ID (`controls::popup_anchor`).
const SCOPE_MENU: &str = "##tag-scope-menu";

/// What the scope chip says, owned: the maps edits reach (the package is
/// the write target's), or why nothing here can be changed.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Writes {
    To(String),
    ReadOnly(String),
}

/// Where an edit goes. `access` is none until the tag's document is read
/// (the chip names the target meanwhile); `maps` is how many maps hold the
/// tag, none while the index is not ready.
pub(super) fn writes(access: Option<&Access>, scope: &Scope, maps: Option<usize>) -> Writes {
    match access {
        Some(Access::Read(why)) | Some(Access::None(why)) => return Writes::ReadOnly((*why).to_owned()),
        None | Some(Access::Edit) => {}
    }
    Writes::To(reach_words(scope, maps))
}

/// The reach as the scope chip and its menu say it: `<map> only`, `every
/// map (n)`.
pub(super) fn reach_words(scope: &Scope, maps: Option<usize>) -> String {
    match (scope, maps) {
        (Scope::Level(map), _) => format!("{map} only"),
        (Scope::Everywhere, Some(n)) => format!("every map ({n})"),
        (Scope::Everywhere, None) => "every map".to_owned(),
    }
}

/// Keep the reach whole while there is room for it, giving up the package first.
fn fit_package_scope(ui: &Ui, package: &str, reach: &str, room: f32) -> String {
    let prefix = "Package: ";
    let separator = " · ";
    let whole = format!("{prefix}{package}{separator}{reach}");
    // The whole words are measured as they will be drawn. Measured piece by
    // piece they round to a point more, and a name that fit was cut.
    if theme::caption_width(ui, &whole) <= room {
        return whole;
    }
    let package_room = room - theme::caption_width(ui, &format!("{prefix}{separator}{reach}"));
    if package_room < theme::caption_width(ui, theme::ELLIPSIS) && theme::caption_width(ui, package) > package_room {
        return theme::caption_fit_middle(ui, reach, room);
    }
    let package = theme::caption_fit_middle(ui, package, package_room);
    format!("{prefix}{package}{separator}{reach}")
}

/// The scope chip as `tag.view` says it, for tag `id`: the package edits
/// are saved into (`package` its id, `label` its name), the maps they reach
/// (`reach` the chip's words, `maps` how many hold the tag, null while the
/// index is not ready), and `read_only` the reason nothing here can be
/// changed (null when it can).
pub(crate) fn scope_json(app: &mut App, id: map::TagId) -> serde_json::Value {
    let Some(a) = app.tag_address(id) else { return serde_json::Value::Null };
    let maps = app.index().ok().and_then(|ix| ix.reach(&a)).map(|m| m.len());
    let package = app.write_target_name();
    let label = app.package_name(&package);
    let Address::Tag { key, .. } = &a else { return serde_json::Value::Null };
    let front = app
        .frame
        .chain
        .current()
        .filter(|l| matches!(&l.address, Address::Tag { key: k, .. } if k == key))
        .map(|l| l.scope.clone());
    let scope = front.unwrap_or_else(|| app.loaded_map().map_or(Scope::Everywhere, |m| Scope::Level(m.to_owned())));
    let scope = app.browsing().map_or(scope, |m| Scope::Level(m.to_owned()));
    let access = app.shown_tags().tag(id).map(|t| t.access.clone());
    let reach = reach_words(&scope, maps);
    let read_only = match writes(access.as_ref(), &scope, maps) {
        Writes::To(_) => None,
        Writes::ReadOnly(why) => Some(why),
    };
    serde_json::json!({"package": package, "label": label, "reach": reach, "maps": maps, "read_only": read_only})
}

/// The game a tag of the open map is for, as the kind chip's badge and
/// the status bar say it; none for Halo 2's own.
pub(crate) fn foreign_game(app: &App) -> Option<&'static str> {
    app.loaded_halo1().map(|_| "Halo 1")
}

fn group_code(key: &tags::repo::TagKey) -> String {
    tags::defs::fourcc_text(key.group)
}

/// The widths the head's parts take, measured in their fonts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Widths {
    title: f32,
    kind: f32,
    /// The scope chip whole (or the read-only chip in its place).
    scope: f32,
    /// The unsaved chip whole and as its dot and number; 0 when clean.
    unsaved: f32,
    unsaved_short: f32,
    path: f32,
    actions: f32,
    actions_icon: f32,
    ask: f32,
    ask_icon: f32,
    /// A waiting request's chip after Ask Agent, 0 for none.
    ask_chip: f32,
}

/// A part's left and width, from the document's left edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Span {
    x: f32,
    w: f32,
}

impl Span {
    fn end(self) -> f32 {
        self.x + self.w
    }
}

/// Where the head's parts go in a document `width` wide: every x from the
/// window's left edge, every top from the head's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    height: f32,
    /// The commands' top: on the title line, or the second row's.
    commands_top: f32,
    title: Span,
    kind: Option<Span>,
    scope: Span,
    unsaved: Option<Span>,
    unsaved_short: bool,
    path: Span,
    /// The path drops its middle crumbs whatever its room.
    short_path: bool,
    copy: Span,
    save: Span,
    actions: Span,
    ask: Span,
    icons: bool,
    divider: f32,
    back: Span,
    forward: Span,
}

impl Layout {
    fn new(width: f32, w: &Widths) -> Self {
        let two_rows = width < HEAD_TWO_ROWS_UNDER;
        let icons = width < ICONS_UNDER;
        let short = width < SHORT_UNDER;
        // The commands, from the right edge leftwards.
        let mut x = width - EDGE;
        let mut take = |w: f32, gap: f32| {
            let s = Span { x: x - w, w };
            x = s.x - gap;
            s
        };
        let save = take(SAVE_W, GAP);
        let actions = take(if icons { w.actions_icon } else { w.actions }, GAP);
        let ask_w = if icons { w.ask_icon } else { w.ask } + if w.ask_chip > 0.0 { GAP + w.ask_chip } else { 0.0 };
        let ask = take(ask_w, GAP);
        let divider = take(1.0, GAP).x;
        let forward = take(NAV, NAV_GAP);
        let back = take(NAV, 0.0);
        let identity_end = if two_rows { width - EDGE } else { back.x - 2.0 * GAP };

        // The identity, from the left edge rightwards.
        let text_x = EDGE + TILE + GAP;
        let room = (identity_end - text_x).max(0.0);
        let chips = |kind: bool, short: bool, scope: f32| {
            let mut sum = GAP + scope;
            if kind {
                sum += GAP + w.kind;
            }
            if w.unsaved > 0.0 {
                sum += GAP + if short { w.unsaved_short } else { w.unsaved };
            }
            sum
        };
        let mut kind_on = !short;
        let mut unsaved_short = false;
        if w.title + chips(kind_on, false, w.scope) > room {
            unsaved_short = true;
        }
        if w.title + chips(kind_on, true, w.scope) > room {
            kind_on = false;
        }
        let title_w = w.title.min((room - chips(kind_on, unsaved_short, w.scope)).max(MIN_TITLE.min(w.title)));
        // The scope chip never drops: past the title's least it is cut.
        let scope_w = w.scope.min((room - title_w - chips(kind_on, unsaved_short, 0.0)).max(MIN_SCOPE));
        let title = Span { x: text_x, w: title_w };
        let mut at = title.end() + GAP;
        let kind = kind_on.then(|| {
            let s = Span { x: at, w: w.kind };
            at = s.end() + GAP;
            s
        });
        let scope = Span { x: at, w: scope_w };
        at = scope.end() + GAP;
        let unsaved = (w.unsaved > 0.0).then(|| Span { x: at, w: if unsaved_short { w.unsaved_short } else { w.unsaved } });
        let path_room = (identity_end - text_x - COPY_GAP - COPY).max(0.0);
        let path = Span { x: text_x, w: w.path.min(path_room) };
        let copy = Span { x: path.end() + COPY_GAP, w: COPY };
        Self {
            height: HEAD_H + if two_rows { HEAD_ROW2_H } else { 0.0 },
            commands_top: if two_rows { HEAD_H + ((HEAD_ROW2_H - COMMAND_H) * 0.5).round() } else { TITLE_TOP },
            title,
            kind,
            scope,
            unsaved,
            unsaved_short,
            path,
            short_path: short,
            copy,
            save,
            actions,
            ask,
            icons,
            divider,
            back,
            forward,
        }
    }

    /// The identity's parts on the title line, left to right.
    #[cfg(test)]
    fn identity(&self) -> Vec<Span> {
        let mut out = vec![self.title];
        out.extend(self.kind);
        out.push(self.scope);
        out.extend(self.unsaved);
        out
    }

    /// The commands, left to right.
    #[cfg(test)]
    fn commands(&self) -> [Span; 5] {
        [self.back, self.forward, self.ask, self.actions, self.save]
    }
}

/// The head's height in a Bench `width` points wide.
pub(super) fn height(link: &frame::Link, width: f32) -> f32 {
    match &link.address {
        Address::Tag { .. } => HEAD_H + if width < HEAD_TWO_ROWS_UNDER { HEAD_ROW2_H } else { 0.0 },
        _ => HEAD_ROW,
    }
}

/// How edits reach a game, in a word and a sentence: the status bar's and
/// the Live tab's. A connected game can still have edits that need the
/// next spawn, a rebuild, or the owner's intervention.
pub(crate) fn delivery(target: Target, issue: Option<crate::play::issues::Kind>) -> (&'static str, &'static str) {
    use crate::play::issues::Kind;
    match (target, issue) {
        (_, Some(Kind::Mismatch | Kind::Refused)) => ("Blocked", "The game refused an edit. See Game sync for details."),
        (_, Some(Kind::Reload)) => ("Reload needed", "The game needs a map reload to apply this edit."),
        (Target::Off, _) => ("Draft", "Local preview only. Open the same map in the game to see live edits."),
        (Target::Attached { edit: false }, _) => ("View only", "Sending edits to the attached game is off."),
        (_, Some(Kind::Waiting)) => ("Pending", "An edit is waiting for the game."),
        _ => ("Live edits", "Sending supported edits as you work. Some fields take effect at the next use or spawn."),
    }
}

/// The game issue of tag `id` that matters most: a refusal over a reload
/// over a wait.
pub(crate) fn issue_of(app: &App, id: map::TagId) -> Option<crate::play::issues::Kind> {
    let link = app.pairing.link.as_ref()?;
    link.issues
        .iter()
        .filter(|r| r.target["tag"].as_u64() == Some(u64::from(id.0)))
        .max_by_key(|r| match r.kind {
            crate::play::issues::Kind::Waiting => 0,
            crate::play::issues::Kind::Reload => 1,
            _ => 2,
        })
        .map(|r| r.kind)
}

/// The scope chip's dot: the tag as its file, unsaved changes, or saved
/// into the package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dot {
    Clean,
    Unsaved,
    Saved,
}

/// One chip of the head: a rounded fill, a dot or a glyph, the words, a
/// chevron when it opens a menu.
struct Chip<'a> {
    fill: [f32; 4],
    edge: Option<[f32; 4]>,
    dot: Option<Dot>,
    glyph: Option<&'a str>,
    text: &'a str,
    chevron: bool,
}

impl Chip<'_> {
    fn decoration_width(&self, ui: &Ui) -> f32 {
        let mut w = 2.0 * CHIP_PAD;
        if self.dot.is_some() {
            w += DOT + DOT_GAP;
        }
        if let Some(g) = self.glyph {
            w += ui.calc_text_size(g)[0] + DOT_GAP;
        }
        if self.chevron {
            w += DOT_GAP + CHEVRON;
        }
        w
    }

    /// The chip's width with its words whole.
    fn width(&self, ui: &Ui) -> f32 {
        (self.decoration_width(ui) + theme::caption_width(ui, self.text)).ceil()
    }

    /// Draw it `w` wide at screen `at` (its top-left) under `id`; its words
    /// cut in the middle to fit. Whether it was clicked.
    fn draw(&self, ui: &Ui, id: &str, at: [f32; 2], w: f32) -> bool {
        ui.set_cursor_screen_pos(at);
        let clicked = ui.invisible_button(id, [w.max(1.0), CHIP_H]);
        let hot = ui.is_item_hovered();
        let dl = theme::paint();
        let [x, y] = at;
        let fill = if hot && self.chevron { theme::CONTROL_HOVER } else { self.fill };
        dl.add_rect([x, y], [x + w, y + CHIP_H], fill).rounding(theme::pill_r(CHIP_R, CHIP_H)).filled(true).build();
        if let Some(edge) = self.edge {
            dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + CHIP_H - 0.5], edge).rounding(theme::pill_r(CHIP_R, CHIP_H)).build();
        }
        let mid = y + CHIP_H * 0.5;
        let mut tx = x + CHIP_PAD;
        if let Some(dot) = self.dot {
            let c = [tx + DOT * 0.5, mid];
            match dot {
                Dot::Clean => dl.add_circle(c, DOT * 0.5 - 0.5, theme::FAINT).build(),
                Dot::Unsaved => dl.add_circle(c, DOT * 0.5, theme::WARN).filled(true).build(),
                Dot::Saved => dl.add_circle(c, DOT * 0.5, theme::OK).filled(true).build(),
            }
            tx += DOT + DOT_GAP;
        }
        if let Some(g) = self.glyph {
            let size = ui.calc_text_size(g);
            dl.add_text([tx, (mid - size[1] * 0.5).round()], theme::TEXT, g);
            tx += size[0] + DOT_GAP;
        }
        let end = x + w - CHIP_PAD - if self.chevron { DOT_GAP + CHEVRON } else { 0.0 };
        // Measured in the font it is drawn in, as `width` measured it.
        let shown = theme::caption_fit_middle(ui, self.text, (end - tx).max(0.0) + 0.5);
        theme::caption_text(ui, &dl, [tx, (mid - theme::CAPTION_SIZE * 0.5).round() - 1.0], theme::TEXT, &shown);
        if self.chevron {
            theme::chevron_on(&dl, [x + w - CHIP_PAD - CHEVRON * 0.5, mid], theme::Chevron::Down, 3.5, theme::DIM);
        }
        clicked
    }
}

/// The soft fill of a kind's ink: the tile's and the kind chip's.
fn soft(ink: [f32; 4]) -> [f32; 4] {
    let t = 0.2;
    let [r, g, b, _] = theme::FRONT_PANE;
    [r + (ink[0] - r) * t, g + (ink[1] - g) * t, b + (ink[2] - b) * t, 1.0]
}

/// The folders and name of `path` as crumbs, cut to `room` (at `measure`'s
/// widths, the separators' included): whole while they fit, else the
/// middle crumbs give way to `…` from the inside out, keeping the first
/// and the last two. `short` keeps only those.
fn crumbs(path: &str, room: f32, short: bool, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
    let sep = measure(CRUMB_SEP);
    let width = |list: &[String]| list.iter().map(|s| measure(s)).sum::<f32>() + sep * list.len().saturating_sub(1) as f32;
    let whole: Vec<String> = parts.iter().map(|p| (*p).to_owned()).collect();
    if parts.len() <= 3 || (!short && width(&whole) <= room) {
        return whole;
    }
    // Keep `head` crumbs from the start and the last two.
    let mut head = if short { 1 } else { parts.len() - 3 };
    loop {
        let mut list: Vec<String> = parts[..head].iter().map(|p| (*p).to_owned()).collect();
        list.push(theme::ELLIPSIS.to_owned());
        list.extend(parts[parts.len() - 2..].iter().map(|p| (*p).to_owned()));
        if head <= 1 || width(&list) <= room {
            return list;
        }
        head -= 1;
    }
}

/// Between two crumbs of the path line.
const CRUMB_SEP: &str = " \u{203a} ";

impl Studio {
    pub(super) fn tag_head_rows(&mut self, ui: &Ui, app: &mut App, l: &frame::Link, actions: &mut Vec<Action>) {
        let Address::Tag { key, .. } = &l.address else {
            return;
        };
        // The tag's own view comes to the front before anything reads it.
        self.tags.show_view(app, &Address::tag(key).to_string());
        let here = app.loaded_map().map(str::to_owned);
        let name = frame::display_name(&l.address, here.as_deref());
        let tag = ::workspace::edits::key_text(key);
        let [sx, sy] = ui.window_pos();
        let width = ui.window_size()[0];
        let id = tag_api::find_tag(app.shown_tags(), &tag);
        let entry = id.and_then(|id| app.shown_tags().tag(id).cloned());

        // Where edits go, and what is unsaved.
        let maps = app.index().ok().and_then(|ix| ix.reach(&l.address)).map(|m| m.len());
        let package_id = app.write_target_name();
        let package = app.package_name(&package_id);
        // A browsed map's edit is saved over that map alone.
        let scope = app.browsing().map_or_else(|| l.scope.clone(), |m| Scope::Level(m.to_owned()));
        let target = writes(entry.as_ref().map(|t| &t.access), &scope, maps);
        let editable = entry.as_ref().is_some_and(|t| t.access == Access::Edit);
        let unsaved = match id {
            Some(id) if editable => sheet::changes::unsaved(app, &mut self.tags.changes, id),
            _ => 0,
        };
        let unsaved = if unsaved == controls::UNCOUNTED { 0 } else { unsaved };
        let saved = app.edited_for(&tag, &package_id).patches.last().is_some();
        let dot = match (unsaved, saved) {
            (n, _) if n > 0 => Dot::Unsaved,
            (_, true) => Dot::Saved,
            _ => Dot::Clean,
        };

        // The parts, measured.
        let (glyph, ink) = theme::type_glyph::tag(key.group);
        let group = group_code(key);
        let kind_word = crate::app::kinds::group_word(key.group).unwrap_or(&group).to_owned();
        let kind_text = match foreign_game(app) {
            Some(game) => format!("{group} \u{b7} {game}"),
            None => group.clone(),
        };
        let kind_chip = Chip { fill: soft(ink), edge: None, dot: None, glyph: None, text: &kind_text, chevron: false };
        let reach = match (&target, &scope) {
            (Writes::To(reach), Scope::Level(map)) => app.halo2_card(map)
                .map_or_else(|| reach.clone(), |card| format!("{} only", card.name)),
            (Writes::To(reach), Scope::Everywhere) => reach.clone(),
            (Writes::ReadOnly(_), _) => String::new(),
        };
        let scope_text = match &target {
            Writes::To(_) => format!("Package: {package} · {reach}"),
            Writes::ReadOnly(_) => "Read only".to_owned(),
        };
        let scope_chip = match &target {
            Writes::To(_) => Chip { fill: theme::CONTROL, edge: Some(theme::LINE_STRONG), dot: Some(dot), glyph: None, text: &scope_text, chevron: true },
            Writes::ReadOnly(_) => Chip { fill: theme::INFO_SOFT, edge: None, dot: None, glyph: Some(icon::EYE), text: &scope_text, chevron: false },
        };
        let unsaved_text = format!("{unsaved} unsaved");
        let unsaved_short_text = unsaved.to_string();
        let unsaved_chip = |short: bool| Chip {
            fill: theme::WARN_SOFT,
            edge: None,
            dot: Some(Dot::Unsaved),
            glyph: None,
            text: if short { unsaved_short_text.as_str() } else { unsaved_text.as_str() },
            chevron: false,
        };
        let title_w = {
            let _title = ui.push_font(self.fonts.title);
            ui.calc_text_size(&name)[0]
        };
        let path_w = {
            let _font = ui.push_font(self.fonts.caption);
            ui.calc_text_size(key.path.replace('\\', CRUMB_SEP))[0]
        };
        let request = TagRequest::current(app);
        let widths = Widths {
            title: title_w.ceil(),
            kind: kind_chip.width(ui),
            scope: scope_chip.width(ui),
            unsaved: if unsaved > 0 { unsaved_chip(false).width(ui) } else { 0.0 },
            unsaved_short: if unsaved > 0 { unsaved_chip(true).width(ui) } else { 0.0 },
            path: path_w.ceil(),
            actions: theme::menu_button_width(ui, TAG_ACTIONS, false),
            actions_icon: theme::menu_button_width(ui, "", false),
            ask: TagRequest::width_as(ui, false),
            ask_icon: TagRequest::width_as(ui, true),
            ask_chip: request.chip_width(ui),
        };
        let head = Layout::new(width, &widths);

        // The band, and the kind tile.
        let tile = [sx + EDGE, sy + TILE_TOP];
        {
            let dl = theme::paint();
            dl.add_rect([sx, sy], [sx + width, sy + head.height], theme::FRONT_PANE).rounding(theme::pane_r()).filled(true).build();
            dl.add_rect(tile, [tile[0] + TILE, tile[1] + TILE], soft(ink)).rounding(theme::container_r(TILE_R)).filled(true).build();
        }
        {
            let _icon = theme::icon_size(ui, TILE_GLYPH);
            let size = ui.calc_text_size(glyph);
            ui.set_cursor_screen_pos([(tile[0] + (TILE - size[0]) * 0.5).round(), (tile[1] + (TILE - size[1]) * 0.5).round()]);
            ui.text_colored(ink, glyph);
        }
        ui.set_cursor_screen_pos(tile);
        ui.invisible_button("##tag-head-tile", [TILE, TILE]);
        ui.set_item_tooltip(format!("{kind_word} ({group})"));

        // The title line: every part on its centre.
        let line_mid = sy + TITLE_TOP + TITLE_H * 0.5;
        let chip_top = (line_mid - CHIP_H * 0.5).round();
        {
            let _title = ui.push_font(self.fonts.title);
            let shown = controls::fit_text(ui, &name, head.title.w);
            ui.set_cursor_screen_pos([sx + head.title.x, (line_mid - ui.text_line_height() * 0.5).round()]);
            ui.text_colored(theme::TEXT, &shown);
            if shown != name {
                ui.set_item_tooltip(&name);
            }
        }
        if let Some(k) = head.kind {
            kind_chip.draw(ui, "##tag-head-kind", [sx + k.x, chip_top], k.w);
            ui.set_item_tooltip(format!("{kind_word} ({group})"));
        }
        let scope_at = [sx + head.scope.x, chip_top];
        let shown = match &target {
            Writes::To(_) => fit_package_scope(ui, &package, &reach, (head.scope.w - scope_chip.decoration_width(ui)).max(0.0) + 0.5),
            Writes::ReadOnly(_) => scope_text.clone(),
        };
        let scope_chip = Chip { text: &shown, ..scope_chip };
        let scope_clicked = scope_chip.draw(ui, "##tag-scope", scope_at, head.scope.w);
        let scope_rect = controls::popup_anchor::last_item_rect(ui);
        match &target {
            Writes::To(_) => ui.set_item_tooltip(format!("Package: {package} · {reach} · Click to choose another package")),
            Writes::ReadOnly(why) => ui.set_item_tooltip(why),
        }
        self.tags.drawn.chip = Some(([scope_at[0], scope_at[1], scope_at[0] + head.scope.w, scope_at[1] + CHIP_H], shown));
        if scope_clicked && matches!(target, Writes::To(_)) {
            controls::open_popup_from(ui, SCOPE_MENU, scope_rect);
        }
        if let Some(u) = head.unsaved {
            if unsaved_chip(head.unsaved_short).draw(ui, "##tag-head-unsaved", [sx + u.x, chip_top], u.w) {
                select_lens(app, "changes");
            }
            ui.set_item_tooltip(format!("{} not saved: show them in Changes", frame::plural(unsaved, "change", "changes")));
        }

        // The path line: the crumbs, then Copy.
        let path_mid = sy + PATH_TOP + PATH_H * 0.5;
        {
            let _font = ui.push_font(self.fonts.caption);
            let measure = |s: &str| ui.calc_text_size(s)[0];
            let list = crumbs(&key.path, head.path.w, head.short_path, measure);
            let text_y = (path_mid - ui.text_line_height() * 0.5).round();
            let start = sx + head.path.x;
            let mut x = start;
            {
                let dl = theme::paint();
                for (i, crumb) in list.iter().enumerate() {
                    if i > 0 {
                        dl.add_text([x, text_y], theme::DISABLED, CRUMB_SEP);
                        x += measure(CRUMB_SEP);
                    }
                    dl.add_text([x, text_y], theme::FAINT, crumb);
                    x += measure(crumb);
                }
            }
            ui.set_cursor_screen_pos([start, text_y]);
            ui.invisible_button("##tag-head-path", [(x - start).max(1.0), ui.text_line_height()]);
            ui.set_item_tooltip(&key.path);
            let copy_at = [(start + (x - start).min(head.path.w) + COPY_GAP).round(), (path_mid - COPY * 0.5).round()];
            if copy_button(ui, "##tag-path-copy", copy_at) {
                crate::ui::interact::set_system_text(ui, &tag);
            }
            ui.set_item_tooltip("Copy path");
        }

        // The commands, on the title line's centre (or the second row's).
        let top = sy + head.commands_top;
        for (span, tip, forward, dir) in [
            (head.back, keys::tip("Back", "back"), false, theme::Chevron::Left),
            (head.forward, keys::tip("Forward", "forward"), true, theme::Chevron::Right),
        ] {
            ui.set_cursor_screen_pos([sx + span.x, top]);
            let off = theme::off_if(ui, !can_step(app, forward), if forward { "Nothing to go forward to" } else { "Nothing to go back to" });
            if theme::chevron_button(ui, if forward { "bench-forward" } else { "bench-back" }, &tip, dir) {
                step(app, forward);
            }
            off.end();
            history_menu(ui, app, here.as_deref(), if forward { "bench-forward" } else { "bench-back" });
        }
        {
            let x = (sx + head.divider).round() + 0.5;
            let mid = top + COMMAND_H * 0.5;
            theme::paint().add_line([x, mid - DIVIDER_H * 0.5], [x, mid + DIVIDER_H * 0.5], theme::LINE).build();
        }
        ui.set_cursor_screen_pos([sx + head.ask.x, top]);
        request.draw_as(ui, head.icons, widths.ask_chip, actions);
        ui.set_cursor_screen_pos([sx + head.actions.x, top]);
        let menu_text = if head.icons { "" } else { TAG_ACTIONS };
        if let Some(_menu) = controls::menu(ui, menu_text, "tag-head-more", TAG_ACTIONS) {
            self.tag_actions(ui, app, l, entry.as_ref(), unsaved, maps, actions);
        }
        ui.set_cursor_screen_pos([sx + head.save.x, top]);
        let none = unsaved == 0 || !matches!(target, Writes::To(_)) || id.is_none();
        let why = if id.is_none() {
            Some("Open a tag first")
        } else if !matches!(target, Writes::To(_)) {
            Some("Pick where edits go first")
        } else if unsaved == 0 {
            Some("Nothing to save")
        } else {
            None
        };
        let off = theme::off(ui, why);
        let kind = if none { theme::ButtonKind::Secondary } else { theme::ButtonKind::Primary };
        let save = format!("{SAVE}###tag-save");
        let pressed = kind.draw_sized(ui, &save, SAVE_W);
        // An action of the controls' grammar, at the head's fixed width.
        controls::record(controls::Kind::Action, &save);
        off.end();
        if !none && ui.is_item_hovered() {
            ui.tooltip_text(keys::tip(&format!("Save to {package}"), "save"));
        }
        if pressed {
            app.dispatch(Action::Save);
        }

        // The tab row under the head (band B).
        self.tag_view_row(ui, app, l, key, id, [EDGE, head.height], width - 2.0 * EDGE, unsaved);

        // The scope menu, hung from the chip, and the actions' dialogs.
        if editable {
            self.scope_menu(ui, app, &package_id);
        }
        crate::ui::bring::dialog(ui, app);
        self.tag_action_dialogs(ui, app, entry.as_ref(), actions);
        self.tags.drawn.top = sy;
        self.tags.drawn.bottom = sy + head.height;
    }

    /// The package chip's menu: the package saves go to (Unsorted, the
    /// other local packages, a new one). Where a save applies is the Save
    /// receipt's (`ui/tags/receipt.rs`), not this chip's.
    fn scope_menu(&mut self, ui: &Ui, app: &mut App, package: &str) {
        let Some(_menu) = controls::begin_popup_below(ui, SCOPE_MENU) else { return };
        #[derive(Clone)]
        enum Pick {
            Scratch,
            Package(String),
            NewPackage,
        }
        let scratch = crate::app::patch_store::SCRATCH;
        let mut rows = vec![
            controls::MenuRow::group("Package"),
            controls::MenuItem::new(Pick::Scratch, "tag-scope-scratch", icon::PACKAGE, crate::app::patch_store::SCRATCH_LABEL, "Saves with no package chosen")
                .current(package == scratch)
                .row(),
        ];
        for (pid, label) in app.local_packages() {
            if pid == scratch {
                continue;
            }
            let on = pid == package;
            rows.push(controls::MenuItem::new(Pick::Package(pid.clone()), format!("tag-scope-pkg-{pid}"), icon::PACKAGE, label, "").current(on).row());
        }
        rows.push(controls::MenuItem::new(Pick::NewPackage, "tag-scope-new", icon::PLUS, "New package\u{2026}", "").row());
        let picked = controls::rich_rows(ui, &rows, false);
        {
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + 280.0);
            ui.text_colored(theme::FAINT, "Saves go to this package. The map file is not touched until Export.");
        }
        match picked {
            Some(Pick::Scratch) if package != scratch => {
                let data = app.data_root();
                match crate::app::package_doc::edit_target(&data, None, true) {
                    Ok(_) => app.packages_changed(),
                    Err(e) => app.error(e.to_string()),
                }
            }
            Some(Pick::Package(pid)) if pid != package => {
                app.dispatch(Action::ChooseEditTarget(crate::app::EditChoice::Existing(pid)));
            }
            Some(Pick::NewPackage) => app.edits.open_picker(),
            _ => {}
        }
    }
}

/// The link in front shows `lens`.
pub(super) fn select_lens(app: &mut App, lens: &str) {
    if let Some(c) = app.frame.chain.cursor
        && let Some(link) = app.frame.chain.links.get_mut(c)
    {
        link.lens = lens.to_owned();
    }
}

/// The 18-point ghost Copy button at screen `at`. Whether it was clicked.
fn copy_button(ui: &Ui, id: &str, at: [f32; 2]) -> bool {
    ui.set_cursor_screen_pos(at);
    let clicked = ui.invisible_button(id, [COPY, COPY]);
    let hot = ui.is_item_hovered();
    let dl = theme::paint();
    if hot {
        dl.add_rect(at, [at[0] + COPY, at[1] + COPY], theme::CONTROL_HOVER).rounding(theme::control_r(4.0)).filled(true).build();
    }
    let _icon = theme::icon_size(ui, 13.0);
    let size = ui.calc_text_size(icon::COPY);
    let ink = if hot { theme::TEXT } else { theme::FAINT };
    dl.add_text([(at[0] + (COPY - size[0]) * 0.5).round(), (at[1] + (COPY - size[1]) * 0.5).round()], ink, icon::COPY);
    clicked
}

/// The chain's links as a menu on Back and Forward (a right-click): the
/// last [`frame::Chain::CAP`] places this page was at, newest first, each
/// as its tag and tab (`battle_rifle › Model`); a pick goes there.
fn history_menu(ui: &Ui, app: &mut App, here: Option<&str>, id: &str) {
    let Some(_menu) = controls::context_menu(ui, id) else { return };
    let chain = &app.frame.chain;
    let mut go = None;
    for (i, link) in chain.links.iter().enumerate().rev() {
        let name = crate::app::crumbs::own_name(link, here).map_or_else(|| frame::display_name(&link.address, here), str::to_owned);
        let lens = lenses(&link.address).into_iter().find(|(id, _)| *id == link.lens).map(|(_, label)| label);
        let text = match lens {
            Some(lens) => format!("{name} \u{203a} {lens}"),
            None => name,
        };
        if theme::MenuEntry::new(&format!("{text}###tag-history-{i}")).checked(chain.cursor == Some(i)).show(ui) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_routing_never_hides_a_reload_or_rejection() {
        use crate::play::issues::Kind;
        assert_eq!(delivery(Target::Own, None).0, "Live edits");
        assert_eq!(delivery(Target::Off, None).0, "Draft");
        assert_eq!(delivery(Target::Attached { edit: false }, None).0, "View only");
        assert_eq!(delivery(Target::Own, Some(Kind::Reload)).0, "Reload needed");
        assert_eq!(delivery(Target::Own, Some(Kind::Mismatch)).0, "Blocked");
    }

    /// A sound tag's head: `assault`, `snd!`, the scope chip, and when
    /// dirty `3 unsaved`; the commands at the right.
    fn widths(unsaved: bool) -> Widths {
        Widths {
            title: 74.0,
            kind: 40.0,
            scope: 196.0,
            unsaved: if unsaved { 92.0 } else { 0.0 },
            unsaved_short: if unsaved { 36.0 } else { 0.0 },
            path: 380.0,
            actions: 104.0,
            actions_icon: 30.0,
            ask: 104.0,
            ask_icon: 32.0,
            ask_chip: 0.0,
        }
    }

    /// The head's parts share one centre line: the chips and the commands
    /// centre on the title line (the commands on the second row's under
    /// 560), and nothing overlaps or runs past the edges, at 1440, 900,
    /// 720 and 520, clean and dirty.
    #[test]
    fn the_heads_parts_share_one_centre_line_at_every_width() {
        let title_mid = TITLE_TOP + TITLE_H * 0.5;
        assert_eq!(TITLE_TOP + COMMAND_H * 0.5, title_mid, "the commands centre on the title line");
        assert_eq!((title_mid - CHIP_H * 0.5).round() + CHIP_H * 0.5, title_mid, "the chips centre on it");
        assert_eq!(TILE_TOP + TILE * 0.5, PATH_TOP - 6.0, "the tile centres between the two lines");
        for dirty in [false, true] {
            for width in [1440.0, 900.0, 720.0, 520.0] {
                let head = Layout::new(width, &widths(dirty));
                let two = width < HEAD_TWO_ROWS_UNDER;
                assert_eq!(head.height, if two { HEAD_H + HEAD_ROW2_H } else { HEAD_H }, "{width}");
                if two {
                    assert_eq!(head.commands_top + COMMAND_H * 0.5, HEAD_H + HEAD_ROW2_H * 0.5, "{width}");
                } else {
                    assert_eq!(head.commands_top, TITLE_TOP, "{width}");
                }
                // Left to right, a gap apart, inside the edges.
                let ids = head.identity();
                assert_eq!(ids[0].x, EDGE + TILE + GAP, "{width}: the title follows the tile");
                for pair in ids.windows(2) {
                    assert!(pair[0].end() + GAP <= pair[1].x + 0.01, "{width} {dirty}: {ids:?}");
                }
                let cmds = head.commands();
                for pair in cmds.windows(2) {
                    assert!(pair[0].end() <= pair[1].x + 0.01, "{width}: {cmds:?}");
                }
                assert_eq!(head.save.end(), width - EDGE, "{width}: Save ends on the right edge");
                assert_eq!(head.save.w, SAVE_W);
                assert!(head.back.x >= EDGE, "{width}: {cmds:?}");
                if two {
                    assert!(ids.last().unwrap().end() <= width - EDGE + 0.01, "{width}: {ids:?}");
                } else {
                    // One row: the identity stops two gaps before the commands.
                    assert!(ids.last().unwrap().end() + 2.0 * GAP <= head.back.x + 0.01, "{width} {dirty}: {ids:?} {cmds:?}");
                    assert!(head.copy.end() + 2.0 * GAP <= head.back.x + 0.01, "{width}: the path's Copy");
                }
                assert!(head.scope.w >= MIN_SCOPE, "{width}: the scope chip never drops");
                assert_eq!(head.icons, width < ICONS_UNDER, "{width}");
                if width < SHORT_UNDER {
                    assert!(head.kind.is_none() && head.short_path, "{width}");
                }
            }
        }
        // Wide, nothing gives way.
        let wide = Layout::new(1440.0, &widths(true));
        assert!(wide.kind.is_some() && !wide.unsaved_short && wide.title.w == 74.0, "{wide:?}");
    }

    #[test]
    fn crumbs_cut_in_the_middle() {
        let m = |s: &str| s.chars().count() as f32 * 6.0;
        let path = r"sound\dialog\multiplayer\games\names\assault";
        assert_eq!(crumbs(path, 1000.0, false, m).len(), 6);
        let cut = crumbs(path, 200.0, false, m);
        assert_eq!(cut.first().map(String::as_str), Some("sound"));
        assert!(cut.contains(&theme::ELLIPSIS.to_owned()), "{cut:?}");
        assert_eq!(cut[cut.len() - 2..], ["names".to_owned(), "assault".to_owned()]);
        let short = crumbs(path, 1000.0, true, m);
        assert_eq!(short, ["sound", "\u{2026}", "names", "assault"]);
        assert_eq!(crumbs(r"a\b", 1.0, true, m), ["a", "b"]);
    }

    #[test]
    fn the_scope_chip_tells_this_map_from_every_map_and_read_only() {
        let level = Scope::Level("outskirts".into());
        let access = Access::Edit;
        let edit = Some(&access);
        assert_eq!(writes(edit, &level, Some(3)), Writes::To("outskirts only".into()));
        assert_eq!(writes(edit, &Scope::Everywhere, Some(3)), Writes::To("every map (3)".into()));
        assert_eq!(writes(edit, &Scope::Everywhere, None), Writes::To("every map".into()));
        // Before the document is read, the chip still names the target.
        assert_eq!(writes(None, &level, None), Writes::To("outskirts only".into()));
        let why = "Shipped tags are read-only (the disc's). Copy it to a package to change it.";
        let read = Access::Read(why);
        assert_eq!(writes(Some(&read), &level, Some(3)), Writes::ReadOnly(why.into()));
    }
}
