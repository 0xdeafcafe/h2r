//! The Preview pane (docs/apps/studio/design/tags.md, "Beside the form"):
//! what the tag looks or sounds like. A model is turned in the pane, in the
//! variant and the parts picked for it, and lists the materials it wears; a
//! sound plays; a picture, a shader and an effect show what they draw.
//! **Drive**, **Fire** and **Damage** try it in the running game
//! ([`super::try_it`]), and **Show in the game** sends the tag there. A kind
//! with nothing to show has no Preview pane.

use dear_imgui_rs::{Key, Ui};
use map::{FourCC, TagId};
use ::tags::repo::TagKey;

use crate::app::model_view::{Setup, SetupEdit};
use crate::app::tag_doc::TagEntry;
use crate::app::tag_view::PreviewRequest;
#[cfg(feature = "native")]
use crate::app::Doc;
use crate::app::mixes::{MixAction, rounds};
use crate::app::{Action, App, tag_tree};
use crate::fields::model_view;
use crate::fields::model_view::selection::Under;
use crate::play::try_it::Kind;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pad::Does;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{scroll, text};
use crate::ui::screens::lit_by;
use crate::ui::shell::Cx;
use crate::ui::tags::{class, go_to_tag, preview as peek};

const PARTS: &str = "##tag-preview-parts-list";
const ROUNDS: &str = "##tag-preview-rounds";
const MODEL_SETTINGS: [&str; 5] = ["Backdrop", "Lit from", "Brightness", "Variant", "Time"];

/// What there is to show of a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    Model,
    Picture,
    Sound { looping: bool },
    Effect,
    /// The first picture a shader reaches: not what the game draws.
    Texture,
}

fn shows(group: FourCC) -> Option<Shows> {
    Some(match peek::peek_kind(group) {
        peek::PeekKind::Picture if group.0 == *b"bitm" => Shows::Picture,
        peek::PeekKind::Picture => Shows::Model,
        peek::PeekKind::Sound { looping } => Shows::Sound { looping },
        peek::PeekKind::Stage => Shows::Effect,
        peek::PeekKind::Material | peek::PeekKind::Texture => Shows::Texture,
        peek::PeekKind::Info if group.0 == *b"bloc" => Shows::Model,
        peek::PeekKind::Info => return None,
    })
}

/// Whether a tag of `group` has a Preview pane.
pub(super) fn has(group: FourCC) -> bool {
    shows(group).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    /// What it looks or sounds like.
    Look,
    Materials,
    Try(Kind),
    /// Its numbers as shapes over it ([`super::shape`]).
    Shape,
}

/// The word of the tab that tries it, and what it is for.
fn try_words(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Drive => ("Drive", "Puts you in it, in the running game"),
        Kind::Fire => ("Fire", "Puts it in your hands, in the running game"),
        Kind::Damage => ("Damage", "Hurts it, here and in the running game"),
    }
}

/// The pane's tabs for what it shows of a tag of `group`.
fn tabs_of(shows: Shows, group: FourCC) -> Vec<(Tab, (&'static str, &'static str))> {
    let look = match shows {
        Shows::Model => ("Look", "Turns it round: a drag or the arrows, and the wheel goes nearer"),
        Shows::Sound { .. } => ("Play", "Plays it"),
        Shows::Picture | Shows::Effect | Shows::Texture => ("Look", "What it draws"),
    };
    let mut out = vec![(Tab::Look, look)];
    if shows == Shows::Model {
        out.push((Tab::Materials, ("Materials", "What its parts wear")));
    }
    out.extend(Kind::of(group).iter().map(|kind| (Tab::Try(*kind), try_words(*kind))));
    if &group.0 == b"vehi" {
        out.push((Tab::Try(Kind::Fire), ("Fire", "Leave the vehicle and try a weapon from this level")));
    }
    // Last, so the others keep the numbers agents and trials know them by.
    if shows == Shows::Model && crate::app::steer::has_shapes(group) {
        out.push((Tab::Shape, ("Shape", "Draws its numbers over it, to drag them there")));
    }
    out
}

/// Keep the indices used by the agent and the running trial. Fire also
/// has room in the expanded vehicle strip.
fn strip(tabs: &[(Tab, (&str, &str))], group: FourCC, selected: usize, expanded: bool) -> Vec<usize> {
    let mut order: Vec<_> = (0..tabs.len()).collect();
    if matches!(&group.0, b"vehi" | b"weap") {
        let vehicle = &group.0 == b"vehi";
        order.retain(|&i| !vehicle || expanded || tabs[i].0 != Tab::Try(Kind::Fire) || i == selected);
        order.sort_by_key(|&i| match tabs[i].0 {
            Tab::Try(Kind::Drive) => 0,
            Tab::Try(Kind::Fire) => 1,
            Tab::Try(Kind::Damage) if vehicle && expanded => 2,
            Tab::Shape => 3,
            Tab::Look => 4,
            Tab::Try(Kind::Damage) => 5,
            Tab::Materials => 6,
        });
    }
    order
}

/// The pane's own state.
#[derive(Default)]
pub(super) struct Preview {
    /// The tag the tab in front is of.
    of: Option<TagId>,
    tab: usize,
    expanded: bool,
    /// What said it was loading for a frame: a read stalls the frame it
    /// runs in.
    said: Option<TagKey>,
    /// The picture the shader reaches, and the document it was found in.
    texture: Option<((TagKey, u64), Option<TagKey>)>,
    picked: Option<TagId>,
    effect: crate::fields::preview_effect::EffectUi,
    trial: super::try_it::TrialUi,
    shape: super::shape::ShapeUi,
}

impl Preview {
    pub(super) fn expanded(&self, tag: TagId) -> bool {
        self.of == Some(tag) && self.expanded
    }

    /// What the status bar says of what the pointer is on.
    pub(super) fn hint(&self) -> Option<&'static str> {
        self.shape.hint()
    }

    /// Whether `key`'s "Loading" has been on the screen.
    fn loaded(&mut self, ui: &Ui, key: &TagKey, name: &str, room: [f32; 2]) -> bool {
        if self.said.as_ref() == Some(key) {
            return true;
        }
        self.said = Some(key.clone());
        feedback::empty(ui, "tag-preview-loading", Icon::Show, "Loading the preview", name, None, room);
        crate::perf::keep_drawing("tag preview loading");
        false
    }
}

/// The pane, of the tag `t`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, st: &mut Preview, t: &TagEntry) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let Some(what) = shows(t.group) else { return };
    let tabs = tabs_of(what, t.group);
    if st.of != Some(t.id) {
        st.effect.free(cx.gpu);
        st.shape.free(cx.gpu);
        let tab = strip(&tabs, t.group, 0, false).first().copied().unwrap_or_default();
        *st = Preview { of: Some(t.id), tab, ..Preview::default() };
    }
    let key = TagKey::new(t.group, t.name.clone());
    let map = cx.app.art_map();
    let asked = match cx.app.tag_views.take_preview(&map, t.id) {
        Some(PreviewRequest::Trial(kind)) => Some(Tab::Try(kind)),
        Some(PreviewRequest::Shape) => Some(Tab::Shape),
        _ => None,
    };
    if let Some((n, tab)) = asked.and_then(|asked| Some((tabs.iter().position(|(tab, _)| *tab == asked)?, asked))) {
        st.tab = n;
        st.expanded = matches!(tab, Tab::Try(_));
        if what == Shows::Model {
            cx.app.model_view.state_for(t.id).show_damage = tab == Tab::Try(Kind::Damage);
        }
    }
    st.tab = st.tab.min(tabs.len() - 1);
    if tabs[st.tab].0 != Tab::Shape {
        st.shape.away();
    }
    let head = dock.cut(Edge::Top, Len::Is(size::PANE_TOOLS));
    #[cfg(feature = "native")]
    {
        if let Some(kind) = cx.app.pairing.trying.first_tab(t.id)
            && let Some(n) = tabs.iter().position(|(tab, _)| *tab == Tab::Try(kind))
            && st.tab != n
        {
            st.tab = n;
            st.trial = Default::default();
            if what == Shows::Model {
                cx.app.model_view.state_for(t.id).show_damage = kind == Kind::Damage;
            }
        }
        if st.expanded
            && let Tab::Try(kind @ (Kind::Drive | Kind::Fire)) = tabs[st.tab].0
            && st.trial.live(cx.app, kind, t.id)
        {
            let words: Vec<_> = strip(&tabs, t.group, st.tab, true).into_iter().map(|n| tabs[n].1).collect();
            let tabs_width = tabs::strip_width(ui, &words) + 2.0 * (size::TOOL + space::ICON);
            let tools_min = size::dialog_label() + 4.0 * size::TOOL;
            if head.width() >= tabs_width + bar::GAP + tools_min {
                let mut row = Dock::new(ui, head);
                let picker = row.gap(bar::GAP).cut(Edge::Left, Len::Is(tabs_width));
                picker.draw(ui, |picker| choose_tab(cx, st, t, what, &tabs, picker.width()));
                let tab = tabs[st.tab].0;
                let tools = row.rest();
                dock.fill(|body| {
                    if tab == Tab::Try(kind) {
                        let name = tag_tree::leaf(&t.name);
                        if st.loaded(ui, &key, name, body.size()) {
                            super::try_it::draw_joined(cx, kind, t.id, body, tools, &mut st.trial, |cx, room| {
                                still_trial(cx, t.id, what, kind, &mut st.effect, room);
                            });
                        }
                    } else {
                        content(cx, st, t, what, tab, &key, body);
                    }
                });
                return;
            }
        }
    }
    head.draw(ui, |head| choose_tab(cx, st, t, what, &tabs, head.width()));
    let tab = tabs[st.tab].0;
    dock.fill(|body| content(cx, st, t, what, tab, &key, body));
}

fn choose_tab(cx: &mut Cx<'_, '_>, st: &mut Preview, t: &TagEntry, what: Shows, tabs: &[(Tab, (&str, &str))], width: f32) {
    if let Some(n) = toolbar(cx, st, t, what, tabs, width) {
        if n != st.tab {
            let from = match tabs[st.tab].0 { Tab::Try(k) => Some(k), _ => None };
            let to = match tabs[n].0 { Tab::Try(k) => Some(k), _ => None };
            st.trial.switch(cx.app, t.id, from, to);
            st.expanded &= to.is_some();
            st.tab = n;
        }
        if what == Shows::Model {
            cx.app.model_view.state_for(t.id).show_damage = tabs[n].0 == Tab::Try(Kind::Damage);
        }
    }
}

fn toolbar(cx: &mut Cx<'_, '_>, st: &mut Preview, t: &TagEntry, what: Shows, tabs: &[(Tab, (&str, &str))], width: f32) -> Option<usize> {
    let ui = cx.ui;
    let tab = tabs[st.tab].0;
    let trial = matches!(tab, Tab::Try(_));
    let compact_drive = what == Shows::Model && tab == Tab::Try(Kind::Drive) && !st.expanded;
    let order = strip(tabs, t.group, st.tab, st.expanded);
    let words: Vec<_> = order.iter().map(|&i| tabs[i].1).collect();
    let ids: Vec<_> = order.iter().map(|i| format!("tag-preview-tab-{i}")).collect();
    let on = order.iter().position(|&i| i == st.tab).unwrap_or_default();
    let ends = if what == Shows::Model { 2.0 } else { 1.0 } * size::TOOL;
    // What the shapes are of stands on the bar while there is room for it.
    let show_w = ui.calc_text_size("Show")[0].ceil() + 2.0 * space::icon() + super::shape::picker_width() + bar::next_width();
    let shape = tab == Tab::Shape;
    let show_here = shape && width - ends - show_w >= size::dialog_label() + space::ICON;
    let tools_w = if show_here { ends + show_w } else { ends };
    let available = (width - tools_w - space::ICON).max(1.0);
    let mut picked = None;
    bar::pane_tools(ui, width, tools_w, |end| match end {
        bar::End::Left => {
            if tabs::strip_width(ui, &words) <= available {
                let ids: Vec<_> = ids.iter().map(String::as_str).collect();
                picked = bar::centred(ui, size::field(), || tabs::named(ui, "tag-preview-tab", &ids, &words, on))
                    .map(|n| order[n]);
            } else {
                let tip = Tip::new("Preview", "Choose what the preview shows");
                Combo::new("tag-preview-tab", tip, words[on].0, available).bar().list(ui, || {
                    for (&i, id) in order.iter().zip(&ids) {
                        let (name, does) = tabs[i].1;
                        if MenuRow::from_label(&format!("{name}###{id}")).does(does).radio(i == st.tab).show(ui) {
                            picked = Some(i);
                        }
                    }
                });
            }
        }
        bar::End::Right => {
            if show_here {
                bar::word(ui, "Show");
                super::shape::picker(ui, &mut st.shape, t.group, super::shape::picker_width());
                bar::next(ui);
            }
            if trial && !compact_drive {
                expand_trial(cx, st);
            } else if what == Shows::Model {
                light(cx);
            } else {
                tools(cx, t.id, what);
            }
            if what == Shows::Model {
                bar::next(ui);
                Settings::popup(ui, "tag-preview-settings", || {
                    if shape && !show_here {
                        let rows = Settings::new(ui, &["Show"]);
                        rows.show(ui, "Show", |width| super::shape::picker(ui, &mut st.shape, t.group, width));
                    }
                    model_options(cx, t.id);
                    tools(cx, t.id, what);
                    if compact_drive {
                        expand_trial(cx, st);
                    } else if trial {
                        light(cx);
                    }
                    if let Some((i, (_, (name, does)))) = tabs.iter().enumerate().find(|(i, _)| !order.contains(i)) {
                        if MenuRow::from_label(&format!("{name}###tag-preview-tab-{i}")).does(does).show(ui) {
                            picked = Some(i);
                        }
                    }
                });
            }
        }
    });
    picked
}

fn expand_trial(cx: &Cx<'_, '_>, st: &mut Preview) {
    let name = if st.expanded { "Back to the pane" } else { "Expand trial" };
    let off = (super::view_of(cx.app) != Some(super::View::Form)).then_some("Open Tag data first");
    if Tool::new("expand-trial", Icon::Fit, name, "Swap the trial and the tag fields without stopping the game")
        .switch(st.expanded).off(off).show(cx.ui)
    {
        st.expanded = !st.expanded;
    }
}

fn content(cx: &mut Cx<'_, '_>, st: &mut Preview, t: &TagEntry, what: Shows, tab: Tab, key: &TagKey, body: Area) {
    let ui = cx.ui;
    let room = body.size();
    let name = tag_tree::leaf(&t.name).to_owned();
    if !st.loaded(ui, key, &name, room) {
        return;
    }
    if let Tab::Try(kind) = tab {
        super::try_it::draw(cx, kind, t.id, room, &mut st.trial, |cx, room| {
            still_trial(cx, t.id, what, kind, &mut st.effect, room);
        });
        return;
    }
    match what {
        Shows::Model if tab == Tab::Materials => materials(cx, st, t.id, room),
        Shows::Model if tab == Tab::Shape => super::shape::draw(cx, &mut st.shape, t.id, room),
        Shows::Model => model(cx, t.id, room),
        Shows::Sound { looping } => sound(cx, t.id, looping, room),
        Shows::Picture => picture(cx, key, body),
        Shows::Texture => {
            let of = (key.clone(), cx.app.shown_tags().rev());
            if st.texture.as_ref().is_none_or(|(at, _)| *at != of) {
                st.texture = Some((of, peek::texture_of(cx.app, key)));
            }
            match st.texture.as_ref().and_then(|(_, bitmap)| bitmap.clone()) {
                Some(bitmap) => {
                    let mut dock = Dock::new(ui, body);
                    dock.top(size::row(), |line| feedback::message(ui, Level::Info, "A picture it uses, not how the game draws it", line.width()));
                    dock.fill(|picture_area| picture(cx, &bitmap, picture_area));
                }
                None => {
                    feedback::empty(ui, "tag-preview-none", Icon::Picture, "No picture to show", "It reaches no picture this level has", None, room);
                }
            }
        }
        Shows::Effect => {
            let rows = Settings::new(ui, &["Backdrop"]);
            let mut dock = Dock::new(ui, body);
            dock.top(Settings::height(1), |_| rows.show(ui, "Backdrop", |width| lit_by::backdrop(cx, "tag-preview-backdrop", width)));
            dock.fill(|stage| st.effect.show(ui, cx.app, cx.gpu, t.id, stage.size()));
        }
    }
}

fn still_trial(cx: &mut Cx<'_, '_>, id: TagId, what: Shows, kind: Kind, effect: &mut crate::fields::preview_effect::EffectUi, room: [f32; 2]) {
    if what == Shows::Effect {
        effect.show(cx.ui, cx.app, cx.gpu, id, room);
    } else {
        model_picture(cx, id, room, kind == Kind::Damage);
    }
}

fn light(cx: &mut Cx<'_, '_>) {
    let lit = cx.app.lit();
    if Tool::new("tag-preview-light", Icon::Light, "Light", "Lights the picture, or shows its colours flat").switch(lit).show(cx.ui) {
        cx.actions.push(App::light_action(!lit));
    }
}

fn tools(cx: &mut Cx<'_, '_>, id: TagId, what: Shows) {
    let ui = cx.ui;
    bar::action_group_spaced(ui, 0.0, |row| {
        if what == Shows::Model {
            if row.item(size::TOOL, |ui| Tool::new("tag-preview-fit", Icon::Fit, "See it whole", "Looks at the model from where it started").show(ui)) {
                crate::ui::kit::touch::acted("fit");
                cx.app.model_view.state_for(id).orbit = Default::default();
            }
        }
        let game = Tool::new("tag-preview-game", Icon::Play, "Show in the game", "Puts it in front of you in the running game");
        #[cfg(not(feature = "native"))]
        row.item(size::TOOL, |ui| game.off(Some("Not in the browser: no game runs beside the page")).show(ui));
        #[cfg(feature = "native")]
        {
            let doc = Doc::Tag(id);
            let off = cx.app.in_game_off(doc);
            if row.item(size::TOOL, |ui| game.off(off.as_deref()).show(ui)) {
                cx.actions.push(Action::PreviewInGame(Some(doc)));
            }
        }
    });
}

/// A variant's name in the list.
fn variant_name(setup: &Setup, n: usize) -> String {
    match setup.variants.get(n) {
        Some(v) if v.name.is_empty() => format!("Variant {n}"),
        Some(v) => v.name.clone(),
        None => "none".to_owned(),
    }
}

/// The variant shown and the parts picked over it.
fn setup_row(ui: &Ui, app: &mut App, id: TagId, setup: &Setup, rows: Settings) {
    let parts: Vec<_> = setup.regions.iter().filter(|r| r.permutations.len() > 1).collect();
    if setup.variants.len() < 2 && parts.is_empty() {
        return;
    }
    let picked = setup.regions.iter().any(|r| r.overridden);
    let mut part_edit = None;
    let mut part_menu = || {
        for (n, region) in parts.iter().enumerate() {
            menu::sub(ui, &format!("tag-preview-part-{n}"), &region.name, "Picks how this part looks", None, || {
                for (i, look) in region.permutations.iter().enumerate() {
                    let on = region.picked.as_ref() == Some(look);
                    if MenuRow::new(&format!("tag-preview-look-{n}-{i}"), look).does("Shows this one").radio(on).show(ui) {
                        part_edit = Some(SetupEdit::Pick { region: region.name.clone(), permutation: Some(look.clone()) });
                    }
                }
                menu::rule(ui);
                if MenuRow::new(&format!("tag-preview-hide-{n}"), "Hidden").does("Leaves the part out").radio(region.picked.is_none()).show(ui) {
                    part_edit = Some(SetupEdit::Pick { region: region.name.clone(), permutation: None });
                }
            });
        }
        menu::rule(ui);
        let off = (!picked).then_some("Nothing is picked over the variant");
        if MenuRow::new("tag-preview-parts-reset", "As the variant has them").does("Drops what was picked here").icon(Icon::Undo).off(off).show(ui) {
            part_edit = Some(SetupEdit::Reset);
        }
    };
    let does = "Picks how each part looks in the picture";
    let variant_edit = if setup.variants.len() > 1 {
        let names: Vec<String> = (0..setup.variants.len()).map(|n| variant_name(setup, n)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = setup.variant.unwrap_or(0);
        let tip = Tip::new("Variant", "The look the model is shown in");
        rows.show_with(ui, "Variant", |width| {
            Combo::new("tag-preview-variant", tip, names.get(on).copied().unwrap_or("none"), width)
                .choose(ui, &names, on)
                .map(|n| SetupEdit::Select(Some(n)))
        }, || {
            let off = parts.is_empty().then_some("Each part of it has one look");
            if Tool::new("tag-preview-parts", Icon::Group, "Parts", does).on(picked).off(off).show(ui) {
                menu::open_below(ui, PARTS, false);
            }
            if let Some(_list) = menu::popup(ui, PARTS) {
                part_menu();
            }
        })
    } else {
        let shown = if picked { "Picked" } else { "As the variant has them" };
        rows.show(ui, "Parts", |width| {
            Combo::new("tag-preview-parts", Tip::new("Parts", does), shown, width).list(ui, part_menu);
        });
        None
    };
    if let Some(edit) = part_edit.or(variant_edit)
        && let Err(why) = app.model_setup_edit(id, edit)
    {
        app.error(why);
    }
}

fn model_settings(ui: &Ui, tools: bool) -> Settings {
    let rows = Settings::new(ui, &MODEL_SETTINGS);
    if tools { rows.with_tools() } else { rows }
}

fn model_options(cx: &mut Cx<'_, '_>, id: TagId) {
    let ui = cx.ui;
    cx.app.model_view.state_for(id);
    let Ok(setup) = cx.app.model_setup(id) else { return };
    let swing = cx.studio.tags.model.swing();
    let rows = model_settings(ui, setup.variants.len() > 1 || swing.is_some());
    rows.show(ui, "Backdrop", |width| lit_by::backdrop(cx, "tag-preview-backdrop", width));
    rows.show(ui, "Lit from", |width| lit_by::lit_from(cx, "tag-preview-lit-from", width, Bound::None, false));
    rows.show(ui, "Brightness", |width| lit_by::brightness(cx, "tag-preview-brightness", width));
    setup_row(ui, cx.app, id, &setup, rows);
    if let Some(swing) = swing {
        let running = cx.app.object_clock.runs();
        let mut toggled = false;
        rows.show_with(ui, "Time", |width| lit_by::time_field(cx, "tag-preview-time", width, swing), || {
            toggled = lit_by::run_button(ui, "tag-preview-runs", running, Bound::None);
        });
        if toggled {
            cx.app.object_clock.run(!running);
        }
    }
}

/// A turret can be part of the mesh or an object carried by a variant.
/// Pick an existing appearance for the preview. Only Model edits a fitting.
fn turret(cx: &mut Cx<'_, '_>, id: TagId, setup: &Setup, picture: Area) -> Option<Under> {
    let inset = Pad::all(space::word());
    let available = picture.pad(inset);
    if available.height() < size::CHIP || available.width() < size::FORM_INLINE_MIN {
        return None;
    }
    let is_turret = |name: &str| name.to_ascii_lowercase().contains("turret");
    let mut choices = Vec::new();
    let (on, mesh) = if let Some(part) = setup.regions.iter().find(|r| is_turret(&r.name) && !r.permutations.is_empty()) {
        for name in &part.permutations {
            choices.push((name.as_str(), SetupEdit::Pick { region: part.name.clone(), permutation: Some(name.clone()) }));
        }
        let current = part.picked.as_ref().and_then(|p| part.permutations.iter().position(|v| v == p));
        choices.push(("Hidden", SetupEdit::Pick { region: part.name.clone(), permutation: None }));
        (current.unwrap_or(choices.len() - 1), Under::Part(part.name.clone()))
    } else if let Some(point) = setup.fitting_points().into_iter().find(|p| is_turret(p)) {
        let Some(current) = setup.variant.and_then(|n| setup.variants.get(n)) else { return None };
        let mut objects = Vec::new();
        for (n, variant) in setup.variants.iter().enumerate() {
            let object = variant.fitted(point).and_then(|f| f.object.as_deref());
            if !objects.contains(&object) {
                objects.push(object);
                choices.push((object.map_or("None", crate::ui::screens::model::parts::short), SetupEdit::Select(Some(n))));
            }
        }
        let worn = current.fitted(point).and_then(|f| f.object.as_deref());
        (objects.iter().position(|o| *o == worn).unwrap_or_default(), Under::Thing(point.to_owned()))
    } else {
        return None;
    };
    let ui = cx.ui;
    let labels: Vec<_> = choices.iter().map(|(name, _)| *name).collect();
    let label = "Turret";
    let name_width = ui.calc_text_size(label)[0].ceil();
    let width = name_width + space::WORD + size::dialog_label() + 2.0 * space::WORD;
    let panel = picture.inset(Stick::TopLeft, [width, size::CHIP], inset);
    let mut picked = None;
    panel.overlay_controls(ui, "##tag-turret-controls", |area| {
        bar::plate(ui, area.size());
        let mut line = Dock::new(ui, area.pad(Pad::sides(space::word(), 0.0)));
        line.gap(space::WORD).left(Len::Is(name_width), |cell| {
            let ([x, y], _) = cell.corners();
            text(ui, &theme::paint(), x, y, cell.height(), cell.width(), t::TEXT, label);
        });
        line.fill(|cell| {
            let tip = Tip::new("Turret", "Preview this part or the look that carries it");
            picked = Combo::new("tag-preview-turret", tip, labels[on], cell.width()).bar()
                .off((labels.len() == 1).then_some("This model has one turret"))
                .choose(ui, &labels, on);
        });
    });
    let n = picked?;
    if n != on && let Err(why) = cx.app.model_setup_edit(id, choices.swap_remove(n).1) {
        cx.app.error(why);
        return None;
    }
    Some(mesh)
}

pub(super) fn model(cx: &mut Cx<'_, '_>, id: TagId, room: [f32; 2]) {
    model_picture(cx, id, room, true);
}

fn model_picture(cx: &mut Cx<'_, '_>, id: TagId, [w, h]: [f32; 2], show_facts: bool) {
    let ui = cx.ui;
    cx.app.model_view.state_for(id);
    let setup = match cx.app.model_setup(id) {
        Ok(setup) => setup,
        Err(why) if crate::app::art_reads::is_reading(&why) => {
            feedback::quiet(ui, "The model is being read", [w, h]);
            return;
        }
        Err(why) => {
            feedback::empty(ui, "tag-preview-none", Icon::Warning, "There is no picture of it", &why, None, [w, h]);
            return;
        }
    };
    let room = [w, h];
    let area = Area::here(ui, room);
    let studio = &mut *cx.studio;
    let look = model_view::look(ui, cx.app, (id, &setup), cx.gpu, &mut studio.map_list, &mut studio.tags.model, room);
    let (picture, words) = match &look {
        Ok(look) => (Some(look.picture), String::new()),
        Err(why) => (None, crate::plain::error(why).into_owned()),
    };
    let group = setup.target.group.0;
    let selectable = matches!(&group, b"vehi" | b"weap");
    let words_for_pick = if selectable { "Click to pick, drag to turn" } else { "Drag to turn" };
    let does = format!("{words_for_pick}, scroll towards the pointer, or press F to frame");
    let tip = Tip::new("The model", &does);
    let stage = Stage { id: "tag-preview-model", tip, picture, icon: Icon::Mesh, words: &words, busy: false };
    let hit = stage.show_as(ui, room, &[], Some(Does { slides: true, picked: Some("Shows it whole") }));
    if hit.moved()
        && let Ok(look) = &look
    {
        model_view::turn(&mut cx.app.model_view.state.orbit, look.camera, look.bounds, room, &hit, hit.turn, ui);
    }
    if hit.picked || hit.touch.key(ui, Key::F) {
        cx.app.model_view.state.orbit = Default::default();
    }
    if look.is_ok() && selectable {
        cx.studio.tags.model.selection(ui, cx.app, id, group, &hit);
        if group == *b"vehi" && let Some(part) = turret(cx, id, &setup, area) {
            cx.studio.tags.model.pick_mesh(part);
            crate::perf::keep_drawing("the turret selection changed");
        }
    }
    if show_facts && let Ok(look) = &look {
        let name = setup.variant.filter(|_| !setup.variants.is_empty()).map_or_else(|| "The model".to_owned(), |n| variant_name(&setup, n));
        let facts = look.said.clone().unwrap_or_else(|| format!("{} triangles", crate::ui::kit::words::thousands(look.triangles)));
        let caption = area.inset(Stick::BottomLeft, [area.width(), size::CHIP], Pad::all(space::word()));
        caption.overlay(ui, |caption| {
            let ([left, _], [_, bottom]) = caption.corners();
            bar::facts(ui, [left, bottom], caption.width(), &name, &facts);
        });
    }
}

/// The shaders the model's parts wear.
fn materials(cx: &mut Cx<'_, '_>, st: &mut Preview, id: TagId, room: [f32; 2]) {
    let ui = cx.ui;
    let mode = match cx.app.model_setup(id) {
        Ok(setup) => setup.target.mode,
        Err(why) if crate::app::art_reads::is_reading(&why) => {
            feedback::quiet(ui, "The model is being read", room);
            return;
        }
        Err(why) => {
            feedback::empty(ui, "tag-preview-none", Icon::Warning, "Its materials are not known", &why, None, room);
            return;
        }
    };
    let doc = cx.app.shown_tags();
    let mut worn: Vec<TagId> = Vec::new();
    for link in &doc.tag_refs(mode, None).links {
        if !worn.contains(&link.tag) && doc.tag(link.tag).is_some_and(|t| t.group.0 == *b"shad") {
            worn.push(link.tag);
        }
    }
    if worn.is_empty() {
        feedback::empty(ui, "tag-preview-none", Icon::Material, "It wears no material", "The model names no shader", None, room);
        return;
    }
    let mut open = None;
    scroll(ui, "##tag-preview-materials", room, || {
        for id in worn {
            let Some(t) = doc.tag(id) else { continue };
            let row = format!("tag-preview-material-{:08x}", id.0);
            let does = "A double click opens it";
            let on = st.picked == Some(id);
            let hit = Row::new(&row, tag_tree::leaf(&t.name)).list().icon(class::icon(t.group)).does(does).selected(on, cx.focused).show(ui);
            peek::offer(ui, &TagKey::new(t.group, t.name.clone()), does);
            if hit.opened {
                open = Some(id);
            } else if hit.clicked {
                st.picked = Some(id);
            }
        }
    });
    if let Some(id) = open {
        go_to_tag(cx.app, id, cx.actions);
    }
}

/// The tag's picture as it is stored.
fn picture(cx: &mut Cx<'_, '_>, key: &TagKey, area: Area) {
    let studio = &mut *cx.studio;
    let mut dock = Dock::new(cx.ui, area);
    // The picture component draws its coverage line below the well.
    dock.cut(Edge::Bottom, Len::Is(size::row() + space::ICON));
    let well = dock.rest();
    if !well.is_empty() {
        studio.tags.visual.draw_in_well(cx.ui, cx.app, key, cx.gpu, &mut studio.map_list, "tag-form", well.height(), false);
    }
}

fn sound(cx: &mut Cx<'_, '_>, id: TagId, looping: bool, room: [f32; 2]) {
    let ui = cx.ui;
    let body = Area::here(ui, room);
    let playing = cx.app.audition.state().playing;
    let player = &mut cx.studio.tags.sound;
    match player.heard(cx.app, id, looping) {
        peek::Heard::Reading => {
            feedback::empty(ui, "tag-preview-reading", Icon::Sound, "Reading the sound", "", None, room);
            crate::perf::keep_drawing("tag preview sound");
            return;
        }
        peek::Heard::Failed(why) => {
            feedback::empty(ui, "tag-preview-none", Icon::Warning, "It cannot be played", &why, None, room);
            return;
        }
        peek::Heard::Ready { length } => {
            let mut dock = Dock::new(ui, body);
            dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
            let waveform = dock.rest().stick(Stick::TopLeft, [body.width(), 3.0 * size::WAVE_TRACK]);
            waveform.draw(ui, |wave| player.wave(ui, wave.size()));
            let mut bands = Dock::new(ui, body);
            bands.cut(Edge::Top, Len::Is(waveform.height()));
            bands.top(size::PANE_TOOLS, |bar| {
                bar.pad(Pad { left: space::ICON, top: space::ICON, ..Pad::default() }).draw(ui, |_| {
                    sound_tools(ui, cx.app, cx.actions, player, id, looping, playing, &length);
                });
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sound_tools(ui: &Ui, app: &mut App, actions: &mut Vec<Action>, player: &mut peek::Sound, id: TagId, looping: bool, playing: bool, length: &str) {
    let (icon, name, does) = if playing {
        (Icon::Stop, "Stop", "Stops the sound")
    } else {
        (Icon::Play, "Play", if looping { "Plays the sound it loops" } else { "Plays the sound" })
    };
    bar::action_group_spaced(ui, 0.0, |row| {
        if row.item(size::TOOL, |ui| Tool::new("tag-preview-play", icon, name, does).show(ui)) {
            player.toggle(app);
        }
        let does = if looping { "Opens its start, its loop and its end on the Sound screen, one after the other" } else { "Opens the sound on the Sound screen, to cut and mix" };
        let all = if looping { rounds(app.shown_tags(), id) } else { Vec::new() };
        let mut tracks = Tool::new("tag-preview-tracks", Icon::Wave, "Edit on tracks", does);
        if all.len() > 1 {
            tracks = tracks.more();
        }
        let hit = row.item(size::TOOL, |ui| tracks.show(ui));
        let open = |into| Action::Mix(MixAction::Loop { tag: id, into, take: 0 });
        if hit && all.len() > 1 {
            menu::open_below(ui, ROUNDS, false);
        }
        if let Some(_list) = menu::popup(ui, ROUNDS) {
            for (n, round) in all.iter().enumerate() {
                if MenuRow::new(&format!("tag-preview-round-{n}"), &round.name).does("Opens this part of the looping sound").icon(Icon::Wave).show(ui) {
                    actions.push(open(round.into));
                }
            }
        }
        if let ([one], true) = (all.as_slice(), hit) {
            actions.push(open(one.into));
        } else if hit && all.is_empty()
            && let Some((tag, range)) = player.held()
        {
            actions.push(Action::Mix(MixAction::Sound { tag, range, permutation: 0 }));
        }
        let width = ui.calc_text_size(length)[0].ceil() + 2.0 * space::icon();
        row.item(width, |ui| bar::word(ui, length));
    });
}

#[cfg(test)]
mod tests {
    use dear_imgui_rs::{Condition, StyleVar, WindowFlags};

    use super::*;
    use crate::ui::kit::field::Number;

    #[test]
    fn preview_settings_have_aligned_edges_at_every_pane_width() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut context, _fonts) = crate::context(None);
        context.font_atlas().try_claim_legacy_renderer().unwrap().build();
        context.io_mut().set_display_size([640.0, 480.0]);
        context.io_mut().set_delta_time(1.0 / 60.0);
        for pane_width in [240.0, 300.0, 420.0] {
            let ui = context.frame();
            let padding = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
            ui.window("Preview")
                .size([pane_width, 240.0], Condition::Always)
                .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                .build(|| {
                    let [left, top] = ui.cursor_screen_pos();
                    let rows = model_settings(ui, true);
                    let widest = MODEL_SETTINGS.iter().map(|name| ui.calc_text_size(name)[0]).fold(0.0, f32::max).ceil();
                    let mut edges = None;
                    for (n, name) in MODEL_SETTINGS.into_iter().enumerate() {
                        let field_height = top + Settings::height(n);
                        rows.show_with(ui, name, |width| {
                            let name_min = ui.item_rect_min();
                            let name_max = ui.item_rect_max();
                            let name_width = ui.calc_text_size(name)[0];
                            let [field_left, field_top] = ui.cursor_screen_pos();
                            let field_right = field_left + width;
                            assert_eq!(name_min[0], left + space::ICON, "{pane_width}, {name}");
                            assert!((name_max[0] - name_min[0] - name_width).abs() <= 1.0, "{pane_width}, {name}");
                            assert_eq!(field_left, left + space::icon() + widest + space::tab(), "{pane_width}, {name}");
                            assert!(name_min[1] >= field_height, "{pane_width}, {name}");
                            assert!(name_max[1] <= field_height + Settings::height(1) && ui.is_item_visible(), "{pane_width}, {name}");
                            assert_eq!(field_top, field_height + (Settings::height(1) - size::field()) * 0.5, "{pane_width}, {name}");
                            assert_eq!(field_right, left + pane_width - space::icon() - space::FIELD - size::TOOL, "{pane_width}, {name}");
                            assert!(field_top + size::FIELD <= top + 240.0, "{pane_width}, {name}");
                            let actual = [name_min[0], field_left, field_right];
                            assert_eq!(actual, *edges.get_or_insert(actual), "{pane_width}, {name}");

                            let tip = Tip::new(name, "Changes this preview setting");
                            if matches!(name, "Brightness" | "Time") {
                                Number::new(name, tip, width).show(ui, &mut 100.0);
                            } else {
                                Combo::new(name, tip, "A setting", width).list(ui, || {});
                            }
                            assert!(ui.is_item_visible(), "{pane_width}, {name}");
                            assert_eq!(ui.item_rect_min()[0], field_left, "{pane_width}, {name}");
                            assert_eq!(ui.item_rect_max()[0], field_right, "{pane_width}, {name}");
                            assert!(ui.item_rect_min()[1] >= field_top && ui.item_rect_max()[1] <= field_top + size::FIELD, "{pane_width}, {name}");
                        }, || {
                            if matches!(name, "Variant" | "Time") {
                                Tool::new(&format!("{name}-tool"), Icon::Settings, name, "Opens more settings").show(ui);
                                assert!(ui.is_item_visible(), "{pane_width}, {name}");
                                assert_eq!(ui.item_rect_max()[0], left + pane_width - space::ICON, "{pane_width}, {name}");
                                let top = crate::ui::kit::touch::mid(field_height, Settings::height(1), size::TOOL);
                                assert_eq!([ui.item_rect_min()[1], ui.item_rect_max()[1]], [top, top + size::TOOL], "{pane_width}, {name}");
                            }
                        });
                    }
                    assert_eq!(ui.cursor_screen_pos()[1], top + Settings::height(MODEL_SETTINGS.len()));
                });
            drop(padding);
            let _ = context.render_legacy();
        }
    }

    #[test]
    fn trials_lead_the_strip_without_renumbering_tabs() {
        let vehicle = FourCC(*b"vehi");
        let tabs = tabs_of(Shows::Model, vehicle);
        assert_eq!(strip(&tabs, vehicle, 0, false), [2, 5, 0, 3, 1]);
        assert!(strip(&tabs, vehicle, 4, false).contains(&4));
        assert_eq!(strip(&tabs, vehicle, 2, true), [2, 4, 3, 5, 0, 1]);
        let weapon = FourCC(*b"weap");
        assert_eq!(strip(&tabs_of(Shows::Model, weapon), weapon, 0, false), [2, 3, 0, 1]);
    }

    #[test]
    fn a_kind_has_the_tabs_of_what_it_shows() {
        let words = |group: &[u8; 4]| shows(FourCC(*group)).map(|s| tabs_of(s, FourCC(*group)).iter().map(|(_, (w, _))| *w).collect::<Vec<_>>());
        assert_eq!(words(b"vehi"), Some(vec!["Look", "Materials", "Drive", "Damage", "Fire", "Shape"]));
        assert_eq!(words(b"weap"), Some(vec!["Look", "Materials", "Fire", "Shape"]));
        assert_eq!(words(b"hlmt"), Some(vec!["Look", "Materials", "Damage", "Shape"]));
        assert_eq!(words(b"bloc"), Some(vec!["Look", "Materials", "Damage", "Shape"]));
        assert_eq!(words(b"effe"), Some(vec!["Look", "Fire"]));
        assert_eq!(words(b"scen"), Some(vec!["Look", "Materials", "Shape"]));
        assert_eq!(words(b"bitm"), Some(vec!["Look"]));
        assert_eq!(words(b"snd!"), Some(vec!["Play"]));
        assert_eq!(words(b"shad"), Some(vec!["Look"]));
        assert_eq!(words(b"matg"), None);
    }
}
