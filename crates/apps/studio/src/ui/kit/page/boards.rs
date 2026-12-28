//! The page's node graph, timeline and stage, small ones that can be tried: they
//! do what the parts answer, as a screen does.

use dear_imgui_rs::Ui;

use crate::ui::kit::chart::{Bar, Chart, Rule};
use crate::ui::kit::plot::{Level, Plot, Point};
use crate::ui::kit::curve::CurveField;
use crate::ui::kit::field::Change;
use crate::ui::kit::easel::{self, Easel, Mark};
use crate::ui::kit::graph::{self, Canvas, Dot, End, Node, Now, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::inset::Inset;
use crate::ui::kit::marks::{Arms, Health, Joint, Mesh, Over};
use crate::ui::kit::pads::{self, Pad};
use crate::ui::kit::piece::PieceCard;
use crate::ui::kit::stage::{Stage, StageHit};
use crate::ui::kit::sweep::{Grip, Place, Sweep};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::timeline::{self, Clip, Clock, Key, Span, Timeline, Track, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, wire::{COLOUR, NUMBER}};

/// What they hold.
pub(super) struct Boards {
    view: View,
    /// The nodes: a number, their name and their place.
    nodes: Vec<(u32, String, [f32; 2])>,
    wires: Vec<(End, End, Vec<[i32; 2]>)>,
    amount: f32,
    span: Span,
    clips: Vec<(u32, [f32; 2])>,
    keys: Vec<Key>,
    /// The keys put on the plain track.
    beats: Vec<Key>,
    open: bool,
    muted: bool,
    high: f32,
    range: Option<[f32; 2]>,
    /// How the stage is turned, how near, and where it was last clicked.
    turn: [f32; 2],
    near: f32,
    at: Option<[f32; 2]>,
    /// The curve's value, what it was as the drag began, and whether it is
    /// open.
    size: f32,
    size_was: Option<f32>,
    size_open: bool,
    bare: Span,
    /// The flat picture, and the pixel it was last pressed on.
    flat: easel::View,
    pixel: Option<[f32; 2]>,
    /// The bar picked in the strip.
    bar: Option<u64>,
    /// The button picked on the controllers.
    pad: Option<usize>,
    point: Option<usize>,
    /// A sound: its waveform's columns, where its bar starts, and its look.
    wave: Vec<[f32; 2]>,
    sound_at: f32,
    sound: Span,
    /// A day: the hours a colour has keys at.
    day: Span,
    match_hour: Option<i32>,
    weights: crate::ui::kit::weight::Scale,
    weight: u32,
    hours: Vec<Key>,
    /// Which of the two pictures is the large one, and how the small one is
    /// turned.
    other: bool,
    round: f32,
    /// Where the line between two pictures stands, whether it is held, and
    /// the card picked under them.
    line: f32,
    line_held: bool,
    level: f32,
    level_held: bool,
    piece: usize,
    /// What a camera passes, the one picked, how far on it is and the drag.
    places: Vec<Place>,
    place: Option<usize>,
    on_way: f32,
    grip: Grip,
}

const fn end(node: u32, row: usize, gives: bool) -> End {
    End { node, row, gives }
}

impl Default for Boards {
    fn default() -> Self {
        let node = |id, name: &str, at| (id, name.to_owned(), at);
        Self {
            view: View::default(),
            nodes: vec![node(1, "Paint", [0.0, 0.0]), node(2, "Scratches", [208.0, 56.0]), node(3, "Surface", [416.0, 24.0])],
            wires: vec![(end(1, 0, true), end(2, 0, false), Vec::new())],
            amount: 0.7,
            span: Span::default(),
            clips: vec![(1, [0.0, 0.6]), (2, [0.1, 0.9]), (3, [0.0, 0.3])],
            keys: vec![Key { id: 1, at: 0.0, value: Some(0.2) }, Key { id: 2, at: 0.2, value: Some(0.9) }, Key { id: 3, at: 0.8, value: Some(0.1) }],
            beats: Vec::new(),
            open: true,
            muted: false,
            high: 60.0,
            range: None,
            turn: [0.0; 2],
            near: 1.0,
            at: None,
            size: 0.4,
            size_was: None,
            size_open: false,
            bare: Span::bare(),
            flat: easel::View::default(),
            pixel: None,
            bar: Some(70),
            pad: Some(5),
            point: Some(4),
            wave: (0..400).map(|n| n as f32 / 400.0).map(|t| (1.0 - t) * (0.4 + 0.5 * (t * 40.0).sin().abs())).map(|v| [-v, v]).collect(),
            sound_at: 0.0,
            line: 0.5,
            line_held: false,
            level: 0.8,
            level_held: false,
            piece: 0,
            places: (0..7).map(|n| (n as f32 * 30.0 - 90.0).to_radians()).map(|faces| Place { at: [-3.0 * faces.cos(), 1.0 - 3.0 * faces.sin()], faces, wrong: false }).collect(),
            place: Some(2),
            on_way: 3.0,
            grip: Grip::default(),
            sound: Span::sweeping(),
            day: Span::default(),
            match_hour: None,
            weights: Default::default(),
            weight: 150,
            hours: [6.5, 12.0, 18.5].into_iter().zip(1..).map(|(at, id)| Key { id, at, value: None }).collect(),
            other: false,
            round: 0.0,
        }
    }
}

/// A mesh in hand over the stage: a face of it picked, with arms to move it
/// by, rings beside it and a measure.
fn worked_on(ui: &Ui, over: &Over) {
    let round = [[0.3, 0.62], [0.42, 0.58], [0.46, 0.76], [0.33, 0.82]];
    let edges: Vec<_> = (0..4).map(|k| [round[k], round[(k + 1) % 4]]).chain([[round[0], [0.24, 0.7]], [[0.24, 0.7], round[3]]]).collect();
    over.mesh(ui, &Mesh { around: &[], edges: &edges, points: &round, picked_faces: &[round.to_vec()], picked_edges: &edges[..4], picked_points: &round[..1], near: Some(edges[4]) });
    over.arms(&Arms { at: [0.38, 0.7], ends: [Some([0.48, 0.66]), Some([0.34, 0.6]), Some([0.38, 0.52])], square: false }, Some(2));
    let ring = |r: [f32; 2]| (0..=24).map(|n| (n as f32 * std::f32::consts::TAU / 24.0).sin_cos()).map(|(s, c)| [0.9 + c * r[0], 0.8 + s * r[1]]).collect();
    over.rings(&[ring([0.05, 0.1]), ring([0.02, 0.1]), ring([0.05, 0.04])], None);
    let shape = |at: [f32; 2], r: [f32; 2]| (0..6).map(|n| [n, n + 1].map(|n| (n as f32 * std::f32::consts::TAU / 6.0).sin_cos()).map(|(s, c)| [at[0] + c * r[0], at[1] + s * r[1]])).collect::<Vec<_>>();
    over.lines(&shape([0.7, 0.86], [0.05, 0.08]), t::BUMP_BODY, true);
    over.lines(&shape([0.7, 0.86], [0.07, 0.11]), t::BUMP_SKIN, false);
    over.boxed([0.02, 0.82], [0.1, 0.94]);
    // The way something goes, the edge of what fades, and squares to pull it by.
    over.trace(&[Some([0.52, 0.1]), Some([0.6, 0.06]), Some([0.7, 0.05])], t::MARK, false);
    over.trace(&[Some([0.52, 0.18]), Some([0.6, 0.14]), Some([0.7, 0.13])], t::MARK, true);
    over.square([0.52, 0.14], false);
    over.square([0.7, 0.09], true);
    over.dashed(&[[[0.02, 0.76], [0.1, 0.76]], [[0.1, 0.76], [0.1, 0.8]]], t::MARK);
    over.dots(&[[0.02, 0.76], [0.1, 0.8]], t::MARK);
    over.measure(ui, [0.16, 0.92], [0.28, 0.9], "0.42 units");
}

impl Boards {
    fn canvas(&mut self, ui: &Ui, size: [f32; 2]) {
        let joined = |e: End| self.wires.iter().any(|w| w.0 == e || w.1 == e);
        let dot = |node, row, gives, name: &'static str, colour, now| Dot { name, does: "What it carries, and its value now", colour, joined: joined(end(node, row, gives)), now };
        let nodes: Vec<Node<'_>> = self
            .nodes
            .iter()
            .map(|(id, name, at)| {
                let (takes, gives) = match id {
                    1 => (vec![], vec![dot(1, 0, true, "Colour", COLOUR, Now::Nothing), dot(1, 1, true, "Alpha", NUMBER, Now::Nothing)]),
                    2 => (
                        vec![dot(2, 0, false, "Colour", COLOUR, Now::Colour([0.5; 3])), dot(2, 1, false, "Amount", NUMBER, Now::Number { value: self.amount, step: 0.01 })],
                        vec![dot(2, 0, true, "Colour", COLOUR, Now::Nothing)],
                    ),
                    _ => (vec![dot(3, 0, false, "Colour", COLOUR, Now::Colour([0.6, 0.5, 0.3])), dot(3, 1, false, "Gloss", NUMBER, Now::Words("0.50"))], vec![]),
                };
                let wrong = (*id == 3 && !joined(end(3, 0, false))).then_some("Nothing gives it a colour. Join one");
                let icon = [Icon::Picture, Icon::Paint, Icon::Colour][(*id as usize - 1).min(2)];
                Node { id: *id, at: *at, icon, name, does: "One of the page's nodes", picture: (*id == 1).then_some(None), screen: false, middle: false, takes, gives, wrong, off: false }
            })
            .collect();
        let wires: Vec<Wire<'_>> = self.wires.iter().map(|w| Wire { from: w.0, to: w.1, bends: &w.2, broken: false, words: "" }).collect();
        let colour = |e: End| nodes.iter().find(|n| n.id == e.node).and_then(|n| if e.gives { n.gives.get(e.row) } else { n.takes.get(e.row) }).map(|d| d.colour);
        let joins = |a: End, b: End| if a.node == b.node || colour(a) != colour(b) { Err("Those two do not go together".to_owned()) } else { Ok(()) };
        let hits = Canvas { id: "kit-graph", nodes: &nodes, wires: &wires, groups: &[], joins: &joins, off: None }.show(ui, size, &mut self.view);
        for hit in hits {
            match hit {
                graph::Hit::Moved { places, .. } => {
                    for (id, at) in places {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.0 == id) {
                            n.2 = at;
                        }
                    }
                }
                graph::Hit::Join { from, to, was } => {
                    self.wires.retain(|w| w.1 != to && Some(w.1) != was);
                    self.wires.push((from, to, Vec::new()));
                }
                graph::Hit::Cut(to) => self.wires.retain(|w| w.1 != to),
                graph::Hit::Bend { to, bends, .. } => {
                    if let Some(w) = self.wires.iter_mut().find(|w| w.1 == to) {
                        w.2 = bends;
                    }
                }
                graph::Hit::Number { value, .. } => self.amount = value.clamp(0.0, 1.0),
                graph::Hit::Name { node, name } => {
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.0 == node).filter(|_| !name.is_empty()) {
                        n.1 = name;
                    }
                }
                _ => {}
            }
        }
    }

    fn stage(&mut self, ui: &Ui, size: [f32; 2]) {
        let words = format!("Turned {:.2}, {:.2}; {:.0}% as near", self.turn[0], self.turn[1], self.near * 100.0);
        let tip = Tip::new("Stage", "Drag to turn it, wheel to go nearer");
        let from = ui.cursor_screen_pos();
        let StageHit { turn, nearer, at, .. } = Stage { id: "kit-stage", tip, picture: None, icon: Icon::Material, words: &words, busy: false }.show(ui, size);
        self.turn = [0, 1].map(|i| self.turn[i] + turn[i]);
        self.near *= nearer;
        self.at = at.or(self.at);
        let over = Over::new(from, size);
        over.outline(&[vec![[0.62, 0.3], [0.78, 0.36], [0.8, 0.62], [0.66, 0.7]]], false);
        over.bones(&[([0.2, 0.3], [0.32, 0.5])], &[[0.2, 0.3], [0.32, 0.5]]);
        let joint = |at, parent, moved| Joint { at: Some(at), parent, moved };
        let arm = [joint([0.08, 0.3], None, false), joint([0.12, 0.52], Some(0), true), joint([0.09, 0.74], Some(1), false)];
        over.skeleton(&arm, Some(1), None);
        over.handle([0.12, 0.52], [0.18, 0.56], false);
        over.held([0.09, 0.74]);
        over.points(ui, &[("turret".to_owned(), [0.45, 0.24]), ("driver".to_owned(), [0.5, 0.75])], Some("turret"));
        over.health(ui, &[
            Health { name: "hull", left: 0.8, points: "100", at: [0.5, 0.45], picked: false },
            Health { name: "wheel", left: 0.2, points: "6", at: [0.72, 0.5], picked: true },
        ]);
        over.hint(ui, "Click a part to hit it");
        worked_on(ui, &over);
        end_at(ui, [from[0], from[1] + size[1]]);
    }

    /// A curve's field, and the curve itself while it is open.
    fn curve(&mut self, ui: &Ui, size: [f32; 2]) {
        let line: Vec<[f32; 2]> = self.keys.iter().map(|k| [k.at / 0.8, k.value.unwrap_or(0.0)]).collect();
        let shown = format!("{:.2}", self.size);
        let tip = Tip::new("Size", "How big it is over its life");
        let field = CurveField { id: "kit-curve", tip, lines: &[line.clone()], strip: &[], shown: &shown, width: size[0], open: self.size_open, scales: true, change: Change::None, off: None };
        let hit = field.show(ui);
        self.size_open ^= hit.opened;
        if let Some(by) = hit.scaled {
            self.size = *self.size_was.get_or_insert(self.size) * by;
        }
        if hit.done {
            self.size_was = None;
        }
        if self.size_open {
            let keys = self.keys.iter().map(|k| Key { at: k.at / 0.8, ..*k }).collect();
            let tracks = [Track { id: 1, high: size[1], keys, lines: vec![line], name: "Size", ..Track::default() }];
            let room = [size[0], size[1] + t::size::RULER];
            Timeline { id: "kit-bare", length: 1.0, clock: Clock::Seconds, step: 0.0, tracks: &tracks, marks: &[], range: None, snap: true, takes: None, off: None }.show(ui, room, &mut self.bare);
        }
    }

    /// Ninety values: one marked, one past the top, and some missing.
    fn strip(&mut self, ui: &Ui, size: [f32; 2]) {
        let value = |id: u64| match id {
            40 => 19.0,
            70 => 48.0,
            _ => 7.0 + (id * 7 % 5) as f32 * 0.4,
        };
        let bars: Vec<Bar> = (0..90).map(|id| Bar { id, value: value(id), marked: id == 70, gap: id == 55 }).collect();
        let rules = [Rule { at: 16.7, name: "16.7 ms" }, Rule { at: 8.3, name: "8.3 ms" }];
        let does = "One bar a frame. Press one to pick it";
        let chart = Chart { id: "kit-chart", name: "Frames", does, bars: &bars, rules: &rules, top: 25.0, colour: ink::PICTURE, picks: true };
        self.bar = chart.show(ui, size, self.bar).picked.or(self.bar);
    }

    /// Both controllers: a button that was moved, one that waits for a
    /// press, and one with nothing on it.
    fn pads(&mut self, ui: &Ui, w: f32) {
        let pads: Vec<Pad<'_>> = [
            ("left_trigger", "Left trigger", "Grenade"),
            ("y", "Y", "Switch weapon"),
            ("left_stick", "Left stick", "Crouch"),
            ("x", "X", "Reload"),
            ("left_grip", "Left grip", "Hold the gun"),
            ("right_trigger", "Right trigger", "Fire"),
            ("b", "B", "Melee"),
            ("right_stick", "Right stick", "Zoom"),
            ("a", "A", "Jump"),
            ("right_grip", "Right grip", "Nothing"),
        ]
        .into_iter()
        .enumerate()
        .map(|(n, (input, name, words))| Pad { input, name, words, does: "Press it to pick it", picked: self.pad == Some(n), waits: n == 1, changed: n == 8, clash: n == 3, carries: (n < 9).then_some((input, words)) })
        .collect();
        let high = pads::high_in([w, 260.0], 160.0);
        let hit = pads::show(ui, "kit-pads", &pads, [w, high], &|n, _| Ok(format!("Puts it on {}", pads[n].name)));
        if let Some(n) = hit.pressed {
            self.pad = (self.pad != Some(n)).then_some(n);
        }
    }

    /// A line on its way up, how far off each point may be, and what else
    /// was measured beside it.
    fn plot(&mut self, ui: &Ui, size: [f32; 2]) {
        let points: Vec<Point> = [-1.8f32, -1.1, -0.4, -0.6, 0.3, 0.9, 1.1, 1.6].iter().enumerate().map(|(i, y)| Point { x: i as f32 + 1.0, y: *y, within: Some(0.5), marked: i == 3 }).collect();
        let others: Vec<[f32; 2]> = points.iter().flat_map(|p| [-0.7f32, 0.2, 0.8].map(|by| [p.x, p.y + by])).collect();
        let said = |i: usize| format!("Step {}: {:+.1}, give or take 0.5", i + 1, points[i].y);
        let level = Some(Level { at: 0.0, name: "Even" });
        let does = "One point a step. Press one to pick it";
        let plot = Plot { id: "kit-plot", name: "Reward", does, points: &points, others: &others, level, ends: None, value: &|v| format!("{v:+.1}"), said: &said, feet: ["Step 1", "Step 8"] };
        self.point = plot.show(ui, size, self.point).picked.or(self.point);
    }

    /// What a camera passes round someone, one of them picked.
    fn sweep(&mut self, ui: &Ui, size: [f32; 2]) {
        let said = |i: usize| format!("Place {i}");
        let now = self.places.get(self.on_way.round() as usize).copied();
        let does = "Drag a place to move it. The wheel goes on through them";
        let sweep = Sweep { id: "kit-sweep", name: "Round someone", does, places: &self.places, now, middle: "eyes", ways: "Ahead is right, up is up", said: &said };
        let hit = sweep.show(ui, size, self.place, &mut self.grip);
        self.place = hit.picked.unwrap_or(self.place);
        self.on_way = (self.on_way + hit.turned).clamp(0.0, 6.0);
        if let Some((n, at)) = hit.moved {
            self.places[n].at = at;
        }
    }

    /// A picture's place, with a brush on it and a part of it selected.
    fn flat(&mut self, ui: &Ui, size: [f32; 2]) {
        let tip = Tip::new("Flat picture", "The wheel zooms on the pointer");
        let edges = [[[8.0, 8.0], [40.0, 8.0]], [[40.0, 8.0], [40.0, 24.0]], [[40.0, 24.0], [8.0, 24.0]], [[8.0, 24.0], [8.0, 8.0]]];
        let (dots, one) = ([[48.0, 4.0], [58.0, 4.0], [58.0, 10.0]], [[48.0, 10.0]]);
        let sheet = Easel { id: "kit-flat", tip, picture: None, size: [64, 32], around: false, grid: Some(16.0) };
        let hit = sheet.show(ui, size, &mut self.flat, |hit| {
            let brush = Mark::Ring { at: if hit.touch.hovered { hit.at } else { [48.0, 16.0] }, across: 12.0, whole: 0.5 };
            let dots = [Mark::Dots { at: &dots, ink: t::LABEL, picked: false }, Mark::Dots { at: &one, ink: t::MARK, picked: true }];
            [Mark::Dashes(&edges), Mark::Corner { at: [8.0, 8.0], held: false }, brush].into_iter().chain(dots).collect()
        });
        if hit.touch.pressed && !hit.moving {
            self.pixel = Some(hit.at);
        }
    }

    /// Two pictures of one thing with a line between them.
    fn divided(&mut self, ui: &Ui, size: [f32; 2]) {
        let from = ui.cursor_screen_pos();
        let tip = Tip::new("Two ways to see it", "Drag the line to see more of one");
        let StageHit { touch, .. } = Stage { id: "kit-divided", tip, picture: None, icon: Icon::Picture, words: "", busy: false }.show(ui, size);
        let over = Over::new(from, size);
        let mouse = ui.io().mouse_pos();
        let near = touch.hovered && over.on_line(self.line, mouse);
        let on_level = touch.hovered && !near && over.on_level(self.level, mouse);
        self.line_held = touch.held && (self.line_held || touch.pressed && near);
        self.level_held = touch.held && !self.line_held && (self.level_held || touch.pressed && on_level);
        if self.level_held {
            self.level = over.down(mouse);
        }
        if self.line_held {
            self.line = over.along(mouse);
        }
        over.level(ui, self.level, "Bumps", on_level || self.level_held);
        over.divide(ui, self.line, ["Stretch", "Squares"], near || self.line_held);
        let _ = over.scale(ui, ["Coarse", "Sharp"], &[t::ERROR, t::LABEL, t::LINK]);
        Over::new(from, [size[0], size[1] - 32.0]).said(ui, Icon::Done, "Worn once");
        end_at(ui, [from[0], from[1] + size[1]]);
    }

    /// The pieces of a wrap, cut out of a picture that is not there.
    fn pieces(&mut self, ui: &Ui) {
        let strip = [[[0.0, 0.0], [60.0, 0.0], [60.0, 14.0]], [[0.0, 0.0], [60.0, 14.0], [0.0, 14.0]]];
        let fin = [[[0.0, 30.0], [18.0, 0.0], [36.0, 30.0]]];
        for (n, (name, faces, ends, words, ink, times)) in [
            ("Piece 1", &strip[..], [[0.0, 0.0], [60.0, 14.0]], "1.0\u{d7}", t::LABEL, 2),
            ("Piece 2", &fin[..], [[0.0, 0.0], [36.0, 30.0]], "0.6\u{d7}", t::ERROR, 1),
            ("Piece 3", &fin[..], [[0.0, 0.0], [36.0, 30.0]], "1.9\u{d7}", t::LINK, 1),
        ]
        .into_iter()
        .enumerate()
        {
            if n > 0 {
                ui.same_line_with_spacing(0.0, t::space::WORD);
            }
            let id = format!("kit-piece-{n}");
            let card = PieceCard { id: &id, tip: Tip::new(name, "A press picks it"), picture: None, size: [64, 32], faces, ends, words, ink, times, on: self.piece == n };
            if card.show(ui).clicked {
                self.piece = n;
            }
        }
    }

    /// Two tracks of sound: a drag across them picks a stretch.
    fn sound(&mut self, ui: &Ui, size: [f32; 2]) {
        let bar = |id, from: f32| {
            let wave = Some(timeline::Wave { over: [from, from + 0.7], columns: &self.wave, picture: None });
            Clip { id, from, to: from + 0.7, name: "door", does: "Drag its name to move it", colour: ink::SOUND, moves: id == 1, trims: [true; 2], fades: Some([0.0, 0.1]), wave, ..Clip::default() }
        };
        let tracks = [
            Track { id: 1, name: "Voice", does: "A track", under: "-3.0 dB", muted: Some(false), high: 64.0, clips: vec![bar(1, self.sound_at)], ..Track::default() },
            Track { id: 2, name: "Hum", does: "A track", under: "-12.0 dB", muted: Some(true), high: 64.0, clips: vec![bar(2, 0.2)], ..Track::default() },
        ];
        let line = Timeline { id: "kit-sound", length: 1.2, clock: Clock::Seconds, step: 0.0, tracks: &tracks, marks: &[], range: None, snap: true, takes: None, off: None };
        for hit in line.show(ui, size, &mut self.sound) {
            if let timeline::Hit::Moved { clips, .. } = hit {
                self.sound_at = clips.first().map_or(self.sound_at, |c| c.1);
            }
        }
    }

    /// A colour over a day, painted along its lane, with the hours it has
    /// keys at.
    fn day(&mut self, ui: &Ui, size: [f32; 2]) {
        let washes = [0.0, 6.5, 12.0, 18.5, 24.0].into_iter().zip(t::sample::HORIZON).collect();
        let tracks = [Track { id: 1, icon: Some(Icon::Sky), name: "Horizon", does: "Its colour over the day", washes, keys: self.hours.clone(), ..Track::default() }];
        let line = Timeline { id: "kit-hours", length: 24.0, clock: Clock::Hours, step: 1.0 / 60.0, tracks: &tracks, marks: &[], range: None, snap: true, takes: None, off: None };
        for hit in line.show(ui, size, &mut self.day) {
            match hit {
                timeline::Hit::KeysMoved { keys, .. } => {
                    for k in keys {
                        if let Some(own) = self.hours.iter_mut().find(|o| o.id == k.id) {
                            *own = k;
                        }
                    }
                }
                timeline::Hit::AddKey { at, value, .. } => {
                    let id = 1 + self.hours.iter().map(|k| k.id).max().unwrap_or(0);
                    self.hours.push(Key { id, at, value });
                }
                _ => {}
            }
        }
    }

    /// The second picture of a pair, with the button that makes it the large
    /// one.
    fn inset(&mut self, ui: &Ui, size: [f32; 2]) {
        let at = ui.cursor_screen_pos();
        let name = ["From outside", "From the level"][usize::from(self.other)];
        let words = format!("Turned {:.2}", self.round);
        let inset = Inset { id: "kit-inset", name, does: "The same from somewhere else. Drag to turn it", picture: None, words: &words, key: Bound::None };
        let hit = inset.show(ui, at, size);
        inset.paint(ui, at, size);
        self.other ^= hit.swapped;
        self.round += hit.stage.turn[0];
        end_at(ui, [at[0], at[1] + size[1]]);
    }

    fn time(&mut self, ui: &Ui, size: [f32; 2]) {
        let clip = |id: u32, name: &'static str, colour| {
            let [from, to] = self.clips.iter().find(|c| c.0 == id).map_or([0.0; 2], |c| c.1);
            Clip { id, from, to, name, does: "One of the page's bars", colour, moves: true, trims: [true; 2], fades: (id == 1).then_some([0.0, 0.1]), spread: (id == 2).then_some([from - 0.05, from + 0.05]), ..Clip::default() }
        };
        let mut tracks = vec![
            Track { id: 1, icon: Some(Icon::Sound), name: "fire_burst", does: "A sound", note: "whole", clips: vec![clip(1, "fire_burst", ink::SOUND)], wave: &[0.1, 0.8, 0.6, 0.4, 0.3, 0.2, 0.1], ..Track::default() },
            Track { id: 2, icon: Some(Icon::Fog), name: "smoke", does: "Particles", note: "at the trigger", folds: Some(self.open), muted: Some(self.muted), clips: vec![clip(2, "smoke", ink::PARTICLE)], ..Track::default() },
        ];
        if self.open {
            let line = self.keys.iter().map(|k| [k.at, k.value.unwrap_or(0.0)]).collect();
            tracks.push(Track { id: 3, depth: 1, icon: Some(Icon::Curve), name: "How big", does: "Its size over its life", high: self.high, keys: self.keys.clone(), lines: vec![line], ends: Some(["0.40", "0"]), ..Track::default() });
        }
        tracks.push(Track { id: 4, icon: Some(Icon::Decal), name: "scorch", does: "A decal", clips: vec![clip(3, "scorch", ink::PICTURE)], keys: self.beats.clone(), wrong: Some("Not in this level"), ..Track::default() });
        let line = Timeline { id: "kit-time", length: 1.0, clock: Clock::Seconds, step: 1.0 / 30.0, tracks: &tracks, marks: &[], range: self.range, snap: true, takes: None, off: None };
        for hit in line.show(ui, size, &mut self.span) {
            match hit {
                timeline::Hit::Moved { clips, .. } => {
                    for (id, from) in clips {
                        if let Some(c) = self.clips.iter_mut().find(|c| c.0 == id) {
                            c.1 = [from, from + c.1[1] - c.1[0]];
                        }
                    }
                }
                timeline::Hit::Trimmed { clip, from, to, .. } => {
                    if let Some(c) = self.clips.iter_mut().find(|c| c.0 == clip) {
                        c.1 = [from, to];
                    }
                }
                timeline::Hit::KeysMoved { keys, .. } => {
                    for k in keys {
                        if let Some(own) = self.keys.iter_mut().chain(&mut self.beats).find(|o| o.id == k.id) {
                            *own = k;
                        }
                    }
                }
                timeline::Hit::AddKey { track: 4, at, value } => {
                    let id = 10 + self.beats.len() as u32;
                    self.beats.push(Key { id, at, value });
                }
                timeline::Hit::Folded(_) => self.open = !self.open,
                timeline::Hit::Muted(_) => self.muted = !self.muted,
                timeline::Hit::High { high, .. } => self.high = high,
                timeline::Hit::Range(range) => self.range = range,
                _ => {}
            }
        }
    }
}

pub(super) fn draw(ui: &Ui, b: &mut Boards) {
    crate::ui::kit::words::coloured(ui, t::LABEL, "Node graph: drag from a dot to join, drag nodes, wheel to zoom, F to fit");
    b.canvas(ui, [900.0, 300.0]);
    ui.dummy([1.0, t::space::EDGE]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Timeline: drag a bar, its ends or its corners, drag keys, Shift on the ruler sets what repeats");
    b.time(ui, [900.0, 200.0]);
    ui.dummy([1.0, t::space::EDGE]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Sound: drag over a waveform to pick a stretch, drag a name to move a bar");
    b.sound(ui, [900.0, 156.0]);
    ui.dummy([1.0, t::space::EDGE]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Day: drag the hours of a colour. Second picture: its button makes it the large one");
    b.day(ui, [676.0, 130.0]);
    ui.same_line_with_spacing(0.0, t::space::EDGE);
    b.inset(ui, [208.0, 130.0]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Starting light. Drag or use Left and Right for whole hours.");
    if let Some(h) = crate::ui::kit::day::match_hour(ui, 676.0, b.match_hour, None) {
        b.match_hour = Some(h);
    }
    let _scope = ui.push_id("locked-clock");
    crate::ui::kit::day::match_hour(ui, 676.0, Some(12), Some("The script has an error"));
    drop(_scope);
    b.weights.begin(ui, b.weight.max(200), 1000);
    for (key, value, off) in [(0, b.weight, None), (1, 200, Some("Read only"))] {
        let bar = crate::ui::kit::weight::Bar { id: &format!("kit-weight-{key}"), key, width: 360.0, value, limit: 1000, selected: key == 0, off };
        if let Some(weight) = bar.show(ui, &mut b.weights) {
            b.weight = weight;
        }
    }
    ui.dummy([1.0, t::space::EDGE]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Stage: drag to turn, wheel to go nearer, + and - too. Curve: press its line to open it, drag its number to scale it. Strip and plot: press a bar or a point, or Left and Right. Flat picture: wheel to zoom, Space and drag to move it");
    b.stage(ui, [316.0, 180.0]);
    ui.same_line_with_spacing(0.0, t::space::EDGE);
    ui.group(|| {
        b.curve(ui, [200.0, 90.0]);
        ui.dummy([1.0, t::space::EDGE]);
        b.plot(ui, [200.0, 90.0]);
    });
    ui.same_line_with_spacing(0.0, t::space::EDGE);
    ui.group(|| {
        b.strip(ui, [368.0, 90.0]);
        ui.dummy([1.0, t::space::EDGE]);
        b.flat(ui, [368.0, 90.0]);
    });
    ui.dummy([1.0, t::space::EDGE]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Controllers: press a button on the picture or its words. Gold waits for a press, a bar at the side was changed");
    b.pads(ui, 460.0);
    ui.dummy([1.0, t::space::EDGE]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Two pictures of one thing: drag the line between them. The pieces of a wrap: press one to pick it");
    b.divided(ui, [316.0, 120.0]);
    ui.same_line_with_spacing(0.0, t::space::EDGE);
    ui.group(|| b.pieces(ui));
    ui.dummy([1.0, t::space::EDGE]);
    crate::ui::kit::words::coloured(ui, t::LABEL, "Places round someone: drag one, or Shift and an arrow. The wheel, Up and Down go on through them");
    b.sweep(ui, [460.0, 180.0]);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::app::App;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    use crate::ui::kit::page::{SAMPLE, WHOLE, show_part};

    fn page() -> (Headless, App) {
        let mut h = Headless::new(WHOLE, 1.0).unwrap();
        let mut app = App::new();
        app.open_page("kit").unwrap();
        show_part(7);
        SAMPLE.with(|s| s.borrow_mut().boards = Boards::default());
        h.step(&mut app, &Step::Wait(3)).unwrap();
        (h, app)
    }

    #[test]
    fn a_place_is_picked_and_moved_and_the_wheel_goes_on_through_them() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        h.step(&mut app, &Step::Click("##kit-sweep@2,176".into(), Button::Left)).unwrap();
        assert_eq!(see(|b| b.place), None, "a press beside them picks none");
        use dear_imgui_rs::Key as Press;
        for (key, on) in [(Press::Home, 0), (Press::RightArrow, 1), (Press::End, 6), (Press::LeftArrow, 5)] {
            h.step(&mut app, &Step::Key(key, 1)).unwrap();
            assert_eq!(see(|b| b.place), Some(on), "{key:?}");
        }
        let was = see(|b| (b.places[5].at, b.on_way));
        h.step(&mut app, &Step::Key(Press::DownArrow, 1)).unwrap();
        assert_eq!(see(|b| (b.places[5].at, b.on_way)), (was.0, was.1 - 1.0));
    }

    fn picked(b: &Boards) -> BTreeSet<u32> {
        b.view.picked.clone()
    }

    fn see<T>(read: impl FnOnce(&Boards) -> T) -> T {
        SAMPLE.with(|s| read(&s.borrow().boards))
    }

    /// Press on `from`, go to `to` and let go.
    fn drag(h: &mut Headless, app: &mut App, from: &str, to: &str) {
        for step in [Step::Hover(from.into()), Step::Down, Step::Move(to.into()), Step::Up, Step::Wait(2)] {
            h.step(app, &step).unwrap();
        }
    }

    #[test]
    fn a_line_is_dragged_to_a_dot_moved_and_dropped() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        drag(&mut h, &mut app, "##kit-graph-out-2-0", "##kit-graph-in-3-0");
        let ends = |b: &Boards| b.wires.iter().map(|w| (w.0, w.1)).collect::<Vec<_>>();
        assert!(see(ends).contains(&(end(2, 0, true), end(3, 0, false))));
        // Two kinds that do not go together stay apart.
        drag(&mut h, &mut app, "##kit-graph-out-1-1", "##kit-graph-in-3-0");
        assert_eq!(see(ends).len(), 2);
        // A joined dot gives up its wire: onto another it moves, onto
        // nothing it goes.
        drag(&mut h, &mut app, "##kit-graph-in-2-0", "##kit-graph-in-3-0");
        assert_eq!(see(ends), [(end(1, 0, true), end(3, 0, false))]);
        drag(&mut h, &mut app, "##kit-graph-in-3-0", "##kit-graph@20,280");
        assert!(see(ends).is_empty());
    }

    #[test]
    fn a_bar_of_the_strip_is_pressed() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        // Ninety bars, 4 points each: the last ends at the strip's right.
        h.step(&mut app, &Step::Click("##kit-chart@364,60".into(), Button::Left)).unwrap();
        assert_eq!(see(|b| b.bar), Some(89));
        h.step(&mut app, &Step::Click("##kit-chart@324,60".into(), Button::Left)).unwrap();
        assert_eq!(see(|b| b.bar), Some(79));
    }

    #[test]
    fn nodes_are_picked_moved_and_named() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let node = "###kit-graph-node-2";
        let was = see(|b| b.nodes[1].2);
        let ([x, y, ..], _) = h.scene.find(node).unwrap();
        drag(&mut h, &mut app, &format!("{node}@60,10"), &format!("{},{}", x + 60.0 + 41.0, y + 10.0 + 24.0));
        assert_eq!(see(picked), BTreeSet::from([2]));
        assert_eq!(see(|b| b.nodes[1].2), [was[0] + 40.0, was[1] + 24.0], "on the grid");
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::LeftArrow, 1)).unwrap();
        assert_eq!(see(|b| b.nodes[1].2), [was[0] + 32.0, was[1] + 24.0]);

        h.step(&mut app, &Step::Click(format!("{node}@60,10"), Button::Double)).unwrap();
        for step in [Step::Wait(2), Step::Type(" too".into()), Step::Key(dear_imgui_rs::Key::Enter, 1), Step::Wait(2)] {
            h.step(&mut app, &step).unwrap();
        }
        assert!(see(|b| b.nodes[1].1.contains("too")), "{}", see(|b| b.nodes[1].1.clone()));

        drag(&mut h, &mut app, "##kit-graph@4,4", "##kit-graph@880,290");
        assert_eq!(see(picked).len(), 3, "a box picks what it touches");
        drag(&mut h, &mut app, "##kit-graph-value-2-1", "##kit-graph-value-2-1@60,10");
        assert!(see(|b| b.amount) > 0.7);
    }

    #[test]
    fn a_stage_turns_goes_nearer_and_says_where_it_was_clicked() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let stage = "###kit-stage";
        h.step(&mut app, &Step::Click(stage.into(), Button::Left)).unwrap();
        let at = see(|b| b.at).unwrap();
        assert!(at.iter().all(|v| (0.4..0.6).contains(v)), "{at:?}");
        assert_eq!(see(|b| b.turn), [0.0; 2]);
        drag(&mut h, &mut app, &format!("{stage}@100,90"), &format!("{stage}@200,120"));
        assert!(see(|b| b.turn[0] > 0.3 && b.turn[1] > 0.0));
        assert_eq!(see(|b| b.at), Some(at), "a drag is no click");
        h.step(&mut app, &Step::Wheel(1.0)).unwrap();
        assert!(see(|b| b.near) > 1.05);
    }

    #[test]
    fn a_flat_picture_zooms_on_the_pointer_and_says_the_pixel() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let at = "###kit-flat@184,45";
        h.step(&mut app, &Step::Click(at.into(), Button::Left)).unwrap();
        let near = |p: [f32; 2], x: f32, y: f32| (p[0] - x).abs() < 1.0 && (p[1] - y).abs() < 1.0;
        let middle = see(|b| b.pixel).unwrap();
        assert!(near(middle, 32.0, 16.0), "{middle:?}");
        let was = see(|b| b.flat.zoom());
        h.step(&mut app, &Step::Wheel(2.0)).unwrap();
        assert!(see(|b| b.flat.zoom()) > was * 1.3);
        h.step(&mut app, &Step::Click(at.into(), Button::Left)).unwrap();
        let still = see(|b| b.pixel).unwrap();
        assert!(near(still, middle[0], middle[1]), "{still:?}");
    }

    #[test]
    fn a_drag_over_a_waveform_picks_a_stretch_and_one_on_its_name_moves_it() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let bar = "###kit-sound-clip-1";
        drag(&mut h, &mut app, &format!("{bar}@80,40"), &format!("{bar}@200,40"));
        let picked = see(|b| b.sound.stretch.clone()).unwrap();
        assert!(picked.to - picked.from > 0.1 && picked.tracks == [1], "{picked:?}");
        assert_eq!(see(|b| b.sound_at), 0.0);
        drag(&mut h, &mut app, &format!("{bar}@80,6"), &format!("{bar}@200,6"));
        assert!(see(|b| b.sound_at) > 0.1);
        assert!(see(|b| b.sound.stretch.is_none()));
        h.step(&mut app, &Step::Click(format!("{bar}@80,40"), Button::Left)).unwrap();
        assert!(see(|b| b.sound.head) > 0.1);
    }

    #[test]
    fn a_curve_opens_and_its_number_scales_it() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        assert!(h.scene.find("##kit-bare-key-2").is_err());
        h.step(&mut app, &Step::Click("###kit-curve".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        assert!(see(|b| b.size_open));
        assert!(h.scene.find("##kit-bare-key-2").is_ok(), "its keys show with no names beside them");
        assert_eq!(see(|b| b.size), 0.4, "a press scales nothing");
        drag(&mut h, &mut app, "##kit-curve-all", "##kit-curve-all@150,14");
        let size = see(|b| b.size);
        assert!(size > 0.5, "{size}");
        assert_eq!(see(|b| b.size_was), None, "the drag is over");
    }

    #[test]
    fn bars_and_keys_are_dragged_and_tracks_fold() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let bar = |b: &Boards, id: u32| b.clips.iter().find(|c| c.0 == id).unwrap().1;
        let long = |v: [f32; 2]| v[1] - v[0];
        let was = see(|b| bar(b, 2));
        let ([x, y, x1, _], _) = h.scene.find("###kit-time-clip-2").unwrap();
        drag(&mut h, &mut app, "###kit-time-clip-2", &format!("{},{}", (x + x1) * 0.5 + 60.0, y + 8.0));
        let now = see(|b| bar(b, 2));
        assert!(now[0] > was[0] + 0.05 && (long(now) - long(was)).abs() < 1e-4, "{was:?} {now:?}");
        // Its end alone.
        let ([_, y, x1, _], _) = h.scene.find("###kit-time-clip-2").unwrap();
        drag(&mut h, &mut app, &format!("{},{}", x1 - 2.0, y + 8.0), &format!("{},{}", x1 - 80.0, y + 8.0));
        let cut = see(|b| bar(b, 2));
        assert_eq!(cut[0], now[0]);
        assert!(long(cut) < long(now) - 0.05, "{now:?} {cut:?}");

        let ([x, y, ..], _) = h.scene.find("##kit-time-key-2").unwrap();
        drag(&mut h, &mut app, "##kit-time-key-2", &format!("{},{}", x + 60.0, y + 20.0));
        let key = see(|b| b.keys[1]);
        assert!(key.at > 0.2 && key.value.unwrap() < 0.9, "{key:?}");

        h.step(&mut app, &Step::Click("##kit-time-ruler".into(), Button::Left)).unwrap();
        assert!(see(|b| b.span.head) > 0.3);
        h.step(&mut app, &Step::Click("##kit-time-fold-2".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        assert!(h.scene.find("##kit-time-key-2").is_err(), "its curve is folded away");
        h.step(&mut app, &Step::Click("##kit-time-mute-2".into(), Button::Left)).unwrap();
        assert!(see(|b| b.muted));
    }

    #[test]
    fn a_double_click_on_a_plain_tracks_empty_lane_asks_for_a_key() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let ([_, y, x1, y1], _) = h.scene.find("###kit-time-clip-3").unwrap();
        let empty = format!("{},{}", x1 + 80.0, (y + y1) * 0.5);
        h.step(&mut app, &Step::Click(empty.clone(), Button::Left)).unwrap();
        assert!(see(|b| b.beats.is_empty()), "one press makes nothing");
        h.step(&mut app, &Step::Wait(60)).unwrap();
        h.step(&mut app, &Step::Click(empty, Button::Double)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        let beats = see(|b| b.beats.clone());
        assert!(beats.len() == 1 && beats[0].value.is_none() && (0.3..0.6).contains(&beats[0].at), "{beats:?}");
        assert!(h.scene.find("##kit-time-key-10").is_ok());
    }
}
