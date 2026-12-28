//! The page's parts of History: an entry, a day, a save point, a thing
//! before and after, a value before and after and the strip of time.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::{State, states};
use crate::ui::kit::compare::text::{Pair, lines};
use crate::ui::kit::compare::waves::{Lane, WaveHit, waves};
use crate::ui::kit::compare::{Compare, Ghost, Sight, Way};
use crate::ui::kit::delta::Delta;
use crate::ui::kit::either::{Either, Face};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::moment::{self, Moment};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::when::{Tick, When};

/// What they hold.
pub(super) struct Past {
    sight: Sight,
    pair: Sight,
    open: BTreeSet<usize>,
    playing: Option<(usize, f32)>,
    at: usize,
    undone: bool,
    chosen: Option<usize>,
    peaks: Vec<[f32; 2]>,
}

impl Default for Past {
    fn default() -> Self {
        let peaks = (0..240).map(|n| n as f32 / 240.0).map(|k| (1.0 - k) * (0.4 + 0.6 * (k * 90.0).sin().abs())).map(|v| [-v, v]).collect();
        Self {
            sight: Sight::default(),
            pair: Sight::default(),
            open: BTreeSet::new(),
            playing: None,
            at: TICKS,
            undone: false,
            chosen: None,
            peaks,
        }
    }
}

const TICKS: usize = 24;
const SCRIPT: [(&str, &str); 9] = [
    ("rules \"Slayer\" 1", "rules \"Slayer\" 1"),
    ("type slayer", "type slayer"),
    ("uses slayer", "uses slayer"),
    ("", ""),
    ("settings {", "settings {"),
    ("    score_limit = 25", "    score_limit = 50"),
    ("    time_limit = 10", "    time_limit = 10"),
    ("    teams = no", "    teams = no"),
    ("}", "}"),
];

pub(super) fn draw(ui: &Ui, p: &mut Past) {
    states(ui, "kit-moments", |row| {
        row("Entry", &mut |state| {
            let entry = Moment {
                id: "kit-moment",
                tip: Tip::new("Battle rifle hits harder", "Shows what it changed"),
                note: "You, 14:32",
                picture: None,
                icon: Icon::Weapon,
                selected: state.on(),
                active: true,
                faint: state == State::Off,
                dot: (state == State::Changed).then_some(t::KEYFRAME),
            };
            entry.show(ui, 140.0);
        });
        row("Save point", &mut |state| {
            moment::point(ui, "kit-point", &Tip::new("Before the base", "Shows what came after it"), "16:10", state.on(), true, 140.0);
        });
    });
    ui.dummy([1.0, space::EDGE]);
    ui.group(|| {
        moment::day_head(ui, "kit-waiting", "Waiting for you", 2, true, 260.0);
        moment::day_head(ui, "kit-day", "Today", 14, false, 260.0);
        moment::sitting(ui, "09:12 to 11:40", 260.0);
    });
    ui.same_line_with_spacing(0.0, 2.0 * space::EDGE);
    ui.group(|| {
        for (n, (name, was, is, share)) in [("Damage", "18", "24", Some([0.36, 0.48])), ("Fires", "in bursts", "one at a time", None)].into_iter().enumerate() {
            let id = format!("kit-delta-{n}");
            if (Delta { id: &id, name, was, is, share, undone: p.undone && n == 0, off: None }).show(ui, 560.0) {
                p.undone = true;
            }
        }
        let faces = [Face { words: "24", note: "You, today 14:02", picture: None }, Face { words: "18", note: "How it was", picture: None }];
        if let Some(n) = (Either { id: "kit-either", name: "Damage", about: "Battle rifle", icon: Icon::Weapon, faces, chosen: p.chosen }).show(ui, 560.0) {
            p.chosen = Some(n);
        }
    });
    ui.dummy([1.0, space::EDGE]);

    crate::ui::kit::words::coloured(ui, t::LABEL, "Before and after: drag the line, wheel or + and - to go nearer, 0 for all of it");
    let sheet = icon::shown();
    let bounds = |[left, top]: [f32; 2], [right, bottom]: [f32; 2]| [left, top, right, bottom];
    let ghosts = [Ghost { name: "Crate", was: bounds([0.1, 0.3], [0.2, 0.5]), is: bounds([0.6, 0.4], [0.7, 0.6]) }];
    let mut compare = Compare {
        id: "kit-compare",
        tip: Tip::new("The icons, before and after", "Drag to see more of one"),
        names: ["Before", "After"],
        pictures: [sheet, sheet],
        missing: ["It was not there", "It is gone"],
        pixels: true,
        ghosts: &ghosts,
        way: Way::Line,
    };
    compare.show(ui, [440.0, 240.0], &mut p.sight);
    ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0] + 448.0, ui.cursor_screen_pos()[1] - 240.0]);
    (compare.id, compare.way, compare.pictures[0]) = ("kit-compare-beside", Way::Beside, None);
    compare.show(ui, [440.0, 240.0], &mut p.pair);
    ui.dummy([1.0, space::EDGE]);

    let lanes = [
        Lane { name: "Before", peaks: &p.peaks[..160], seconds: 0.8, missing: "" },
        Lane { name: "After", peaks: &p.peaks, seconds: 1.2, missing: "" },
    ];
    match waves(ui, "kit-waves", &lanes, p.playing, [440.0, 180.0]) {
        Some(WaveHit::Play(n, along)) => p.playing = Some((n, along)),
        Some(WaveHit::Stop) => p.playing = None,
        None => {}
    }
    ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0] + 448.0, ui.cursor_screen_pos()[1] - 180.0]);
    let pairs: Vec<Pair<'_>> = SCRIPT.iter().enumerate().map(|(n, (was, is))| Pair { was: Some((n + 1, was)), is: Some((n + 1, is)) }).collect();
    lines(ui, "kit-lines", ["Before", "After"], &pairs, true, &mut p.open, [440.0, 180.0]);
    ui.dummy([1.0, space::EDGE]);

    crate::ui::kit::words::coloured(ui, t::LABEL, "The strip of time: drag it, or Left and Right");
    let tick = |n: usize| {
        let day = match n {
            0 => "Yesterday",
            9 => "Today",
            _ => "",
        };
        Tick { much: (n * 7 % 10) as f32 / 10.0, day, point: n == 14 }
    };
    let said = |n: usize| [format!("Edit {}", n + 1), "You, 14:32".to_owned()];
    let strip = When { id: "kit-when", count: TICKS, tick: &tick, always: &[0, 9, 14], at: p.at, picked: Some(17), said: &said };
    if let Some(at) = strip.show(ui, 888.0) {
        p.at = at;
    }
}
