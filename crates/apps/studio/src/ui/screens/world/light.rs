//! Light (docs/apps/studio/lighting-editor.md): the lights of the level. The
//! picked one's look and the baked light are in the right pane. Without a
//! pick, the pane sets up the next light.

mod all;
#[cfg(feature = "native")]
mod baked;
mod look;
#[cfg(feature = "native")]
mod room;
#[cfg(feature = "native")]
mod shown;

#[cfg(feature = "native")]
use dear_imgui_rs::Key;

use super::hand::Hand;
use super::{land, mode, parts, properties};
use crate::app::App;
use crate::app::level_tab::LevelTab;
use crate::app::light_hand::placement;
use crate::app::lighting::{self, LightKind, Row, Switch};
use crate::app::rendered_bsp::ScenarioBsp;
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
#[cfg(feature = "native")]
use crate::play::look::Group;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cx, Pane, Place, Status};

const NO_GAME: &str = if cfg!(feature = "native") {
    "Play the level first: this turns the game's own lights off"
} else {
    "Not in the browser: this turns the lights of a running game off"
};
/// What Baked light says where no bake runs.
#[cfg(not(feature = "native"))]
const NO_BAKE: &str =
    "Not in the browser: a new bake. The level keeps the light it came with, and a map made here has its sun's and its sky's from the last time it was built";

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
    light_open: bool,
    shines_open: bool,
    flare_open: bool,
    bake_open: bool,
    used_open: bool,
    more_open: bool,
    browse_open: bool,
    glow_only: bool,
    draw_open: [bool; 4],
    looks: look::Looks,
    #[cfg(feature = "native")]
    baked: baked::Baked,
    #[cfg(feature = "native")]
    shown: shown::Shown,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            light_open: true,
            shines_open: true,
            flare_open: true,
            bake_open: true,
            used_open: false,
            more_open: false,
            browse_open: false,
            glow_only: false,
            draw_open: [false; 4],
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
        self.looks.which(cx, row);
        if let Some(why) = &row.read_only {
            land::say(ui, Level::Info, why);
            return;
        }
        form::band(ui, "light-light", "Light", "", &mut self.light_open);
        if self.light_open {
            self.looks.numbers(cx, row);
        }
        if row.kind() == LightKind::Sun {
            land::say(ui, Level::Info, "Where the sun stands and the time of day are Sky's");
            return;
        }
        form::band(ui, "light-shines", "When it shines", "", &mut self.shines_open);
        if self.shines_open {
            look::shines(cx, row);
        }
        form::band(ui, "light-flare", "Bloom and flare", "", &mut self.flare_open);
        if self.flare_open {
            self.looks.flare(cx, row);
        }
    }

    /// Renderer controls are available on request, below the light itself.
    fn drawn(&mut self, cx: &mut Cx<'_, '_>, want: Option<&'static str>) {
        let ui = cx.ui;
        let sections = [
            ("light-maps", "How baked light is drawn", Some("bounce")),
            ("light-compare", "Compare two looks", None),
            ("light-room", "Room lighting", None),
            ("light-rest", "Other renderer settings", Some("more")),
        ];
        for (n, (id, name, request)) in sections.into_iter().enumerate() {
            if request.is_some() && want == request {
                self.draw_open[n] = true;
                ui.set_scroll_here_y(0.0);
            }
            form::band(ui, id, name, "", &mut self.draw_open[n]);
            if self.draw_open[n] {
                #[cfg(feature = "native")]
                match n {
                    0 => shown::numbers(cx, Group::Lightmaps),
                    1 => self.shown.compare(cx),
                    2 => room::draw(cx),
                    _ => shown::numbers(cx, Group::Other),
                }
                #[cfg(not(feature = "native"))]
                land::say(ui, Level::Info, "Open the level in Studio to edit these renderer settings.");
            }
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.app.session.is_open() {
            let act = ("Open a level", "Choose a level to add lights to", mode::levels_key());
            if feedback::empty_keyed(ui, "light-off", Icon::Light, "No level is open", "", Some(act), cx.room) {
                mode::to_levels(cx);
            }
            return;
        }
        if let Some(said) = cx.app.lighting_tool.said.clone() {
            land::say(ui, Level::Info, &said);
        }

        let row = cx.app.light_picked().cloned();
        if let Some(row) = &row {
            self.picked(cx, row);
        } else {
            self.looks.next(cx);
        }

        let want = cx.app.env_tab.take(LevelTab::Lighting);
        if want == Some("bake") {
            self.bake_open = true;
            ui.set_scroll_here_y(0.0);
        }
        let note = if cx.app.session.is_custom() { "" } else { "Retail" };
        form::band_with(ui, "light-baked", "Baked light", note, &mut self.bake_open, size::TOOL, || {
            if Tool::new("#light-more", Icon::More, "More light settings", "Browse lights, compare looks and adjust the renderer")
                .switch(self.more_open).show(ui)
            {
                self.more_open = !self.more_open;
            }
        });
        if self.bake_open {
            let area = show_bake_area(cx);
            #[cfg(not(feature = "native"))]
            {
                let _ = area;
                land::say(ui, Level::Info, NO_BAKE);
            }
            #[cfg(feature = "native")]
            self.baked.draw(cx, area);
        }
        if let Some(row) = row.as_ref().filter(|row| row.placed > 0) {
            form::band(ui, "light-used", "Used by", &many(row.placed, "place"), &mut self.used_open);
            if self.used_open {
                all::users(cx, row);
            }
        }

        if matches!(want, Some("bounce" | "more")) {
            self.more_open = true;
        }
        if self.more_open {
            if let Some(row) = &row {
                look::actions(cx, row);
            }
            switch(cx, Switch::Mute);
            let title = if self.glow_only { "Glowing surfaces" } else { "Browse lights" };
            form::band(ui, "light-all", title, "", &mut self.browse_open);
            if self.browse_open {
                all::list(cx, self.glow_only);
            }
            #[cfg(feature = "native")]
            baked::several(cx);
            self.drawn(cx, want);
        }
    }
}

fn show_bake_area(cx: &mut Cx<'_, '_>) -> Option<u16> {
    let current = cx.app.bsp_now();
    let structures = cx.app.scenario_bsps();
    let bsp = bake_area(current, &structures)?;
    let faces =
        structures.iter().find(|row| row.index == bsp).and_then(|row| cx.app.bsp_groups().iter().find(|group| group.tag == row.tag).map(|group| group.faces()));
    let area = cx.app.areas.rendered.name_of(bsp);
    let value = match faces {
        Some(faces) => format!("{area} · {}", geometry_edit::areas::faces_label(faces)),
        None => area,
    };
    properties::shown(cx.ui, "light-bake-bsp", Tip::new("Area", "The BSP shown in the picture and its structure faces"), &value);
    Some(bsp)
}

/// Use the BSP in the picture. A level with a single BSP needs no picker.
fn bake_area(current: Option<u16>, structures: &[ScenarioBsp]) -> Option<u16> {
    current
        .filter(|bsp| structures.is_empty() || structures.iter().any(|row| row.index == *bsp))
        .or_else(|| if let [bsp] = structures { Some(bsp.index) } else { None })
}

/// Point and Spot set the next placement. Glow browses emissive surfaces.
fn kinds(cx: &mut Cx<'_, '_>, glow: &mut bool) -> bool {
    let next = &mut cx.app.lighting_tool.next;
    let on = if *glow { 2 } else if next.like.is_some() { usize::MAX } else { usize::from(next.spot) };
    let kinds = [
        ("Point", "Shines in every direction"),
        ("Spot", "Shines in a cone"),
        ("Glow", "Browses the level’s glowing surfaces"),
    ];
    let ids = ["light-kind-0", "light-kind-1", "light-glow-browse"];
    let wide = tabs::switch_width(cx.ui, &[kinds[1]; 3]);
    match tabs::named_choices(cx.ui, "light-kind", &ids, &kinds, &[], on, Some(wide)) {
        Some(2) => *glow = !*glow,
        Some(n) => {
            *glow = false;
            (next.spot, next.like) = (n == 1, None);
            cx.app.light_pick(None);
        }
        None => return false,
    }
    *glow
}

/// The picked light alone, or without it, in the running game.
fn switch(cx: &mut Cx<'_, '_>, what: Switch) {
    let row = cx.app.light_picked();
    let tool = &cx.app.lighting_tool;
    let off = match row {
        _ if cx.app.pairing.published.is_none() => Some(NO_GAME),
        None => Some("Pick a light first"),
        Some(row) if row.position.is_none() => Some("This light has no position in the level"),
        Some(_) => None,
    };
    let (mut on, id, name, does) = match what {
        Switch::Solo => (tool.solo.is_some(), "light-only", "Only this light", "Turns every other light off in the game"),
        Switch::Mute => (!tool.muted.is_empty(), "light-without", "Without this light", "Turns the picked light off in the game"),
    };
    let tip = Tip::new(name, does);
    let off = off.filter(|_| !on);
    if button::check(cx.ui, id, &tip, &mut on, false, off) {
        if on {
            cx.app.light_switch(what);
        } else {
            cx.app.lighting_tool.all_on();
        }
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
        if kinds(cx, &mut self.glow_only) {
            self.more_open = true;
            self.browse_open = true;
        }
        bar::gap(ui);
        switch(cx, Switch::Solo);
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
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("light", "Light", Icon::Light, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        land::inspector(ui, "##light-pane", room, || self.draw(cx));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let row = app.light_picked()?;
        let detail = match row.radius {
            Some(radius) if row.kind() != LightKind::Sun => format!("Reaches {radius:.1} units"),
            _ => row.bsp.map_or_else(|| kind_words(row).to_owned(), |bsp| app.areas.rendered.name_of(bsp)),
        };
        Some((row.name.clone(), detail))
    }

    fn status(&self, app: &App) -> Status {
        let hint = match app.light_picked().filter(|_| app.session.is_open()) {
            Some(row) if row.placed > 1 => format!("{} is used in {} places. A change here changes all of them.", row.name, row.placed),
            Some(row) if row.placement.is_some() => "Drag the light or its arrows to move it.".to_owned(),
            _ => String::new(),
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
    fn light_bake_targets_the_shown_bsp_even_if_other_areas_have_bakes() {
        let area = |index| ScenarioBsp { index, tag: map::TagId(u32::from(index)), name: String::new(), bounds: None };
        let structures = [area(0), area(3)];
        assert_eq!(bake_area(Some(3), &structures), Some(3));
        assert_eq!(bake_area(Some(0), &structures), Some(0));
        assert_eq!(bake_area(None, &structures), None);
        assert_eq!(bake_area(Some(2), &structures), None);
        assert_eq!(bake_area(None, &structures[1..]), Some(3));
    }

    #[test]
    fn a_light_is_called_by_what_it_is() {
        assert_eq!([many(1, "place"), many(6, "place")], ["1 place", "6 places"]);
        let placed = Row { kind: Some(LightKind::Placed), ..Row::default() };
        assert_eq!(kind_words(&placed), "Point");
        assert_eq!(kind_words(&Row { cone: Some(60.0), ..placed }), "Spot");
    }

    #[test]
    fn light_without_a_level_leaves_the_open_action_to_the_pane() {
        let light = Light::default();
        assert!(light.facts(&App::new()).is_none());
        assert!(light.status(&App::new()).hint.is_empty());
    }
}
