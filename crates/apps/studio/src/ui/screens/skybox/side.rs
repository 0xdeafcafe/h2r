//! What is picked, with every number it has in the document, and the whole
//! sky's own numbers as the World's Sky pane has them.

use std::collections::BTreeSet;

use dear_imgui_rs::{MouseButton, Ui};
use sky_edit::{Cut, Held, Kind, Layer, Op, Place};

use super::library::Library;
use super::{PIECES, arrange, edit, told};
use crate::app::sky_list::{Arrange, Item, kind_name};
use crate::app::sky_scene::Deed;
use crate::app::{clouds, pools};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::{Card, PICTURE_ROW};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Number;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::world::land;
use crate::ui::screens::world::sky::dials::Dials;
use crate::ui::screens::world::sky::layers::{self, List};
use crate::ui::screens::world::sky::Sky;
use crate::ui::screens::world::sky::volume::Volume;
use crate::ui::shell::Cx;

const DEGREES: &str = "\u{b0}";
/// The most units off a piece is dragged to by its number.
const AWAY: f32 = 100_000.0;

const PLACE: &str = "Place";
const SIZE: &str = "Size";
const COLOUR: &str = "Colour";
const GLOW: &str = "Glow";
const LIGHTS: &str = "What it lights";
const HAZE: &str = "The haze";
const ITSELF: &str = "What it is";
const IN_GAME: &str = "In a game";

/// The bands of a kind, each with the numbers it has. A piece's middle is by
/// how it is seen, and not by the three numbers the document has.
fn bands(kind: &Kind) -> &'static [(&'static str, &'static [&'static str])] {
    match kind {
        Kind::Moon(_) => &[
            (PLACE, &["azimuth", "up", "roll"]),
            (SIZE, &["size"]),
            (COLOUR, &["tint", "dark", "strength", "phase", "edge"]),
            (GLOW, &["glow_colour", "glow_reach", "glow"]),
            (LIGHTS, &["on_clouds", "on_ground"]),
        ],
        Kind::Planet(_) => &[
            (PLACE, &["azimuth", "up", "roll"]),
            (SIZE, &["size"]),
            (COLOUR, &["tint", "dark", "strength", "phase", "edge"]),
            (GLOW, &["glow_colour", "glow_reach", "glow"]),
        ],
        Kind::Piece(_) => &[(PLACE, &["heading", "tip", "roll"]), (SIZE, &["size"]), (COLOUR, &["tint", "strength"]), (HAZE, &["haze", "foot"])],
        Kind::Clouds(_) => &[(PLACE, &["height", "drift"]), (SIZE, &["cover"]), (COLOUR, &["tint", "strength", "moonlit"])],
        Kind::Far(_) => &[(SIZE, &["high"]), (COLOUR, &["tint", "strength", "haze"])],
        Kind::Stars(_) => &[(SIZE, &["size"]), (COLOUR, &["tint", "strength"])],
        Kind::Ring(_) => &[(COLOUR, &["tint", "strength"])],
    }
}

/// A corner that is dragged by its number.
#[derive(Clone, Copy, Debug)]
struct Sizing {
    drag: u64,
    /// What it was when the drag began.
    was: [f32; 2],
}

pub(super) struct Side {
    whole: Sky,
    list: List,
    folded: BTreeSet<&'static str>,
    /// A piece's height goes with its width.
    keep_shape: bool,
    sizing: Option<Sizing>,
    clouds: Volume,
    /// Why the last change of the clouds was not made. The next press clears
    /// it.
    refused: Option<String>,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            whole: Sky::beside_the_list(),
            list: List::default(),
            folded: BTreeSet::new(),
            keep_shape: true,
            sizing: None,
            clouds: Volume::default(),
            refused: None,
        }
    }
}

/// How many times as wide and as tall `now` is as `was`, by the side that
/// changed; the other goes with it when the shape is kept.
fn times(was: [f32; 2], now: [f32; 2], side: usize, keep: bool) -> [f32; 2] {
    let by = (now[side] / was[side].max(1e-3)).clamp(1e-3, 1e3);
    if keep {
        return [by; 2];
    }
    std::array::from_fn(|i| if i == side { by } else { 1.0 })
}

/// A number of the place or the size, which is not a dial.
fn row(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut f32, ends: [f32; 2], step: f32, unit: &'static str, off: Option<&str>) -> bool {
    let mut changed = false;
    land::property(ui, id, tip, None, |w| changed = Number::new(id, tip, w).ends(ends).step(step, 1).unit(unit).off(off).show(ui, value));
    changed
}

impl Side {
    /// All of the sky at once.
    pub(super) fn sky(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##skybox-sky", room, || {
            self.whole.draw(cx);
            links(cx);
        });
    }

    pub(super) fn picked(&mut self, cx: &mut Cx<'_, '_>, library: &mut Library) {
        let (ui, room) = (cx.ui, cx.room);
        if !ui.is_any_item_active() {
            self.sizing = None;
        }
        let lead = cx.app.sky_picked().lead().cloned();
        let sky = cx.app.level_sky().cloned();
        let layer = lead.as_ref().and_then(Item::layer).and_then(|id| sky.as_ref()?.layer(id)).cloned();
        match (&sky, layer, lead) {
            (Some(sky), Some(layer), _) => {
                let runs = cx.app.pairing.environment.playing();
                let dials = Dials::new(sky, cx.app.sky_hour(), runs);
                scroll(ui, "##skybox-picked", room, || self.layer(cx, &dials, &layer, library));
            }
            (_, _, Some(Item::Volume)) => scroll(ui, "##skybox-volume", room, || self.clouds(cx)),
            _ => {
                let hint = match sky {
                    Some(_) => "Press something in the picture or in the list",
                    None if cfg!(feature = "native") => "Make the level's sky yours to change what is in it",
                    None => "Pick a sky at the left to change what is in it",
                };
                feedback::empty(ui, "skybox-unpicked", Icon::Select, "Nothing is picked", hint, None, room);
            }
        }
    }

    /// The clouds with depth, as the World's Sky tool has them.
    fn clouds(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if ui.is_mouse_clicked(MouseButton::Left) {
            self.refused = None;
        }
        if let Some(why) = &self.refused {
            land::say(ui, Level::Warning, why);
        }
        if let Err(why) = self.clouds.draw(cx) {
            self.refused = Some(why);
        }
    }

    fn band(&mut self, ui: &Ui, name: &'static str, note: &str) -> bool {
        let mut open = !self.folded.contains(name);
        form::band(ui, &format!("skybox-band-{}", name.to_lowercase().replace(' ', "-")), name, note, &mut open);
        if open { self.folded.remove(name) } else { self.folded.insert(name) };
        open
    }

    fn layer(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>, layer: &Layer, library: &mut Library) {
        let ui = cx.ui;
        let id = &*layer.id;
        self.head(cx, layer, library);
        let done = self.list.name(cx, id);
        told(cx.app, done);
        for (band, fields) in bands(&layer.kind) {
            if !self.band(ui, band, "") {
                continue;
            }
            match *band {
                PLACE => place(cx, dials, layer),
                SIZE => self.size(cx, dials, layer),
                COLOUR => looks(cx, layer),
                LIGHTS => lights(cx, layer),
                _ => {}
            }
            let op = dials.show(cx, id, fields);
            edit(cx.app, op.as_slice());
        }
        if self.band(ui, ITSELF, kind_name(&layer.kind)) {
            let op = layers::own_of(cx, dials, id);
            edit(cx.app, op.as_slice());
        }
        if self.band(ui, IN_GAME, "") {
            let said = cx.app.sky_in_game(id);
            if said.is_empty() {
                land::say(ui, Level::Done, "A game draws it as you see it here");
            }
            for why in said {
                land::say(ui, Level::Info, &why);
            }
        }
        let picked = cx.app.sky_picked().clone();
        let done = layers::order(cx, dials.sky, &picked);
        told(cx.app, done);
    }

    /// Its picture and where it is from, and what is done to it.
    fn head(&mut self, cx: &mut Cx<'_, '_>, layer: &Layer, library: &mut Library) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let face = cx.app.sky_small_picture(&layer.id).and_then(|(key, face)| cx.studio.map_list.picture(cx.gpu, &key, &face));
        let note = match &layer.kind {
            Kind::Piece(piece) => match &piece.from {
                Cut::Game(cut) => format!("From {}", cx.app.name_of_map(&cut.map)),
                Cut::Own { .. } => "A mesh of yours".to_owned(),
            },
            Kind::Moon(orb) | Kind::Planet(orb) if orb.art.is_some() => "With a picture of yours".to_owned(),
            kind => format!("Painted: {}", kind_name(kind)),
        };
        let name = pools::words(&layer.id);
        let tip = Tip::new(&name, "Press to look at it").key(Bound::Panel("Look at what is picked"));
        ui.set_cursor_screen_pos([x + space::ICON, y + space::ICON]);
        let id = format!("skybox-face-{}", layer.id);
        if (Card { id: &id, tip, note: &note, picture: face, icon: layers::icon(&layer.kind), selected: false, off: None }).row(ui, w - 2.0 * space::ICON).clicked {
            let done = cx.app.sky_look_at_picked();
            told(cx.app, done);
        }
        ui.set_cursor_screen_pos([x, y + PICTURE_ROW + 2.0 * space::ICON]);
        let piece = matches!(layer.kind, Kind::Piece(_));
        let swaps = library.swaps() == Some(&*layer.id);
        bar::pane_tools(ui, w, 2.0 * size::TOOL + bar::NEXT, |end| match end {
            End::Left => {
                let off = (!piece).then_some("It is painted, and is made of its own numbers. A piece of the game's skies can be swapped");
                let does = "Keeps where it is, how large it is and its keys, and takes another piece in its place";
                let words = if swaps { "Pick the other" } else { "Swap" };
                if Button::new("skybox-swap", words, does).icon(Icon::Repeat).off(off).show(ui) {
                    if swaps {
                        library.stop();
                    } else {
                        library.swap(&layer.id);
                        cx.show_pane(PIECES);
                    }
                }
            }
            End::Right => {
                let does = "Puts a key at this hour on where it is and how large it is, or takes those away";
                if Tool::new("skybox-key", Icon::Key, "Key it here", does).key(Bound::Panel("A key at this hour on what is picked")).show(ui) {
                    let done = cx.app.sky_key_here();
                    told(cx.app, done);
                }
                bar::next(ui);
                let shown = !layer.hidden;
                let does = "Whether it is in the sky. Hidden, it is kept here and a build leaves it out";
                if Tool::new("skybox-shown", Icon::Show, "Shown", does).key(Bound::Panel("Hide what is picked, or show it")).switch(shown).show(ui) {
                    arrange(cx.app, &Arrange::Hide(shown));
                }
            }
        });
    }

    /// How wide and how tall a piece is, in the units it is seen in.
    fn size(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>, layer: &Layer) {
        let ui = cx.ui;
        if !matches!(layer.kind, Kind::Piece(_)) {
            return;
        }
        // One that is left out has no size to be seen with.
        let Some(is) = cx.app.sky_size(&layer.id) else { return };
        let off = dials.held(&layer.id);
        for (side, (id, name, does)) in [("skybox-wide", "Wide", "How wide it is seen from the level"), ("skybox-tall", "Tall", "How tall it is seen from the level")].into_iter().enumerate() {
            let mut now = is;
            if is[side] <= 0.0 || !row(ui, id, Tip::new(name, does), &mut now[side], [0.01, AWAY], 0.25, "units", off) {
                continue;
            }
            let Sizing { drag, was } = match self.sizing {
                Some(sizing) => sizing,
                None => *self.sizing.insert(Sizing { drag: cx.app.sky_new_drag(), was: is }),
            };
            let done = cx.app.sky_size_to(&layer.id, times(was, now, side, self.keep_shape), drag);
            told(cx.app, done);
        }
        land::tick(ui, "skybox-keep-shape", "Shape", "Keep its shape", "Its height goes with its width. Off, each is on its own", &mut self.keep_shape);
    }
}

/// Where it is seen from the level.
fn place(cx: &mut Cx<'_, '_>, dials: &Dials<'_>, layer: &Layer) {
    let ui = cx.ui;
    let id = &*layer.id;
    // One that stands by its own two numbers has them as they are.
    let by_way = match &layer.kind {
        Kind::Piece(_) => true,
        Kind::Moon(orb) | Kind::Planet(orb) => matches!(orb.place, Place::AcrossSun { .. }),
        _ => false,
    };
    if by_way && let Some([mut across, mut up, mut away]) = cx.app.sky_seen_at(id, dials.hour) {
        let off = dials.held(id);
        let mut to = row(ui, "skybox-across", Tip::new("Across", "Which way it is from the level: 0 is north, 90 west"), &mut across, [0.0, 360.0], 0.25, DEGREES, off);
        to |= row(ui, "skybox-up", Tip::new("Up", "How far over the horizon its middle is"), &mut up, [-89.0, 89.0], 0.1, DEGREES, off);
        if matches!(layer.kind, Kind::Piece(_)) {
            let tip = Tip::new("Away", "How far off it is. What is nearer in the list is before it all the same");
            to |= row(ui, "skybox-away", tip, &mut away, [1.0, AWAY], 1.0, "units", off);
        }
        if to {
            let done = cx.app.sky_stand(id, [across, up, away]);
            told(cx.app, done);
        }
    }
    let Kind::Piece(piece) = &layer.kind else { return };
    let mut faces = piece.faces;
    if land::tick(ui, "skybox-faces", "Faces us", "Turns to the level", "It turns to the eye wherever it is put, as a flat picture has to", &mut faces) {
        let done = cx.app.sky_do(Deed::Face { id: id.to_owned(), on: faces });
        told(cx.app, done);
    }
    let tip = Tip::new("Held to", "What it stays with as one goes about the level");
    let on = usize::from(piece.held == Held::Level);
    if let Some(n) = land::choice(ui, "skybox-held", tip, &["The eye", "The level"], on) {
        let held = [Held::Eye, Held::Level][n];
        put(cx, layer, |kind| {
            if let Kind::Piece(piece) = kind {
                piece.held = held;
            }
        });
    }
}

/// One change of what a layer is.
fn put(cx: &mut Cx<'_, '_>, layer: &Layer, change: impl FnOnce(&mut Kind)) {
    let mut next = layer.clone();
    change(&mut next.kind);
    edit(cx.app, &[Op::PutLayer { layer: next, at: None }]);
}

/// The colours and the light of a body that are the sun's or its picture's
/// until it has its own.
fn looks(cx: &mut Cx<'_, '_>, layer: &Layer) {
    let ui = cx.ui;
    let (Kind::Moon(orb) | Kind::Planet(orb)) = &layer.kind else { return };
    let tip = Tip::new("Its phase", "How much of the side one sees is lit");
    let on = usize::from(orb.phase.is_some());
    let phase = land::choice(ui, "skybox-phase", tip, &["By where the sun is", "Its own"], on);
    let tip = Tip::new("Dark places", "The colour the dark places of its picture have");
    let on = usize::from(orb.dark.is_some());
    let dark = land::choice(ui, "skybox-dark", tip, &["As its picture has them", "A colour"], on);
    if phase.is_none() && dark.is_none() {
        return;
    }
    put(cx, layer, |kind| {
        if let Kind::Moon(orb) | Kind::Planet(orb) = kind {
            if let Some(n) = phase {
                orb.phase = (n == 1).then(|| 1.0.into());
            }
            if let Some(n) = dark {
                orb.dark = (n == 1).then(|| [0.2; 3].into());
            }
        }
    });
}

/// Whether the low air has a moon's colour.
fn lights(cx: &mut Cx<'_, '_>, layer: &Layer) {
    let Kind::Moon(orb) = &layer.kind else { return };
    let mut haze = orb.lights.haze;
    let does = "The low air near it takes its colour, and so do fog and hills far off";
    if land::tick(cx.ui, "skybox-lights-haze", "The haze", "Takes its colour", does, &mut haze) {
        put(cx, layer, |kind| {
            if let Kind::Moon(orb) = kind {
                orb.lights.haze = haze;
            }
        });
    }
}

/// The tools of the sky that are not here.
fn links(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let (mut to_clouds, mut to_fog) = (false, false);
    land::acts(ui, |w| {
        let half = land::half(w);
        to_clouds = Button::new("skybox-clouds", "Clouds", "Opens the tool for the clouds with depth").width(half).off(clouds::OFF).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        to_fog = Button::new("skybox-fog", "Fog", "Opens the level's fog in the World").width(half).show(ui);
    });
    end_at(ui, [x, y + size::BUTTON + 2.0 * space::ICON]);
    if to_clouds {
        let done = clouds::open_editor(cx.app);
        told(cx.app, done);
    }
    if to_fog {
        let done = cx.app.env_tab_show("fog").map(drop);
        told(cx.app, done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_edit::{Orb, Piece};

    fn one(kind: Kind) -> sky_edit::Sky {
        sky_edit::Sky { layers: vec![Layer::new("a", kind)], ..Default::default() }
    }

    fn full(place: Place) -> Orb {
        let mut orb = Orb::new(place, 4.0);
        (orb.phase, orb.dark) = (Some(0.5.into()), Some([0.1; 3].into()));
        orb.halo.colour = Some([1.0; 3].into());
        orb
    }

    #[test]
    fn every_number_of_every_kind_is_in_one_band() {
        let at = Place::At { azimuth: 0.0.into(), up: 20.0.into() };
        let kinds = [
            Kind::Moon(full(at.clone())),
            Kind::Planet(full(at)),
            Kind::Piece(Piece::new(Cut::Own { mesh: "ship".into() }, [1_000.0, 0.0, 0.0])),
            Kind::Clouds(Default::default()),
            Kind::Far(Default::default()),
            Kind::Stars(Default::default()),
            Kind::Ring(Default::default()),
        ];
        for kind in kinds {
            let sky = one(kind.clone());
            let named: Vec<&str> = bands(&kind).iter().flat_map(|(_, fields)| fields.iter().copied()).collect();
            for dial in sky.dials(12.0) {
                let Some(field) = dial.name.strip_prefix("a.") else { continue };
                if matches!(kind, Kind::Piece(_)) && ["x", "y", "z"].contains(&field) {
                    continue;
                }
                assert_eq!(named.iter().filter(|n| **n == field).count(), 1, "{}: {field}", kind_name(&kind));
            }
        }
    }

    #[test]
    fn a_kept_shape_goes_with_the_side_that_changed() {
        assert_eq!(times([38.0, 35.0], [76.0, 35.0], 0, true), [2.0, 2.0]);
        assert_eq!(times([38.0, 35.0], [38.0, 70.0], 1, false), [1.0, 2.0]);
        assert_eq!(times([0.0, 35.0], [1.0, 35.0], 0, false)[1], 1.0);
    }
}
