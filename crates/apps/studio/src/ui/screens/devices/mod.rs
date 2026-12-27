//! Tools > Devices (docs/apps/studio/design/devices.md): the game on a phone,
//! an Apple TV, a Quest or an Xbox. The pane at the left picks the device,
//! the document has its steps in order ([`steps`]), the pane at the right
//! what this Mac has to send ([`content`]), and the one at the foot what the
//! job says ([`log`]).
//!
//! The job is the app's (`device_build`), so a page or a device picked never
//! stops it; `device.build` and `devices.list` work on the same one.
//! [`plan`] says what is next and what a step would run, and [`status`]
//! reads the checkout and the tools it needs.

mod content;
mod log;
mod plan;
mod signing;
mod status;
mod steps;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use dear_imgui_rs::{Key, Ui};
use host_shell::words::fixed;

use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::device_build::{self, State, Target};
use crate::device_discovery;
use crate::theme::DeviceMark;
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::lines::Pick;
use crate::ui::kit::portrait::{self, Portrait};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
use crate::ui::kit::words::paragraph;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

use plan::{Choices, DETAILS, LABELS, PLATFORMS, STEPS, TOOLS, clock};

/// How wide the pane of devices starts, and a drawing in it.
const RAIL_W: f32 = 280.0;
const DRAWN_W: f32 = 64.0;

/// Who makes them: the name, the mark's owner, the mark, and which of
/// [`PLATFORMS`] are theirs.
const MAKERS: [(&str, &str, DeviceMark, &[usize]); 3] = [
    ("Apple", "Apple Inc.", DeviceMark::Apple, &[0, 1]),
    ("Meta Quest", "Meta Platforms, Inc.", DeviceMark::Meta, &[2, 3]),
    ("Xbox", "Microsoft Corporation", DeviceMark::Xbox, &[4]),
];

/// The key of each of [`PLATFORMS`].
const PICKS: [(Key, &str); 5] = [(Key::Key1, "1"), (Key::Key2, "2"), (Key::Key3, "3"), (Key::Key4, "4"), (Key::Key5, "5")];

fn portrait_of(target: Target) -> Portrait {
    match target {
        Target::Ios => Portrait::Mobile,
        Target::Tvos => Portrait::Television,
        Target::Quest => Portrait::Headset,
        Target::QuestViewer => Portrait::Viewer,
        Target::Xbox => Portrait::Console,
    }
}

/// The page in front, one of it, over whatever was there, which stays as it
/// was (docs/apps/studio/frame.md, "Pages and focus").
pub(in crate::ui) fn open(app: &mut App) {
    if app.front_page() == Page::Link(LinkPage::Devices) {
        return;
    }
    if app.pairing.input.captured() && !app.game_window.popped() {
        app.pairing.input.request_release();
    }
    app.dispatch(Action::OpenPage(LinkPage::Devices.key().into()));
}

/// A row of the document.
fn prop<'a>(id: &'a str, tip: Tip<'a>) -> Property<'a> {
    Property { id, tip, fixed: true, ..Property::default() }
}

/// A row that says something and changes nothing.
fn fact(ui: &Ui, id: &str, name: &str, does: &str, value: &str) {
    prop(id, Tip::new(name, does)).form(ui, |w, _| {
        let [x, y] = ui.cursor_screen_pos();
        text(ui, &crate::theme::paint(), x, y, size::FIELD, w, t::TEXT, value);
        ui.dummy([w, size::FIELD]);
    });
}

/// A line of the document in words: dim where `level` is `None`, else a
/// message.
fn said(ui: &Ui, level: Option<Level>, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let width = room.min(size::FORM_LABEL_W + size::FORM_W).max(40.0);
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    ui.group(|| match level {
        None => paragraph(ui, words, t::DIM, width),
        Some(level) => feedback::explain(ui, level, words, width),
    });
    end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
}

fn copied(ui: &Ui, words: &str) {
    crate::ui::console::copy_text(ui, words);
    crate::ui::toast::push("Copied");
}

#[derive(Default)]
pub(in crate::ui) struct Devices {
    with: Choices,
    /// Each section as it was left, the steps and then the others under
    /// More; `None` follows how the step stands ([`steps`]).
    open: [Option<bool>; STEPS.len() + TOOLS.len()],
    /// The groups of the pane at the right that are folded.
    folded: HashSet<String>,
    /// The next frame reads the state of the checkout again.
    fresh: bool,
    /// The last frame it was drawn in.
    seen: usize,
    /// The lines of the log that are picked.
    pick: Pick,
}

impl Devices {
    /// What is done once a frame, by whichever of its parts is drawn first.
    fn turn(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if now == self.seen {
            return;
        }
        let opened = self.with.checkout.is_none() || now != self.seen + 1;
        self.seen = now;
        if let Some(target) = cx.app.device_build.open_target.take() {
            self.with.select(target);
        }
        if opened {
            self.with.checkout = Some(device_build::checkout());
            self.with.error = None;
        }
        cx.app.device_build.scan.poll();
        self.with.signing.tick();
        // The first look starts when the page opens; tests never run xcrun.
        let job = &cx.app.device_build;
        if !cfg!(test) && !job.busy() && job.scan.found.is_none() && !job.scan.scanning() {
            device_discovery::refresh(cx.app);
        }
        let fresh = std::mem::take(&mut self.fresh) || opened;
        self.with.probe.refresh(self.with.root().as_deref(), &cx.app.device_build, fresh);
    }

    /// Look for devices, discs and maps again.
    fn look(&mut self, app: &mut App) {
        device_discovery::refresh(app);
        self.fresh = true;
    }

    fn stop(&mut self, app: &mut App) {
        self.with.error = app.device_build.cancel().err();
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !super::model::free(ui) || io.key_ctrl() || io.key_super() || io.key_alt() {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        if let Some(n) = PICKS.iter().position(|(key, _)| pressed(*key))
            && n != self.with.platform
        {
            self.with.select(PLATFORMS[n]);
        }
        if pressed(Key::N) {
            self.next(cx);
        }
        if pressed(Key::R) && !cx.app.device_build.scan.scanning() {
            self.look(cx.app);
        }
    }

    /// The devices, by who makes them.
    fn rail(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &*cx.app);
        let job = &app.device_build;
        let mut to = None;
        scroll(ui, "##device-rail", cx.room, || {
            for (maker, owner, mark, theirs) in MAKERS {
                portrait::maker(ui, &cx.studio.fonts, mark, maker, owner);
                for &n in theirs {
                    let target = PLATFORMS[n];
                    let link = self.with.link(app, target);
                    let running = job.busy() && job.target == target;
                    let note = if running {
                        format!("Running for {}", clock(job.elapsed_s()))
                    } else if link.ready {
                        self.with.on_it(app, target).0
                    } else {
                        link.words.clone()
                    };
                    let next = self.with.next_step(app, target).0.map_or("", |s| s.next_words());
                    let about = format!("{}. {}. Next: {next}", link.words, self.with.on_it(app, target).0);
                    let id = format!("device-target-{n}");
                    let [x, y] = ui.cursor_screen_pos();
                    let width = ui.content_region_avail()[0] - 2.0 * space::ICON;
                    ui.set_cursor_screen_pos([x + space::ICON, y]);
                    let selected = n == self.with.platform;
                    let card = Card {
                        id: &id,
                        tip: Tip::new(LABELS[n], DETAILS[n]).note(&about).key(Bound::Own(PICKS[n].1)),
                        note: &note,
                        picture: None,
                        icon: Icon::Device,
                        selected,
                        off: None,
                    };
                    let on = card.drawn(ui, width, DRAWN_W, |at, room| portrait::draw(ui, portrait_of(target), at, room, selected));
                    if on.clicked {
                        to = Some(target);
                    }
                    if running {
                        ui.set_cursor_screen_pos([on.min[0], on.max[1] - 3.0]);
                        feedback::progress(ui, width, None);
                    }
                    end_at(ui, [x, on.max[1] + space::ICON]);
                }
            }
        });
        if let Some(to) = to
            && to != self.with.target()
        {
            self.with.select(to);
        }
    }
}

impl Screen for Devices {
    fn id(&self) -> &'static str {
        "devices"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Devices)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new("devices", "Devices", Icon::Device, Place::Left).size(RAIL_W)];
        if self.with.target().takes_iso(device_build::Action::Build) {
            panes.push(Pane::new("found", fixed("On this Mac"), Icon::Disc, Place::Right));
        }
        if app.device_build.state != State::Idle {
            panes.push(Pane::new("log", "Job log", Icon::Console, Place::Foot));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("devices"),
            Place::Right => Some("found"),
            Place::Foot => Some("log"),
            Place::Below => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let job = &app.device_build;
        match id {
            "found" => job.scan.found.as_ref().map(|f| f.content.len()).filter(|n| *n > 0).map(|n| n.to_string()),
            "log" => job.busy().then(|| clock(job.elapsed_s())),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.turn(cx);
        self.keys(cx);
        match id {
            "devices" => self.rail(cx),
            "found" => self.found_pane(cx),
            _ => self.log_pane(cx),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.turn(cx);
        let ui = cx.ui;
        let (words, does, off) = self.next_button(cx);
        if Tool::new("device-next", Icon::Play, words, does).key(Bound::Own("N")).off(off.as_deref()).show(ui) {
            self.next(cx);
        }
        bar::next(ui);
        let off = (!cx.app.device_build.busy()).then_some("No job is running");
        if Tool::new("device-stop", Icon::Stop, "Stop", "Ends the job. What it has done so far stays").off(off).show(ui) {
            self.stop(cx.app);
        }
        bar::gap(ui);
        let off = cx.app.device_build.scan.scanning().then_some("It is looking");
        let does = "Looks for paired devices, consoles, disc images and maps";
        if Tool::new("device-refresh", Icon::Refresh, "Look again", does).key(Bound::Own("R")).off(off).show(ui) {
            self.look(cx.app);
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.turn(cx);
        self.keys(cx);
        self.steps(cx);
        self.with.signing.android_dialog(cx.ui);
    }

    fn status(&self, app: &App) -> Status {
        let job = &app.device_build;
        let hint = match self.with.next_step(app, self.with.target()) {
            _ if job.busy() => "The job goes on when you leave the page".to_owned(),
            (Some(step), false) => format!("Next: {}", step.next_words()),
            (Some(step), true) => format!("Next: {}, once the device is there", step.next_words()),
            (None, _) => String::new(),
        };
        let mut cells = Vec::new();
        if job.state != State::Idle {
            cells.push(Cell { id: "job", words: log::told(job), does: "The last job. A press shows its log", acts: true });
        }
        if let Some((head, _)) = &self.with.probe.head {
            cells.push(Cell { id: "commit", words: format!("Commit {head}"), does: "The checkout's last commit, which a build is made from", acts: false });
        }
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "job" {
            cx.show_pane("log");
        }
    }
}
