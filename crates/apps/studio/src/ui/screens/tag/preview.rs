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
#[cfg(feature = "native")]
use crate::app::Doc;
use crate::app::mixes::{MixAction, rounds};
use crate::app::{Action, App, tag_tree};
use crate::fields::model_view;
use crate::play::try_it::Kind;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pad::Does;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::screens::lit_by;
use crate::ui::shell::Cx;
use crate::ui::tags::{class, go_to_tag, preview as peek};

const PARTS: &str = "##tag-preview-parts-list";
const ROUNDS: &str = "##tag-preview-rounds";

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
        peek::PeekKind::Texture => Shows::Texture,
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
    out
}

/// The pane's own state.
#[derive(Default)]
pub(super) struct Preview {
    /// The tag the tab in front is of.
    of: Option<TagId>,
    tab: usize,
    /// What said it was loading for a frame: a read stalls the frame it
    /// runs in.
    said: Option<TagKey>,
    /// The picture the shader reaches, and the document it was found in.
    texture: Option<((TagKey, u64), Option<TagKey>)>,
    picked: Option<TagId>,
    effect: crate::fields::preview_effect::EffectUi,
    trial: super::try_it::TrialUi,
}

impl Preview {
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
    let [w, h] = cx.room;
    let [x, y] = ui.cursor_screen_pos();
    let Some(what) = shows(t.group) else { return };
    if st.of != Some(t.id) {
        st.effect.free(cx.gpu);
        *st = Preview { of: Some(t.id), ..Preview::default() };
    }
    let key = TagKey::new(t.group, t.name.clone());
    let tabs = tabs_of(what, t.group);
    #[cfg(feature = "native")]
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
    let words: Vec<_> = tabs.iter().map(|(_, words)| *words).collect();
    st.tab = st.tab.min(tabs.len() - 1);
    let tools_w = tools(cx, t.id, what, [x + w - space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    ui.with_clip_rect([x, y], [x + w - tools_w, y + size::PANE_TOOLS], true, || {
        if let Some(n) = tabs::strip_tabs(ui, "tag-preview-tab", &words, st.tab) {
            st.tab = n;
            st.trial = Default::default();
            if what == Shows::Model {
                // What Damage did to the model is not how it looks.
                cx.app.model_view.state_for(t.id).show_damage = tabs[n].0 == Tab::Try(Kind::Damage);
            }
        }
    });
    let tab = tabs[st.tab].0;
    end_at(ui, [x, y + size::PANE_TOOLS]);
    let mut room = [w, (h - size::PANE_TOOLS).max(1.0)];
    if matches!((what, tab), (Shows::Model | Shows::Effect, Tab::Look)) {
        let [left, top] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([left + space::ICON, mid(top, size::PANE_TOOLS, size::FIELD)]);
        bar::word(ui, "Backdrop");
        let _ = lit_by::backdrop(cx, "tag-preview-backdrop", lit_by::BACKDROP_W.min((w - 84.0).max(size::TOOL)));
        end_at(ui, [left, top + size::PANE_TOOLS]);
        room[1] = (room[1] - size::PANE_TOOLS).max(1.0);
    }
    let name = tag_tree::leaf(&t.name).to_owned();
    if !st.loaded(ui, &key, &name, room) {
        return;
    }
    if let Tab::Try(kind) = tab {
        super::try_it::draw(cx, kind, t.id, room, &mut st.trial, |cx, room| {
            if what == Shows::Effect {
                st.effect.show(cx.ui, cx.app, cx.gpu, t.id, room);
            } else {
                model(cx, t.id, room);
            }
        });
        return;
    }
    match what {
        Shows::Model if tab == Tab::Materials => materials(cx, st, t.id, room),
        Shows::Model => model(cx, t.id, room),
        Shows::Sound { looping } => sound(cx, t.id, looping, room),
        Shows::Picture => picture(cx, &key, room),
        Shows::Texture => {
            let of = (key.clone(), cx.app.shown_tags().rev());
            if st.texture.as_ref().is_none_or(|(at, _)| *at != of) {
                st.texture = Some((of, peek::texture_of(cx.app, &key)));
            }
            match st.texture.as_ref().and_then(|(_, bitmap)| bitmap.clone()) {
                Some(bitmap) => {
                    feedback::message(ui, Level::Info, "A picture it uses, not how the game draws it", w);
                    picture(cx, &bitmap, [w, (room[1] - size::ROW).max(1.0)]);
                }
                None => {
                    feedback::empty(ui, "tag-preview-none", Icon::Picture, "No picture to show", "It reaches no picture this level has", None, room);
                }
            }
        }
        Shows::Effect => st.effect.show(ui, cx.app, cx.gpu, t.id, room),
    }
}

/// The tools at the right of the tabs, up to `end`. How wide they are.
fn tools(cx: &mut Cx<'_, '_>, id: TagId, what: Shows, end: [f32; 2]) -> f32 {
    let ui = cx.ui;
    let count = if what == Shows::Model { 3.0 } else { 1.0 };
    let width = count * size::TOOL;
    ui.set_cursor_screen_pos([end[0] - width, end[1]]);
    if what == Shows::Model {
        let lit = cx.app.lit();
        if Tool::new("tag-preview-light", Icon::Light, "Light", "Lights the picture, or shows its colours flat").switch(lit).show(ui) {
            cx.actions.push(App::light_action(!lit));
        }
        ui.same_line_with_spacing(0.0, 0.0);

        if Tool::new("tag-preview-fit", Icon::Fit, "See it whole", "Looks at the model from where it started").show(ui) {
            cx.app.model_view.state_for(id).orbit = Default::default();
        }
        ui.same_line_with_spacing(0.0, 0.0);
    }
    let game = Tool::new("tag-preview-game", Icon::Play, "Show in the game", "Puts it in front of you in the running game");
    #[cfg(not(feature = "native"))]
    game.off(Some("Not in the browser: no game runs beside the page")).show(ui);
    #[cfg(feature = "native")]
    {
        let doc = Doc::Tag(id);
        let off = cx.app.in_game_off(doc);
        if game.off(off.as_deref()).show(ui) {
            cx.actions.push(Action::PreviewInGame(Some(doc)));
        }
    }
    width + 2.0 * space::ICON
}

/// A variant's name in the list.
fn variant_name(setup: &Setup, n: usize) -> String {
    match setup.variants.get(n) {
        Some(v) if v.name.is_empty() => format!("Variant {n}"),
        Some(v) => v.name.clone(),
        None => "none".to_owned(),
    }
}

/// Where the light of the picture is from, while it is lit. How tall the
/// row is.
fn light_row(cx: &mut Cx<'_, '_>, w: f32) -> f32 {
    if !cx.app.lit() {
        return 0.0;
    }
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x, mid(y, size::PANE_TOOLS, size::TOOL)]);
    bar::word(ui, "Lit from");
    let width = (w - (ui.cursor_screen_pos()[0] - x) - space::ICON).max(size::TOOL);
    lit_by::lit_from(cx, "tag-preview-lit-from", width, Bound::None, true);
    end_at(ui, [x, y + size::PANE_TOOLS]);
    size::PANE_TOOLS
}

/// The clock of what moves by itself in the picture. How tall the row is.
fn time_row(cx: &mut Cx<'_, '_>, w: f32) -> f32 {
    let Some(swing) = cx.studio.tags.model.swing() else { return 0.0 };
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    lit_by::run_tool(cx, "tag-preview-runs", Bound::None);
    let from = x + space::ICON + size::TOOL + bar::NEXT;
    ui.set_cursor_screen_pos([from, mid(y, size::PANE_TOOLS, size::FIELD)]);
    lit_by::time_field(cx, "tag-preview-time", (x + w - space::ICON - from).max(size::TOOL), swing);
    end_at(ui, [x, y + size::PANE_TOOLS]);
    size::PANE_TOOLS
}

/// The variant shown and the parts picked over it. How tall the row is.
fn setup_row(ui: &Ui, app: &mut App, id: TagId, setup: &Setup, w: f32) -> f32 {
    let parts: Vec<_> = setup.regions.iter().filter(|r| r.permutations.len() > 1).collect();
    if setup.variants.len() < 2 && parts.is_empty() {
        return 0.0;
    }
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x, mid(y, size::PANE_TOOLS, size::TOOL)]);
    let mut edit = None;
    if setup.variants.len() > 1 {
        bar::word(ui, "Variant");
        let names: Vec<String> = (0..setup.variants.len()).map(|n| variant_name(setup, n)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = setup.variant.unwrap_or(0);
        let from = ui.cursor_screen_pos()[0] - x;
        let width = (w - from - size::TOOL - 2.0 * space::ICON).max(size::TOOL);
        let tip = Tip::new("Variant", "The look the model is shown in");
        if let Some(n) = Combo::new("tag-preview-variant", tip, names.get(on).copied().unwrap_or("none"), width).bar().choose(ui, &names, on) {
            edit = Some(SetupEdit::Select(Some(n)));
        }
        ui.same_line_with_spacing(0.0, space::ICON);
    }
    let picked = setup.regions.iter().any(|r| r.overridden);
    let off = parts.is_empty().then_some("Each part of it has one look");
    if Tool::new("tag-preview-parts", Icon::Group, "Parts", "Picks how each part looks in the picture").on(picked).off(off).show(ui) {
        menu::open_below(ui, PARTS, false);
    }
    if let Some(_list) = menu::popup(ui, PARTS) {
        for (n, region) in parts.iter().enumerate() {
            menu::sub(ui, &format!("tag-preview-part-{n}"), &region.name, "Picks how this part looks", None, || {
                for (i, look) in region.permutations.iter().enumerate() {
                    let on = region.picked.as_ref() == Some(look);
                    if MenuRow::new(&format!("tag-preview-look-{n}-{i}"), look).does("Shows this one").radio(on).show(ui) {
                        edit = Some(SetupEdit::Pick { region: region.name.clone(), permutation: Some(look.clone()) });
                    }
                }
                menu::rule(ui);
                if MenuRow::new(&format!("tag-preview-hide-{n}"), "Hidden").does("Leaves the part out").radio(region.picked.is_none()).show(ui) {
                    edit = Some(SetupEdit::Pick { region: region.name.clone(), permutation: None });
                }
            });
        }
        menu::rule(ui);
        let off = (!picked).then_some("Nothing is picked over the variant");
        if MenuRow::new("tag-preview-parts-reset", "As the variant has them").does("Drops what was picked here").icon(Icon::Undo).off(off).show(ui) {
            edit = Some(SetupEdit::Reset);
        }
    }
    if let Some(edit) = edit
        && let Err(why) = app.model_setup_edit(id, edit)
    {
        app.error(why);
    }
    end_at(ui, [x, y + size::PANE_TOOLS]);
    size::PANE_TOOLS
}

pub(super) fn model(cx: &mut Cx<'_, '_>, id: TagId, [w, h]: [f32; 2]) {
    let ui = cx.ui;
    cx.app.model_view.state_for(id);
    let setup = match cx.app.model_setup(id) {
        Ok(setup) => setup,
        Err(why) => {
            feedback::empty(ui, "tag-preview-none", Icon::Warning, "There is no picture of it", &why, None, [w, h]);
            return;
        }
    };
    let row = setup_row(ui, cx.app, id, &setup, w) + light_row(cx, w) + time_row(cx, w);
    let [x, y] = ui.cursor_screen_pos();
    let room = [w, (h - row).max(1.0)];
    let studio = &mut *cx.studio;
    let look = model_view::look(ui, cx.app, (id, &setup), cx.gpu, &mut studio.map_list, &mut studio.tags.model, room);
    let (picture, words) = match &look {
        Ok(look) => (Some(look.picture), String::new()),
        Err(why) => (None, why.clone()),
    };
    let tip = Tip::new("The model", "Drag to turn, scroll towards the pointer, or press F to frame");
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
    if let Ok(look) = &look {
        let name = setup.variant.filter(|_| !setup.variants.is_empty()).map_or_else(|| "The model".to_owned(), |n| variant_name(&setup, n));
        let facts = look.said.clone().unwrap_or_else(|| format!("{} triangles", theme::thousands(look.triangles)));
        bar::facts(ui, [x + space::WORD, y + room[1] - space::WORD], w - 2.0 * space::WORD, &name, &facts);
    }
    end_at(ui, [x, y + room[1]]);
}

/// The shaders the model's parts wear.
fn materials(cx: &mut Cx<'_, '_>, st: &mut Preview, id: TagId, room: [f32; 2]) {
    let ui = cx.ui;
    let mode = match cx.app.model_setup(id) {
        Ok(setup) => setup.target.mode,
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
fn picture(cx: &mut Cx<'_, '_>, key: &TagKey, [_, h]: [f32; 2]) {
    let studio = &mut *cx.studio;
    // What it covers stands on a line of its own under it.
    let tall = (h - size::ROW - space::ICON).max(size::ROW);
    studio.tags.visual.draw_in_well(cx.ui, cx.app, key, cx.gpu, &mut studio.map_list, "tag-form", tall);
}

fn sound(cx: &mut Cx<'_, '_>, id: TagId, looping: bool, room: [f32; 2]) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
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
            let tall = (room[1] - size::PANE_TOOLS).clamp(size::ROW, 6.0 * size::ROW);
            player.wave(ui, [room[0], tall]);
            ui.set_cursor_screen_pos([x + space::ICON, y + tall + space::ICON]);
            let (icon, name, does) = if playing {
                (Icon::Stop, "Stop", "Stops the sound")
            } else {
                (Icon::Play, "Play", if looping { "Plays the sound it loops" } else { "Plays the sound" })
            };
            if Tool::new("tag-preview-play", icon, name, does).show(ui) {
                player.toggle(cx.app);
            }
            ui.same_line_with_spacing(0.0, 0.0);
            let does = if looping { "Opens its start, its loop and its end on the Sound screen, one after the other" } else { "Opens the sound on the Sound screen, to cut and mix" };
            let all = if looping { rounds(cx.app.shown_tags(), id) } else { Vec::new() };
            let mut tracks = Tool::new("tag-preview-tracks", Icon::Wave, "Edit on tracks", does);
            if all.len() > 1 {
                tracks = tracks.more();
            }
            let hit = tracks.show(ui);
            let open = |into| Action::Mix(MixAction::Loop { tag: id, into, take: 0 });
            if hit && all.len() > 1 {
                menu::open_below(ui, ROUNDS, false);
            }
            if let Some(_list) = menu::popup(ui, ROUNDS) {
                for (n, round) in all.iter().enumerate() {
                    if MenuRow::new(&format!("tag-preview-round-{n}"), &round.name).does("Opens this part of the looping sound").icon(Icon::Wave).show(ui) {
                        cx.actions.push(open(round.into));
                    }
                }
            }
            if let ([one], true) = (all.as_slice(), hit) {
                cx.actions.push(open(one.into));
            } else if hit && all.is_empty()
                && let Some((tag, range)) = player.held()
            {
                cx.actions.push(Action::Mix(MixAction::Sound { tag, range, permutation: 0 }));
            }
            ui.same_line_with_spacing(0.0, 0.0);
            bar::word(ui, &length);
        }
    }
    end_at(ui, [x, y + room[1]]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_has_the_tabs_of_what_it_shows() {
        let words = |group: &[u8; 4]| shows(FourCC(*group)).map(|s| tabs_of(s, FourCC(*group)).iter().map(|(_, (w, _))| *w).collect::<Vec<_>>());
        assert_eq!(words(b"vehi"), Some(vec!["Look", "Materials", "Drive", "Damage"]));
        assert_eq!(words(b"weap"), Some(vec!["Look", "Materials", "Fire"]));
        assert_eq!(words(b"hlmt"), Some(vec!["Look", "Materials", "Damage"]));
        assert_eq!(words(b"bloc"), Some(vec!["Look", "Materials", "Damage"]));
        assert_eq!(words(b"effe"), Some(vec!["Look", "Fire"]));
        assert_eq!(words(b"scen"), Some(vec!["Look", "Materials"]));
        assert_eq!(words(b"bitm"), Some(vec!["Look"]));
        assert_eq!(words(b"snd!"), Some(vec!["Play"]));
        assert_eq!(words(b"shad"), Some(vec!["Look"]));
        assert_eq!(words(b"matg"), None);
    }
}
