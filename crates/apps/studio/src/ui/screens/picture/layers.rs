//! The Layers pane: what the picture is made of, the top one first, over
//! the disc's own, which nothing paints.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bitmap_edit::{Around, BlendMode, Change, Combine, Content, Document, Error, MaskStart, Node, NodeId, Place, resample};
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::hand::mix_words;
use super::sheet::{doc, pick_layer, picked};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::pixels::Alpha;
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Combo, Slider, TextField};
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tile::{LAYER, Layer};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::touch::Touch;
use crate::ui::screens::parts::Run;
use crate::ui::shell::Cx;

/// A layer's small picture, a side at most.
const SMALL: u32 = 64;
const MIX_W: f32 = size::FORM_INLINE_MIN;
const OWN: &str = "picture-layers";
const DISCS: &str = "The disc's own picture stays as it is";
const MADE: &str = "What is made from the full size stays as it is";

/// Why nothing paints the lowest layer ([`is_disc`]).
pub(super) fn stays(app: &App) -> &'static str {
    if app.pixels.copy > 0 { MADE } else { DISCS }
}

/// Whether the lowest layer is not to be painted: it is the disc's, the open
/// map's own copy of a picture that was not made here, or a smaller copy as
/// it is made.
pub(super) fn is_disc(app: &App) -> bool {
    if app.pixels.copy > 0 {
        return true;
    }
    let Some((id, _)) = app.pixels.live else { return false };
    let image = app.textures.open.get(&id).and_then(|o| o.images.get(app.pixels.at.image as usize));
    image.is_none_or(|i| i.added.is_none())
}

struct Small {
    of: Arc<Node>,
    /// Its fourth channel says how clear it is.
    clears: bool,
    picture: Arc<Picture>,
}

#[derive(Default)]
pub(super) struct Layers {
    small: BTreeMap<NodeId, Small>,
    /// The layers picked beside the one the tools work on.
    more: BTreeSet<NodeId>,
    /// The one whose name is typed, the name so far, and whether its field
    /// has had the keyboard.
    naming: Option<Draft<NodeId>>,
    /// The picked layer's mask is what is painted.
    pub mask: bool,
    /// Why nothing paints the lowest layer.
    stays: &'static str,
    /// It is a picture of bumps, and paint can be pressed into it.
    reliefs: bool,
}

/// What a layer's menu, a tool or a drop asks of the layers.
enum Ask {
    Add,
    Double,
    Remove,
    Join,
    Hide(NodeId),
    /// All but this one are hidden, or shown again.
    Alone(NodeId),
    Mask(MaskStart),
    TakeMask(bool),
    Clear,
    PutBack,
    Set(NodeId, Change),
    To(NodeId, usize),
    Name(NodeId),
}

impl Layers {
    /// Another picture is in front.
    pub(super) fn other(&mut self) {
        *self = Self::default();
    }

    /// The tools and the picked layer's mix, over the layers and `under`,
    /// which go up and down together.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, run: &mut Run, off: Option<&str>, under: impl FnOnce(&mut Cx<'_, '_>, &mut Run)) {
        let Some(nodes) = doc(cx.app).map(|d| d.nodes().to_vec()) else { return };
        self.small.retain(|id, _| nodes.iter().any(|n| n.id == *id));
        self.more.retain(|id| nodes.iter().any(|n| n.id == *id));
        let now = picked(cx.app);
        if now.is_none_or(|id| nodes.iter().any(|n| n.id == id && n.mask.is_none())) {
            self.mask = false;
        }
        let disc = is_disc(cx.app);
        self.stays = stays(cx.app);
        self.reliefs = doc(cx.app).is_some_and(|d| d.has_reliefs());
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let mut ask = pane.top(size::PANE_TOOLS, |_| self.tools(ui, &nodes, now, disc, off)).flatten();
        if now.is_some_and(|id| nodes.iter().any(|n| n.id == id)) {
            pane.top(size::PROPERTY + space::ICON, |row| self.laid(cx, row, &nodes, now, run, disc, off));
        }
        pane.rest().scroll(ui, "##picture-layers", |column| {
            column.put(|_| ask = self.rows(cx, &nodes, now, disc, off).or(ask.take()));
            column.put(|_| under(cx, run));
        });
        if let Some(ask) = ask
            && let Err(why) = self.answer(cx.app, ask)
        {
            cx.app.info(why);
        }
    }

    fn tools(&mut self, ui: &Ui, nodes: &[Arc<Node>], now: Option<NodeId>, disc: bool, off: Option<&str>) -> Option<Ask> {
        let mut ask = None;
        let width = ui.content_region_avail()[0];
        let node = nodes.iter().find(|n| Some(n.id) == now);
        let base = nodes.first().map(|n| n.id);
        let only = now.is_some() && now == base && self.more.is_empty();
        let stays = only.then_some(if disc { self.stays } else { "The lowest layer stays" });
        bar::pane_tools(ui, width, 0.0, |end| {
            if end == End::Left {
                if Tool::new("layers-add", Icon::Add, "New layer", "Puts an empty layer over the picked one").key(Bound::None).off(off).show(ui) {
                    ask = Some(Ask::Add);
                }
                bar::next(ui);
                if Tool::new("layers-double", Icon::Duplicate, "Duplicate", "Puts a copy of each picked layer over it").key(Bound::None).off(off).show(ui) {
                    ask = Some(Ask::Double);
                }
                bar::gap(ui);
                let (name, does) = match node.map(|n| n.mask.is_some()) {
                    Some(true) => ("Paint the mask", "White shows the layer and black hides it"),
                    _ => ("Mask", "Hides parts of the layer without taking them off. What is selected is what shows"),
                };
                let mask = Tool::new("layers-mask", Icon::Marquee, name, does).key(Bound::None).switch(self.mask).off(off);
                if mask.show(ui) {
                    match node.map(|n| n.mask.is_some()) {
                        Some(true) => self.mask ^= true,
                        Some(false) => ask = Some(Ask::Mask(MaskStart::RevealSelection)),
                        None => {}
                    }
                }
                let shown = node.is_none_or(|n| n.visible);
                let (name, does) = if shown { ("Hide", "Hides the picked layer. It stays in the picture's file") } else { ("Show", "Shows the picked layer again") };
                let none = node.is_none().then_some("Pick a layer first");
                bar::next(ui);
                if Tool::new("layers-eye", Icon::Show, name, does).key(Bound::None).switch(shown).off(off.or(none)).show(ui) {
                    ask = node.map(|n| Ask::Hide(n.id));
                }
                bar::gap(ui);
                if Tool::new("layers-remove", Icon::Delete, "Delete", "Takes the picked layers out").key(Bound::None).off(off.or(stays)).show(ui) {
                    ask = Some(Ask::Remove);
                }
            }
        });
        ask
    }

    /// How the picked layer lies on what is under it: its mix and its share.
    fn laid(&self, cx: &mut Cx<'_, '_>, row: Area, nodes: &[Arc<Node>], now: Option<NodeId>, run: &mut Run, disc: bool, off: Option<&str>) {
        let ui = cx.ui;
        let Some(node) = nodes.iter().find(|n| Some(n.id) == now) else { return };
        let fixed = (disc && nodes.first().is_some_and(|n| n.id == node.id)).then_some(self.stays);
        let off = off.or(fixed);
        let all = self.all(nodes, now);
        row.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |row| {
            layout::across(ui, [row.width(), size::FIELD], &[Len::Is(MIX_W), Len::REST], space::WORD, |n, area| {
                area.draw(ui, |field| {
                    if n == 0 {
                        let names = BlendMode::ALL.map(mix_words);
                        let at = BlendMode::ALL.iter().position(|m| *m == node.blend).unwrap_or(0);
                        let tip = Tip::new("Mix", "How the layer meets what is under it");
                        let mixes = off.or(node.relief.then_some("It is pressed in, so it mixes with nothing"));
                        if let Some(n) = Combo::new("layer-mix", tip, names[at], field.width()).off(mixes).choose(ui, &names, at) {
                            set_all(cx.app, None, &all, &Change::Blend(BlendMode::ALL[n]));
                        }
                    } else {
                        let mut share = node.opacity * 100.0;
                        let slider = Slider {
                            id: "layer-share",
                            tip: Tip::new("Strength", "How much of the layer is seen"),
                            width: field.width(),
                            ends: [0.0, 100.0],
                            decimals: 0,
                            unit: "%",
                            usual: 100.0,
                            off,
                        };
                        if slider.show(ui, &mut share) {
                            set_all(cx.app, run.typed(), &all, &Change::Opacity((share / 100.0).clamp(0.0, 1.0)));
                        }
                    }
                });
            });
        });
    }

    /// The layers that are picked, the lowest first.
    fn all(&self, nodes: &[Arc<Node>], now: Option<NodeId>) -> Vec<NodeId> {
        nodes.iter().map(|n| n.id).filter(|id| Some(*id) == now || self.more.contains(id)).collect()
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, nodes: &[Arc<Node>], now: Option<NodeId>, disc: bool, off: Option<&str>) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        let w = ui.content_region_avail()[0];
        let drop_zone = Area::here(ui, [w, LAYER * nodes.len() as f32]);
        for (n, node) in nodes.iter().enumerate().rev() {
            let fixed = disc && n == 0;
            // The fourth channel of the disc's picture can be its shine.
            let clears = !fixed || cx.app.pixels.alpha() == Alpha::Clear;
            let picture = self.small(cx, node, clears);
            if self.naming.as_ref().is_some_and(|draft| draft.of == node.id) {
                ask = self.name(ui, w).or(ask);
                continue;
            }
            let made = fixed && cx.app.pixels.copy > 0;
            let name = match fixed {
                true if made => "As it is made",
                true => "As on the disc",
                false => node.name.as_str(),
            };
            let id = format!("layer-{}", node.id.0);
            let note = note(node, fixed, cx.app.pixels.alpha());
            let share = if node.opacity < 1.0 { format!("{:.0}%", node.opacity * 100.0) } else { String::new() };
            let does = if made { "What is made from the full size. Nothing paints it, and it follows what is painted there" } else if fixed { "What the game has. Nothing paints it, and it shows wherever nothing is over it" } else { "Press to paint on it, drag to move it in the order, press twice to rename it" };
            let picked = Some(node.id) == now || self.more.contains(&node.id);
            let row = Layer {
                id: &id,
                tip: Tip::new(name, does),
                note: &note,
                share: &share,
                picture,
                icon: if node.text.is_some() {
                    Icon::Text
                } else if node.stripe.is_some() {
                    Icon::Stripe
                } else {
                    Icon::Picture
                },
                selected: picked,
                focused: cx.focused,
                shown: Some(node.visible),
            };
            let hit = row.show(ui);
            if hit.eye {
                ask = Some(if ui.io().key_alt() { Ask::Alone(node.id) } else { Ask::Hide(node.id) });
            }
            if hit.clicked {
                self.pick(ui, cx.app, nodes, node.id);
            }
            if !fixed && off.is_none() && (rename::requested(ui, &hit.touch) || (hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left))) {
                ask = Some(Ask::Name(node.id));
            }
            ask = self.row_keys(ui, &hit.touch, n, off).or(ask);
            if n > 0 && off.is_none() {
                drag::carry(ui, &hit.touch, || Carried {
                    what: Cargo::Entry { of: OWN.to_owned(), key: node.id.0.to_string() },
                    name: name.to_owned(),
                    icon: Icon::Layers,
                    picture,
                    count: 1,
                });
            }
            if let Some(_menu) = menu::context(ui, &id, &hit.touch) {
                if !picked {
                    self.more.clear();
                    pick_layer(cx.app, node.id);
                }
                ask = self.menu(ui, node, n, disc, cx.app.pixels.alpha(), off).or(ask);
            }
        }
        let (top, foot) = drop_zone.corners();
        let dropped = drag::land_between(ui, top, foot, LAYER, |c| match &c.what {
            Cargo::Entry { of, .. } if of == OWN => Some(Ok("Put it here in the order".to_owned())),
            _ => None,
        });
        if let Some((slot, Carried { what: Cargo::Entry { key, .. }, .. })) = dropped
            && let Ok(id) = key.parse()
        {
            ask = Some(Ask::To(NodeId(id), slot));
        }
        ask
    }

    /// Delete takes out the layer that has the ring.
    fn row_keys(&self, ui: &Ui, on: &Touch, n: usize, off: Option<&str>) -> Option<Ask> {
        if off.is_some() || n == 0 {
            return None;
        }
        (on.key(ui, Key::Delete) || on.key(ui, Key::Backspace)).then_some(Ask::Remove)
    }

    fn pick(&mut self, ui: &Ui, app: &mut App, nodes: &[Arc<Node>], id: NodeId) {
        let io = ui.io();
        let place = |id: Option<NodeId>| nodes.iter().position(|n| Some(n.id) == id);
        if io.key_super() || io.key_ctrl() {
            if !self.more.remove(&id) {
                self.more.extend(picked(app));
                self.more.insert(id);
            }
        } else if io.key_shift() {
            if let (Some(a), Some(b)) = (place(picked(app)), place(Some(id))) {
                self.more = nodes[a.min(b)..=a.max(b)].iter().map(|n| n.id).collect();
            }
            return;
        } else {
            self.more.clear();
        }
        self.mask = false;
        pick_layer(app, id);
    }

    /// The field a layer's name is typed in, in its row's place.
    fn name(&mut self, ui: &Ui, w: f32) -> Option<Ask> {
        let draft = self.naming.as_mut()?;
        let id = draft.of;
        let row = Area::here(ui, [w, LAYER]);
        let finished = row.draw(ui, |row| {
            let content = row.pad(Pad::sides(space::EDGE, 0.0));
            content.stick(Stick::Left, [content.width(), size::FIELD]).draw(ui, |area| {
                let field = TextField::new("layer-name", Tip::new("Name", "Return keeps it. Escape puts it back"), "A name", area.width());
                draft.show(ui, field)
            }).flatten()
        }).flatten();
        if let Some(name) = finished {
            self.naming = None;
            return name.map(|name| Ask::Set(id, Change::Name(name)));
        }
        None
    }

    fn menu(&mut self, ui: &Ui, node: &Node, n: usize, disc: bool, alpha: Alpha, off: Option<&str>) -> Option<Ask> {
        let mut ask = None;
        let fixed = off.or((disc && n == 0).then_some(self.stays));
        let lowest = off.or((n == 0).then_some("It is the lowest layer"));
        let mut row = |row: MenuRow<'_>, off: Option<&str>, what: Ask| {
            if row.off(off).show(ui) {
                ask = Some(what);
            }
        };
        if disc && n == 0 {
            row(MenuRow::new("layer-back", "Put back").icon(Icon::Undo).does("Takes what is over it away where something is selected, or all of it, so it shows through"), off, Ask::PutBack);
            menu::rule(ui);
        }
        row(MenuRow::new("layer-rename", "Rename").does("Changes the layer name").key(Bound::Own("F2")), fixed, Ask::Name(node.id));
        row(MenuRow::new("layer-double", "Duplicate").icon(Icon::Duplicate), off, Ask::Double);
        let join = lowest.or((disc && n == 1 && self.more.is_empty()).then_some(self.stays));
        let words = if self.more.len() > 1 { "Join the picked ones" } else { "Join with the one below" };
        row(MenuRow::new("layer-join", words).does("Makes one layer of them that looks the same"), join, Ask::Join);
        menu::rule(ui);
        match &node.mask {
            None => row(MenuRow::new("layer-mask", "Mask").does("Hides parts of the layer without taking them off. What is selected is what shows"), off, Ask::Mask(MaskStart::RevealSelection)),
            Some(_) => {
                row(MenuRow::new("layer-mask-keep", "Take off what the mask hides").does("The layer looks the same and has no mask"), fixed, Ask::TakeMask(true));
                row(MenuRow::new("layer-mask-off", "Remove the mask").does("The layer shows whole again"), off, Ask::TakeMask(false));
            }
        }
        row(MenuRow::new("layer-lock", "Lock where it is clear").check(node.lock_alpha).does("Paint changes the colour of what is there and covers nothing more"), fixed, Ask::Set(node.id, Change::LockAlpha(!node.lock_alpha)));
        if alpha != Alpha::Clear {
            let (words, does) = if alpha == Alpha::Team { ("Paints the team colour", "White of the layer takes the player's colour") } else { ("Paints the shine", "White of the layer shines and black is dull") };
            row(MenuRow::new("layer-fourth", words).check(node.fourth).does(does), lowest, Ask::Set(node.id, Change::Fourth(!node.fourth)));
        }
        if self.reliefs || node.relief {
            let does = "White of the layer stands out and black sinks in. Off, its pixels are the bumps themselves";
            row(MenuRow::new("layer-relief", "Pressed in").check(node.relief).does(does), fixed, Ask::Set(node.id, Change::Relief(!node.relief)));
        }
        menu::rule(ui);
        row(MenuRow::new("layer-clear", "Clear").does("Takes off what is selected, or all that is on it"), fixed, Ask::Clear);
        row(MenuRow::new("layer-remove", "Delete").icon(Icon::Delete).key(Bound::Own("Delete")).danger(), lowest, Ask::Remove);
        ask
    }

    fn answer(&mut self, app: &mut App, ask: Ask) -> Result<(), String> {
        let disc = is_disc(app);
        let d = doc(app).ok_or("No picture is open")?;
        let now = picked(app).ok_or("No layer is picked")?;
        let all = self.all(d.nodes(), Some(now));
        let base = d.nodes()[0].id;
        let ids: Vec<NodeId> = d.nodes().iter().map(|n| n.id).collect();
        let to = match ask {
            Ask::Add => Some(app.picture_edit(None, |d| d.add_layer("Paint", Place::Above(now)))?),
            Ask::Double => app.picture_edit(None, |d| d.as_one(|d| all.iter().map(|id| d.duplicate(*id)).collect::<Result<Vec<_>, _>>()))?.last().copied(),
            Ask::Remove => {
                let out: Vec<NodeId> = all.into_iter().filter(|id| *id != base).collect();
                app.picture_edit(None, |d| d.as_one(|d| out.iter().try_for_each(|id| d.remove(*id))))?;
                self.more.clear();
                None
            }
            Ask::Join => Some(join(app, &all, disc.then_some(base))?),
            Ask::Hide(id) => {
                let shown = d.node(id).is_some_and(|n| n.visible);
                app.picture_edit(None, |d| d.set(id, Change::Visible(!shown)))?;
                None
            }
            Ask::Alone(id) => {
                let alone = d.nodes().iter().all(|n| n.visible == (n.id == id));
                app.picture_edit(None, |d| d.as_one(|d| ids.iter().try_for_each(|n| d.set(*n, Change::Visible(alone || *n == id)))))?;
                None
            }
            Ask::Mask(start) => {
                let start = if d.selection().is_some() { start } else { MaskStart::RevealAll };
                app.picture_edit(None, |d| d.add_mask(now, start))?;
                self.mask = true;
                None
            }
            Ask::TakeMask(keep) => {
                app.picture_edit(None, |d| if keep { d.apply_mask(now) } else { d.set_mask(now, None) })?;
                None
            }
            Ask::Clear => {
                app.picture_edit(None, |d| d.clear(now))?;
                None
            }
            Ask::PutBack => {
                app.picture_edit(None, |d| {
                    d.as_one(|d| {
                        for id in ids.iter().skip(1) {
                            d.clear(*id)?;
                        }
                        // A hole that was cut in it is filled too.
                        show_whole(d, base)
                    })
                })?;
                None
            }
            Ask::Set(id, change) => {
                app.picture_edit(None, |d| d.set(id, change))?;
                None
            }
            Ask::To(id, slot) => {
                if let Some(place) = place(&ids, id, slot) {
                    app.picture_edit(None, |d| d.move_layer(id, place))?;
                }
                Some(id)
            }
            Ask::Name(id) => {
                let name = d.node(id).map(|n| n.name.clone()).unwrap_or_default();
                self.naming = Some(Draft::new(id, &name));
                None
            }
        };
        // The one that was picked, wherever it went.
        pick_layer(app, to.unwrap_or(now));
        Ok(())
    }

    /// The layer's small picture, made again when the layer is another.
    fn small(&mut self, cx: &mut Cx<'_, '_>, node: &Arc<Node>, clears: bool) -> Option<TextureId> {
        let kept = self.small.get(&node.id).filter(|s| Arc::ptr_eq(&s.of, node) && s.clears == clears);
        let picture = match kept {
            Some(kept) => Arc::clone(&kept.picture),
            None => {
                let Content::Pixels(c) = &node.content else { return None };
                let (w, h) = (c.width(), c.height());
                let most = w.max(h).max(1);
                let [tw, th] = [w, h].map(|s| (s * SMALL / most).clamp(1, SMALL));
                let mut rgba = resample(&c.to_rgba(), w, h, tw, th).ok()?;
                if clears {
                    over_squares(&mut rgba, tw);
                } else {
                    rgba.chunks_exact_mut(4).for_each(|p| p[3] = u8::MAX);
                }
                let picture = Arc::new(Picture { width: tw, height: th, rgba });
                self.small.insert(node.id, Small { of: Arc::clone(node), clears, picture: Arc::clone(&picture) });
                picture
            }
        };
        cx.studio.map_list.picture(cx.gpu, &format!("picture-layer-{}", node.id.0), &picture)
    }

    /// Takes the small pictures off the GPU.
    pub(super) fn forget(cx: &mut Cx<'_, '_>) {
        cx.studio.map_list.forget(cx.gpu, "picture-layer-");
    }
}

/// What lays a layer, in the row under its name.
fn note(node: &Node, disc: bool, alpha: Alpha) -> String {
    if disc {
        return if node.mask.is_some() { "Locked, with a mask" } else { "Locked" }.to_owned();
    }
    let mut words = match &node.stripe {
        Some(s) => vec![match s.around {
            Around::Flat => "Stripe, flat",
            Around::Round => "Stripe, round it",
            Around::Through => "Stripe, straight through",
        }],
        None => vec![mix_words(node.blend)],
    };
    if node.stripe.is_some() && node.blend != BlendMode::Normal {
        words.push(mix_words(node.blend));
    }
    if node.fourth {
        words.push(alpha.label());
    }
    if node.relief {
        words.push("Pressed in");
    }
    if node.mask.is_some() {
        words.push("Masked");
    }
    if node.lock_alpha {
        words.push("Clear parts locked");
    }
    words.join(", ")
}

/// Shows layer `id` whole.
fn show_whole(d: &mut Document, id: NodeId) -> Result<(), Error> {
    if d.node(id).is_some_and(|n| n.mask.is_none()) {
        return Ok(());
    }
    let cover = match (d.selection(), d.node(id).and_then(|n| n.mask.as_ref())) {
        (Some(selected), Some(mask)) => Some(mask.cover.combined(selected, Combine::Add)?),
        _ => None,
    };
    d.set_mask(id, cover)
}

/// `change` to each of `all`, as one step.
fn set_all(app: &mut App, run: Option<u64>, all: &[NodeId], change: &Change) {
    let set = app.picture_edit(run, |d| d.as_one(|d| all.iter().try_for_each(|id| d.set(*id, change.clone()))));
    if let Err(why) = set {
        app.info(why);
    }
}

/// Makes one layer of `all`, or of the one there is and the one under it.
/// Nothing is joined to `disc`.
fn join(app: &mut App, all: &[NodeId], disc: Option<NodeId>) -> Result<NodeId, String> {
    let mut all: Vec<NodeId> = all.iter().copied().filter(|id| Some(*id) != disc).collect();
    if let [one] = all[..] {
        let d = doc(app).ok_or("No picture is open")?;
        let at = d.nodes().iter().position(|n| n.id == one).unwrap_or(0);
        let under = at.checked_sub(1).map(|n| d.nodes()[n].id).filter(|id| Some(*id) != disc);
        all.insert(0, under.ok_or("There is no layer under it to join it to")?);
    }
    let (first, rest) = all.split_first().ok_or("No layer is picked")?;
    let (first, rest) = (*first, rest.to_vec());
    app.picture_edit(None, |d| {
        d.as_one(|d| {
            // Those between them stay over the joined one.
            rest.iter().try_for_each(|id| {
                d.move_layer(*id, Place::Above(first))?;
                d.merge_down(*id)
            })
        })
    })?;
    Ok(first)
}

/// Where a layer goes that was let go at `slot` of the rows, the top one
/// first. The lowest layer stays the lowest.
fn place(ids: &[NodeId], id: NodeId, slot: usize) -> Option<Place> {
    let slot = slot.min(ids.len().saturating_sub(1));
    if ids.first() == Some(&id) {
        return None;
    }
    let Some(over) = slot.checked_sub(1) else { return Some(Place::Top) };
    let over = ids[ids.len() - 1 - over];
    (over != id).then_some(Place::Below(over))
}

/// Blends a small picture over squares.
pub(super) fn over_squares(rgba: &mut [u8], w: u32) {
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let i = i as u32;
        let under: u32 = if (i % w / 8 + i / w / 8).is_multiple_of(2) { 0x50 } else { 0x78 };
        let a = u32::from(px[3]);
        for v in &mut px[..3] {
            *v = ((u32::from(*v) * a + under * (255 - a)) / 255) as u8;
        }
        px[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use bitmap_edit::Canvas;

    use super::*;

    #[test]
    fn a_layer_let_go_between_two_rows_lies_between_them() {
        let ids = [0, 1, 2, 3].map(NodeId);
        assert_eq!(place(&ids, ids[1], 0), Some(Place::Top));
        assert_eq!(place(&ids, ids[3], 2), Some(Place::Below(ids[2])));
        assert_eq!(place(&ids, ids[3], 1), None, "where it is");
        assert_eq!(place(&ids, ids[3], 9), Some(Place::Below(ids[1])), "over the lowest");
        assert_eq!(place(&ids, ids[0], 0), None, "the lowest stays");
    }

    #[test]
    fn a_layer_says_what_lays_it() {
        let mut d = Document::open("image", Canvas::new(4, 4, [9; 4]).unwrap());
        let id = d.add_layer("Dirt", Place::Top).unwrap();
        d.set(id, Change::Blend(BlendMode::Multiply)).unwrap();
        d.set(id, Change::LockAlpha(true)).unwrap();
        assert_eq!(note(d.node(id).unwrap(), false, Alpha::Clear), "Darker, Clear parts locked");
        assert_eq!(note(&d.nodes()[0], true, Alpha::Clear), "Locked");
    }

    #[test]
    fn putting_back_fills_the_hole_where_something_is_selected() {
        let mut d = Document::open("image", Canvas::new(4, 1, [9; 4]).unwrap());
        let id = d.nodes()[0].id;
        d.add_mask(id, MaskStart::HideAll).unwrap();
        let part = bitmap_edit::Select::Rectangle { rect: bitmap_edit::Rect::new(0, 0, 2, 1) };
        d.select(&part, Combine::Replace, 0.0).unwrap();
        show_whole(&mut d, id).unwrap();
        let cover = |d: &Document| d.nodes()[0].mask.as_ref().map(|m| m.cover.to_bytes());
        assert_eq!(cover(&d), Some(vec![255, 255, 0, 0]));
        d.deselect().unwrap();
        show_whole(&mut d, id).unwrap();
        assert_eq!(cover(&d), None);
    }
}
