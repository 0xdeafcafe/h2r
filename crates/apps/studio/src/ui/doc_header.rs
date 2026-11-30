//! The strip over a document, one row: its state chip with one button, and
//! the preview switch. The rest of a document's commands are the Edit
//! menu's ([`edit_menu`]). See docs/apps/studio/studio-flow.md, "The document
//! header".
use dear_imgui_rs::{ItemHoveredFlags, StyleColor, StyleVar, Ui};
use crate::app::{Action, App, Doc, Surface};
use crate::theme;
use crate::app::assets::{self, AssetId};
use crate::app::links::{self, Links};

/// The header's path for an asset: where it comes from, its kind and its name.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Crumbs {
    pub origin: String,
    pub kind: String,
    pub leaf: String,
    pub badge: String,
}

pub(crate) fn crumbs(app: &App, id: &str) -> Option<Crumbs> {
    // Read per frame for the chip: the cached set (`app::package_set`).
    let set = app.package_set();
    match AssetId::parse(id).ok()? {
        AssetId::Tag(key) => {
            let group = tags::defs::fourcc_text(key.group);
            Some(Crumbs {
                origin: app.edit_target().unwrap_or_else(|| "Disc".into()),
                kind: assets::kind_of(&group).to_owned(),
                badge: format!("{group}  {}", assets::badge_for(&set, &key)),
                leaf: key.path,
            })
        }
        AssetId::Item(package, n) => {
            let (kind, source) = links::item_label(&set, &package, n)?;
            Some(Crumbs { origin: package.clone(), kind: kind.clone(), leaf: source, badge: format!("{kind}  in {package}") })
        }
        AssetId::Voice(voice) => Some(Crumbs { origin: "Voices".into(), kind: "Voice".into(), leaf: voice.clone(), badge: "voice".into() }),
        AssetId::Forge(map, file) => {
            let name = app
                .forge_variants
                .open
                .as_ref()
                .filter(|open| open.asset() == crate::app::forge_variants::asset_id(&map, &file))
                .map_or(file.clone(), |open| open.doc.title.clone());
            Some(Crumbs {
                origin: map.clone(),
                kind: crate::app::forge_variants::VARIANTS_KIND.into(),
                leaf: name,
                badge: format!("map variant of {map}"),
            })
        }
        AssetId::Package(package) => Some(Crumbs { origin: package.clone(), kind: "Package".into(), leaf: package.clone(), badge: "package".into() }),
    }
}

pub(super) fn button(ui: &Ui, label: &str, enabled: bool, reason: &str) -> bool {
    let guard = ui.begin_disabled_with_cond(!enabled);
    let clicked = ui.button(label);
    drop(guard);
    if !enabled && ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.tooltip_text(reason);
    }
    clicked && enabled
}

fn load(app: &App, id: &str) -> Result<Links, String> {
    // The app's answer: the link table with what only the app knows (a
    // voice's lines, the Forge variants under the data root).
    app.asset_links(&AssetId::parse(id)?)
}

fn link_role(row: &links::Link) -> &'static str { row.role }

/// The Edit menu's **Check**: the count of this document's findings in
/// Problems.
pub(crate) fn check_label(count: usize) -> String {
    if count == 0 { "Check##doc-check".to_owned() } else { format!("Check {count}##doc-check") }
}

/// Where the document in front lives.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Home {
    /// A tag of the disc that no package changes.
    Disc,
    /// A tag of the disc with edit lines in this package.
    Edited(String),
    /// A tag this package adds.
    New(String),
    /// A package's own: an item, a voice, a map variant, the package.
    In(String),
    /// A document with no asset.
    Loose,
}

/// What the chip's one button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Primary {
    /// No edit target: choose the package edits go to, as the first edit
    /// asks.
    PickTarget,
    /// Add the document as an item of the edit target.
    AddItem,
}

/// An asset's home from its id and its crumbs.
pub(crate) fn home(asset: &str, c: &Crumbs) -> Home {
    if !asset.starts_with("tag:") {
        return Home::In(c.origin.clone());
    }
    let state = c.badge.split_once("  ").map_or(c.badge.as_str(), |(_, state)| state);
    if let Some(package) = state.strip_prefix("new in ") {
        Home::New(package.to_owned())
    } else if let Some(package) = state.strip_prefix("edited by ") {
        Home::Edited(package.to_owned())
    } else {
        Home::Disc
    }
}

/// The chip's text: where the document lives and whether it is in the
/// project (the edit target), with a star while it has unsaved edits.
pub(crate) fn chip_text(home: &Home, target: Option<&str>, dirty: bool) -> String {
    let text = match (home, target) {
        (Home::Disc, None) => "Disc · not in a project".to_owned(),
        (Home::Disc, Some(target)) => format!("Disc · not in {target}"),
        (Home::Edited(package), _) => format!("{package} · edited"),
        (Home::New(package), _) => format!("{package} · new"),
        (Home::In(package), _) => package.clone(),
        (Home::Loose, None) => "Not in a project".to_owned(),
        (Home::Loose, Some(target)) => format!("Edits go to {target}"),
    };
    if dirty { format!("{text} *") } else { text }
}

/// The one button beside the chip: none once the document is in a package.
pub(crate) fn primary(home: &Home, target: Option<&str>) -> Option<Primary> {
    match (home, target) {
        (Home::Disc | Home::Loose, None) => Some(Primary::PickTarget),
        (Home::Disc, Some(_)) => Some(Primary::AddItem),
        _ => None,
    }
}

fn link_rows(ui: &Ui, rows: &[links::Link], actions: &mut Vec<Action>, browser: &mut super::browser::BrowserUi, section: &str) {
    let mut counts = std::collections::BTreeMap::new();
    for row in rows {
        let count = counts.entry(link_role(row)).or_insert(0usize);
        *count += 1;
        if *count > 20 { continue; }
        if *count == 1 { ui.separator(); ui.text_disabled(link_role(row)); }
        if ui.menu_item(&row.asset) {
            if row.asset.starts_with("tag:") || row.asset.starts_with("package:") {
                actions.push(Action::OpenAsset { asset: row.asset.clone(), map: None });
            } else {
                browser.locate(&row.asset);
            }
        }
        if ui.is_item_hovered() { ui.tooltip_text(&row.via); }
    }
    if rows.is_empty() { ui.text_disabled("None"); }
    if !rows.is_empty() && ui.menu_item(format!("Show all in the Browser##{section}")) {
        browser.show_links(rows);
    }
}

/// The Links list of an asset: what it uses and what uses it, and the
/// Browser views of the same rows (`app::assets::browse`).
fn links(ui: &Ui, app: &App, id: Option<&str>, actions: &mut Vec<Action>, browser: &mut super::browser::BrowserUi) {
    match id.map(|id| load(app, id)) {
        Some(Ok(l)) => {
            ui.text_disabled("Uses");
            link_rows(ui, &l.uses, actions, browser, "uses");
            ui.separator();
            ui.text_disabled("Used by");
            link_rows(ui, &l.used_by, actions, browser, "used-by");
            for p in l.problems { ui.text_disabled(p); }
            ui.separator();
            if let Some(asset) = id {
                if ui.menu_item("Where used##doc-where-used") {
                    actions.push(Action::WhereUsed { asset: asset.to_owned() });
                }
                if (asset.starts_with("tag:") || asset.starts_with("package:"))
                    && ui.menu_item("Show edits##doc-show-edits")
                {
                    actions.push(Action::ShowEdits { asset: asset.to_owned() });
                }
            }
        }
        Some(Err(e)) => ui.text_disabled(e),
        None => ui.text_disabled("No asset for this document"),
    }
}

/// The editors of an asset: its kind's own and the field panel.
fn open_with(ui: &Ui, app: &App, id: Option<&str>, actions: &mut Vec<Action>) {
    let asset = || id.map(str::to_owned);
    match id.map(|id| load(app, id)) {
        Some(Ok(l)) => for e in l.editors {
            let action = match e.id {
                "voices" | "forge_variant" => asset().map(|asset| Action::OpenAsset { asset, map: None }),
                "field_panel" => asset()
                    .filter(|asset| asset.starts_with("tag:"))
                    .map(|asset| Action::OpenFields { asset, map: None })
                    .or(Some(Action::Show(Surface::Tags))),
                "modeling" | "audition" | "animation" => Some(Action::Show(Surface::Tags)),
                "scenario" => Some(Action::Show(Surface::Scene)),
                "textures" => Some(Action::Show(Surface::Textures)),
                "hud" => Some(Action::Show(Surface::Hud)),
                "ui_screens" => Some(Action::Show(Surface::UiScreens)),
                "scripts" => Some(Action::Show(Surface::Scripts)),
                "variants" => Some(Action::Show(Surface::Variants)),
                "playlists" => Some(Action::Show(Surface::Playlists)),
                _ => None,
            };
            let available = action.is_some();
            if ui.menu_item_enabled_selected_no_shortcut(e.label, false, e.why_not.is_none() && available) {
                actions.extend(action);
            }
            if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
                if let Some(why) = e.why_not {
                    ui.tooltip_text(why);
                } else if !available {
                    ui.tooltip_text("This editor cannot be opened here yet");
                }
            }
        },
        Some(Err(e)) => ui.text_disabled(e),
        None => ui.text_disabled("No asset for this document"),
    }
}

/// Whether **New from this...** is offered: a tag that is not already a
/// package's new one.
fn copies(id: &str, home: &Home) -> bool {
    id.starts_with("tag:") && !matches!(home, Home::New(_))
}

/// The Edit menu's items for the document in front: **Revert**, **Check**
/// (the count of its findings; the rows are in Problems), **Links**,
/// **Open with**, **Show in Browser** and **New from this...**. Undo and
/// Redo are the menu's own.
pub(super) fn edit_menu(ui: &Ui, app: &App, actions: &mut Vec<Action>, browser: &mut super::browser::BrowserUi) {
    let Some(doc) = app.front_doc() else { return; };
    let id = app.doc_asset(doc);
    ui.menu_item_enabled_selected_no_shortcut("Revert", false, false);
    if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.tooltip_text("Revert is not available for this document yet");
    }
    ui.separator();
    let check = check_label(app.doc_problem_count(doc));
    if doc == Doc::Package && let Some(package) = app.package_document.id() {
        super::package::check(ui, &check, package, actions);
    } else if ui.menu_item(&check) {
        actions.push(Action::RefreshProblems(None));
    }
    if let Some(_menu) = ui.begin_menu("Links") {
        links(ui, app, id.as_deref(), actions, browser);
    }
    if let Some(_menu) = ui.begin_menu("Open with") {
        open_with(ui, app, id.as_deref(), actions);
    }
    if let Some(id) = &id {
        if ui.menu_item("Show in Browser") {
            browser.locate(id);
        }
        let new = app.source_asset(doc).is_some();
        if id.starts_with("tag:") && !new && ui.menu_item("New from this...") {
            browser.new_from(id);
        }
    }
}

/// A strip being drawn: [`lead`] began it and [`tail`] ends it.
pub(super) struct Strip {
    /// The document the strip is of; none draws no strip.
    doc: Option<Doc>,
    /// The row's right edge, a screen x.
    right: f32,
    /// Where the tools between the lead and the tail end, a screen x.
    pub tools_right: f32,
}

/// The width of the preview switch for a target's label.
fn preview_width(ui: &Ui, target: &str) -> f32 {
    let pad = 2.0 * theme::STRIP_PADDING[0];
    ui.calc_text_size(target)[0] + ui.calc_text_size("In game")[0] + 2.0 * pad
}

/// The strip over a document, one row: the state chip and its one button
/// at the left, the preview switch at the right.
/// Draw in the active document's existing window, never in a child window.
pub(super) fn draw(ui: &Ui, app: &App, actions: &mut Vec<Action>, browser: &mut super::browser::BrowserUi) {
    let strip = lead(ui, app, actions, browser);
    tail(ui, app, actions, strip);
}

/// The strip's left end: the chip, which says where the document lives
/// (a click lists its path and its Browser entries), and **Add to
/// project** while it is in none. What the caller draws next on the same
/// row ends at [`Strip::tools_right`]; [`tail`] ends the row.
pub(super) fn lead(ui: &Ui, app: &App, actions: &mut Vec<Action>, browser: &mut super::browser::BrowserUi) -> Strip {
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0] - theme::STRIP_EDGE;
    let Some(doc) = app.front_doc() else {
        return Strip { doc: None, right, tools_right: right };
    };
    let _padding = ui.push_style_var(StyleVar::FramePadding(theme::STRIP_PADDING));
    let id = app.doc_asset(doc);
    let target = app.edit_target();
    let source = app.source_asset(doc);
    let crumbs = id.as_deref().and_then(|id| crumbs(app, id)).map(|mut c| {
        if let Some(source) = source {
            c.origin = source.package.clone();
            c.badge = format!("{}  new in {}", tags::defs::fourcc_text(source.key.group), source.package);
        }
        c
    });
    let home = match (&id, &crumbs) {
        (Some(id), Some(c)) => home(id, c),
        _ => Home::Loose,
    };
    let dirty = app.doc_dirty(doc);
    let colour = match &home {
        _ if dirty => theme::WARN,
        Home::Disc | Home::Loose => theme::DIM,
        _ => theme::OK,
    };
    let primary = primary(&home, target.as_deref());
    if theme::chip(ui, colour, &chip_text(&home, target.as_deref(), dirty), "doc-chip") {
        ui.open_popup("##doc-chip-menu");
    }
    if ui.is_item_hovered() {
        ui.tooltip_text(match &crumbs {
            Some(c) => format!("{} > {} > {}", c.origin, c.kind, c.leaf),
            None => app.doc_title(doc),
        });
    }
    if let Some(_popup) = ui.begin_popup("##doc-chip-menu") {
        match &crumbs {
            Some(c) => {
                ui.text(&c.leaf);
                ui.text_disabled(&c.badge);
            }
            None => ui.text(app.doc_title(doc)),
        }
        ui.text_disabled(match &target {
            Some(target) => format!("edits go to {target}"),
            None => "edits go to no package yet".to_owned(),
        });
        if dirty {
            ui.text_disabled("unsaved edits: Cmd+S saves");
        }
        ui.separator();
        if let Some(id) = &id {
            if ui.menu_item("Show in Browser##doc-chip-locate") {
                browser.locate(id);
            }
            if copies(id, &home) && ui.menu_item("New from this...##doc-chip-copy") {
                browser.new_from(id);
            }
        }
        if primary != Some(Primary::AddItem) {
            super::package::add_item(ui, app, &mut browser.add_item, id.as_deref(), "Add to package", actions);
        }
    }
    if let Some(primary) = primary {
        ui.same_line_with_spacing(0.0, theme::STRIP_EDGE);
        let _tone = ui.push_style_color(StyleColor::Button, theme::ACCENT);
        match primary {
            Primary::PickTarget => {
                if ui.button("Add to project###doc-add") {
                    actions.push(Action::PickEditTarget);
                }
                ui.set_item_tooltip("Choose the package your edits go to");
            }
            Primary::AddItem => {
                super::package::add_item(ui, app, &mut browser.add_item, id.as_deref(), "Add to project", actions);
            }
        }
    }
    let tail = preview_width(ui, app.preview_target(doc).label());
    Strip { doc: Some(doc), right, tools_right: right - tail - theme::STRIP_GAP }
}

/// The strip's right end: the preview switch, two joined segments. The
/// first names the document's preview target and lists the targets; the
/// second is **In game**.
pub(super) fn tail(ui: &Ui, app: &App, actions: &mut Vec<Action>, strip: Strip) {
    let Some(doc) = strip.doc else { return; };
    let _padding = ui.push_style_var(StyleVar::FramePadding(theme::STRIP_PADDING));
    let target = app.preview_target(doc).label();
    let width = preview_width(ui, target);
    ui.same_line();
    let [x, y] = ui.cursor_screen_pos();
    let x = x.max(strip.right - width);
    ui.set_cursor_screen_pos([x, y]);
    let height = ui.frame_height();
    ui.get_window_draw_list()
        .add_rect([x, y], [x + width, y + height], theme::RAISED)
        .rounding(4.0)
        .filled(true)
        .build();
    {
        let _tone = ui.push_style_color(StyleColor::Button, theme::ACCENT);
        if ui.button(format!("{target}###doc-preview")) {
            ui.open_popup("##doc-preview");
        }
    }
    ui.set_item_tooltip("Preview target: where this document is previewed");
    if let Some(_popup) = ui.begin_popup("##doc-preview") {
        super::preview_switch::targets(ui, app, Some(doc), actions);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    let ready = super::preview_switch::in_game(app, Some(doc));
    let clicked = {
        let _flat = ui.push_style_color(StyleColor::Button, theme::FLAT_BUTTON);
        let _disabled = ui.begin_disabled_with_cond(ready.is_err());
        ui.button("In game###doc-in-game")
    };
    if ready.is_ok() {
        ui.set_item_tooltip("Preview in game (Cmd+Enter)");
    }
    super::preview_switch::explain(ui, &ready);
    if clicked && let Ok(action) = ready {
        actions.push(action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_shows_the_count_of_findings_only_when_there_are_some() {
        assert_eq!(check_label(0), "Check##doc-check");
        assert_eq!(check_label(3), "Check 3##doc-check");
    }

    #[test]
    fn invented_weapon_header_names_its_target_and_link_roles() {
        let weapon_links = [
            links::Link { asset: "tag:hlmt:invented/model".into(), role: "Model", via: "model".into() },
            links::Link { asset: "tag:snd!:invented/fire".into(), role: "Sounds", via: "sound".into() },
        ];
        assert_eq!(chip_text(&Home::Edited("pogo".into()), Some("pogo"), true), "pogo · edited *");
        assert_eq!(weapon_links.iter().map(link_role).collect::<Vec<_>>(), ["Model", "Sounds"]);
    }

    fn tag_crumbs(state: &str) -> Crumbs {
        Crumbs {
            origin: "Disc".into(),
            kind: "Maps".into(),
            leaf: "scenarios\\invented\\level".into(),
            badge: format!("scnr  {state}"),
        }
    }

    #[test]
    fn the_chip_says_where_a_document_lives_and_offers_one_way_into_the_project() {
        let asset = "tag:scnr:scenarios\\invented\\level";
        let disc = home(asset, &tag_crumbs("on the disc"));
        assert_eq!(disc, Home::Disc);
        assert_eq!(chip_text(&disc, None, false), "Disc · not in a project");
        assert_eq!(primary(&disc, None), Some(Primary::PickTarget));
        assert_eq!(chip_text(&disc, Some("pogo"), false), "Disc · not in pogo");
        assert_eq!(primary(&disc, Some("pogo")), Some(Primary::AddItem));

        let edited = home(asset, &tag_crumbs("edited by pogo"));
        assert_eq!(edited, Home::Edited("pogo".into()));
        assert_eq!(chip_text(&edited, Some("pogo"), false), "pogo · edited");
        assert_eq!(primary(&edited, Some("pogo")), None);

        let new = home(asset, &tag_crumbs("new in pogo"));
        assert_eq!(chip_text(&new, Some("pogo"), false), "pogo · new");
        assert!(!copies(asset, &new) && copies(asset, &disc));

        let mut item = tag_crumbs("in pogo");
        item.origin = "pogo".into();
        let item = home("item:pogo:1", &item);
        assert_eq!(chip_text(&item, None, false), "pogo");
        assert_eq!(primary(&item, None), None);

        assert_eq!(chip_text(&Home::Loose, None, false), "Not in a project");
        assert_eq!(primary(&Home::Loose, None), Some(Primary::PickTarget));
        assert_eq!(chip_text(&Home::Loose, Some("pogo"), false), "Edits go to pogo");
        assert_eq!(primary(&Home::Loose, Some("pogo")), None);
    }
}
