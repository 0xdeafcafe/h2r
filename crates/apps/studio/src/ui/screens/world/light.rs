//! Light (docs/apps/studio/lighting-editor.md): the lights of the level. The
//! picked one's look, when it shines and who else uses it are in the pane at
//! the right, over the light that is baked, how it is drawn and the list of
//! all there is. With none picked the pane is of the light a press puts down.

mod all;
#[cfg(feature = "native")]
mod baked;
mod look;
#[cfg(feature = "native")]
mod room;
#[cfg(feature = "native")]
mod shown;

use dear_imgui_rs::{Key, Ui};

use super::hand::Hand;
use super::{land, parts};
use crate::app::App;
use crate::app::level_tab::LevelTab;
use crate::app::light_hand::placement;
use crate::app::lighting::{self, LightKind, Row, Switch};
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
#[cfg(feature = "native")]
use crate::play::look::Group;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::{Cx, Pane, Place, Status};

const NO_GAME: &str = if cfg!(feature = "native") {
    "Play the level first: this turns the game's own lights off"
} else {
    "Not in the browser: this turns the lights of a running game off"
};
/// What Baked light says where no bake runs.
#[cfg(not(feature = "native"))]
const NO_BAKE: &str = "Not in the browser: a new bake. The level keeps the light it came with, and a map made here has its sun's and its sky's from the last time it was built";
/// What the ways the light is drawn say where no game draws the level: the
/// band's number, its id, its name, the pane that asks for it, and why.
#[cfg(not(feature = "native"))]
const NOT_DRAWN: [(usize, &str, &str, Option<&str>, &str); 4] = [
    (7, "light-maps", "How the baked light is drawn", Some("bounce"), "Not in the browser: these are numbers of the game's picture. The page's own has the baked light as it was stored"),
    (8, "light-compare", "Compare two looks", None, "Not in the browser: a look is a set of the game's picture's numbers"),
    (9, "light-room", "The light of a room", None, "Not in the browser: a room's light is read from a running game"),
    (10, "light-rest", "Everything else", Some("more"), "Not in the browser: these are numbers of the game's picture"),
];

/// `n` of `one`, in words: "1 place", "6 places".
fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// What a light is, in a word or two.
fn kind_words(row: &Row) -> &'static str {
    match row.kind() {
        LightKind::Placed if row.cone.is_some() => "Spot",
        LightKind::Placed => "Point",
        LightKind::Tag => "A light to place",
        LightKind::Emitter => "Glow",
        LightKind::Sun => "The sky's",
    }
}

fn told(app: &mut App, done: Result<(), String>) {
    if let Err(why) = done {
        app.error(why);
    }
}

pub(super) struct Light {
    /// The picked one or the next, its light, when it shines, its flare, who
    /// uses it, what is baked, and all there is. Then the ways it is drawn:
    /// the baked light, two looks to compare, one room, and the rest.
    open: [bool; 11],
    looks: look::Looks,
    #[cfg(feature = "native")]
    baked: baked::Baked,
    #[cfg(feature = "native")]
    shown: shown::Shown,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            open: std::array::from_fn(|n| n < 7),
            looks: Default::default(),
            #[cfg(feature = "native")]
            baked: Default::default(),
            #[cfg(feature = "native")]
            shown: Default::default(),
        }
    }
}

impl Light {
    fn picked(&mut self, cx: &mut Cx<'_, '_>, row: &Row) {
        let ui = cx.ui;
        let [picked, light, shines, flare, used, ..] = &mut self.open;
        form::band(ui, "light-picked", &row.name, kind_words(row), picked);
        if *picked {
            self.looks.which(cx, row);
        }
        if let Some(why) = &row.read_only {
            land::say(ui, Level::Info, why);
            return;
        }
        form::band(ui, "light-light", "Light", "", light);
        if *light {
            self.looks.numbers(cx, row);
        }
        if row.kind() == LightKind::Sun {
            land::say(ui, Level::Info, "Where the sun stands and the time of day are Sky's");
            return;
        }
        form::band(ui, "light-shines", "When it shines", "", shines);
        if *shines {
            look::shines(cx, row);
        }
        form::band(ui, "light-flare", "Bloom and flare", "", flare);
        if *flare {
            self.looks.flare(cx, row);
        }
        if row.placed > 0 {
            form::band(ui, "light-used", "Used by", &many(row.placed, "place"), used);
            if *used {
                all::users(cx, row);
            }
        }
    }

    /// The band `n` of [`Light::open`]: one that was asked for opens and comes
    /// into view. Whether it is open.
    fn band(&mut self, ui: &Ui, n: usize, id: &str, words: &str, asked: bool) -> bool {
        if asked {
            self.open[n] = true;
            ui.set_scroll_here_y(0.0);
        }
        form::band(ui, id, words, "", &mut self.open[n]);
        self.open[n]
    }

    /// How the light is drawn: the renderer's own numbers, two looks beside
    /// each other, and one room.
    #[cfg(feature = "native")]
    fn drawn(&mut self, cx: &mut Cx<'_, '_>, want: Option<&'static str>) {
        let ui = cx.ui;
        if self.band(ui, 7, "light-maps", "How the baked light is drawn", want == Some("bounce")) {
            shown::numbers(cx, Group::Lightmaps);
        }
        if self.band(ui, 8, "light-compare", "Compare two looks", false) {
            self.shown.compare(cx);
        }
        if self.band(ui, 9, "light-room", "The light of a room", false) {
            room::draw(cx);
        }
        if self.band(ui, 10, "light-rest", "Everything else", want == Some("more")) {
            shown::numbers(cx, Group::Other);
        }
    }

    /// Where each way would be, why it is not here.
    #[cfg(not(feature = "native"))]
    fn drawn(&mut self, cx: &mut Cx<'_, '_>, want: Option<&'static str>) {
        let ui = cx.ui;
        for (n, id, words, asked, why) in NOT_DRAWN {
            if self.band(ui, n, id, words, asked.is_some() && want == asked) {
                land::say(ui, Level::Info, why);
            }
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.app.session.is_open() {
            feedback::empty(ui, "light-off", Icon::Light, "No level is open", "Open one to light it", None, cx.room);
            return;
        }
        if let Some(said) = cx.app.lighting_tool.said.clone() {
            land::say(ui, Level::Info, &said);
        }
        match cx.app.light_picked().cloned() {
            Some(row) => self.picked(cx, &row),
            None => {
                let kind = if cx.app.lighting_tool.next.spot { "Spot" } else { "Point" };
                form::band(ui, "light-picked", "The next light", kind, &mut self.open[0]);
                if self.open[0] {
                    self.looks.next(cx);
                }
            }
        }
        let want = cx.app.env_tab.take(LevelTab::Lighting);
        if self.band(ui, 5, "light-baked", "Baked light", want == Some("bake")) {
            #[cfg(not(feature = "native"))]
            land::say(ui, Level::Info, NO_BAKE);
            #[cfg(feature = "native")]
            self.baked.draw(cx);
            #[cfg(feature = "native")]
            baked::several(cx);
        }
        self.drawn(cx, want);
        let n = cx.app.lighting_tool.rows.len();
        form::band(ui, "light-all", "In this level", &n.to_string(), &mut self.open[6]);
        if self.open[6] {
            all::list(cx);
        }
    }
}

/// A point or a spot: what the next press puts down.
fn kinds(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let next = &mut cx.app.lighting_tool.next;
    let own = next.like.is_none();
    let mut asked = None;
    for (spot, id, icon, name, does) in [
        (false, "light-point", Icon::Light, "Point", "Shines every way. Press on a wall, the ground or a ceiling: it goes just off it"),
        (true, "light-spot", Icon::Spot, "Spot", "Shines in a cone. Press on what it should light: it goes above that, and shines down"),
    ] {
        if spot {
            bar::next(ui);
        }
        if Tool::new(id, icon, name, does).on(own && next.spot == spot).show(ui) {
            asked = Some(spot);
        }
    }
    if let Some(spot) = asked {
        (next.spot, next.like) = (spot, None);
        // The pane is of what comes next.
        cx.app.light_pick(None);
    }
}

/// The picked light alone, or without it, in the running game.
fn switches(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let row = cx.app.light_picked().cloned();
    let tool = &cx.app.lighting_tool;
    let (solo, muted) = (tool.solo.is_some(), !tool.muted.is_empty());
    let off = match &row {
        _ if cx.app.pairing.published.is_none() => Some(NO_GAME),
        None => Some("Pick a light first"),
        Some(r) if r.position.is_none() => Some("It has no place in the level to find it by"),
        Some(_) => None,
    };
    let does = "Turns every other light of the game off, to see what this one does";
    let (mut ask, mut back) = (None, false);
    if Tool::new("light-only", Icon::Show, "Only this light", does).switch(solo).off(off.filter(|_| !solo)).show(ui) {
        (ask, back) = (Some(Switch::Solo), solo);
    }
    bar::next(ui);
    let does = "Turns this light off in the game, to see the level without it";
    if Tool::new("light-without", Icon::Close, "Without this light", does).switch(muted).off(off.filter(|_| !muted)).show(ui) {
        (ask, back) = (Some(Switch::Mute), muted);
    }
    if back {
        cx.app.lighting_tool.all_on();
    } else if let Some(ask) = ask {
        cx.app.light_switch(ask);
    }
}

impl Hand for Light {
    fn tool(&self) -> WorldTool {
        WorldTool::Light
    }

    fn icon(&self) -> Icon {
        Icon::Light
    }

    fn name(&self) -> &'static str {
        "Light"
    }

    fn does(&self) -> &'static str {
        "Puts lights in the level, and changes how they shine"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        parts::snap(cx);
        bar::gap(ui);
        kinds(cx);
        bar::gap(ui);
        let on = cx.app.lighting_tool.selected.as_deref().and_then(placement);
        let off = on.is_none().then_some("Pick a light that was placed first");
        if Tool::new("light-copy", Icon::Duplicate, "Copy", "Another light like the picked one, beside it").off(off).show(ui)
            && let Some(i) = on
        {
            cx.app.light_copy(i);
        }
        bar::next(ui);
        if Tool::new("light-delete", Icon::Delete, "Remove", "Takes the picked light out of the level").key(Bound::Shell(Command::Delete)).off(off).show(ui)
            && let Some(i) = on
        {
            cx.app.light_remove(i);
        }
        bar::gap(ui);
        switches(cx);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("light", "Light", Icon::Light, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##light-pane", room, || self.draw(cx));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let row = app.light_picked()?;
        let reach = row.radius.map_or_else(|| kind_words(row).to_owned(), |r| format!("Reaches {r:.1} units"));
        Some((row.name.clone(), reach))
    }

    fn status(&self, app: &App) -> Status {
        let hint = match app.light_picked() {
            Some(r) if r.placed > 1 => {
                let does = "A change of its light changes all of them.";
                format!("{} is used in {}. {does}", r.name, many(r.placed, "place"))
            }
            Some(r) if r.placement.is_some() => "Drag its dot or its arrows to move it. A press on nothing puts another down.".to_owned(),
            _ => match app.light_next_off() {
                Some(_) => "Press a light to pick it. To put one down, pick a light of the level to use first.".to_owned(),
                None if app.lighting_tool.next.spot => "Press a light to pick it, or what a new spot should light.".to_owned(),
                None => "Press a light to pick it, or where a new one should be.".to_owned(),
            },
        };
        Status { hint, cells: Vec::new() }
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let held = cx.ui.is_mouse_down(dear_imgui_rs::MouseButton::Left);
        cx.app.light_frame(held);
        #[cfg(feature = "native")]
        if cx.ui.is_key_pressed(Key::Backslash) && !cx.ui.io().want_text_input() && !cx.app.pairing.input.captured() {
            self.shown.flip(cx);
        }
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        lighting::seal(cx.app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_is_called_by_what_it_is() {
        assert_eq!([many(1, "place"), many(6, "place")], ["1 place", "6 places"]);
        let placed = Row { kind: Some(LightKind::Placed), ..Row::default() };
        assert_eq!(kind_words(&placed), "Point");
        assert_eq!(kind_words(&Row { cone: Some(60.0), ..placed }), "Spot");
    }

    #[test]
    fn with_no_level_the_status_still_says_what_a_press_does() {
        let light = Light::default();
        assert!(light.facts(&App::new()).is_none());
        assert!(light.status(&App::new()).hint.starts_with("Press a light to pick it"));
    }
}
