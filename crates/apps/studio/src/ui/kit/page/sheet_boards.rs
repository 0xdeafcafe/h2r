//! The timeline and material graph examples from the system sheet.

use dear_imgui_rs::Ui;

use crate::{theme, ui::kit::touch::Pose};
use crate::ui::kit::graph::{Canvas, Dot, End, Node, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::timeline::{Clip, Clock, Item, Key, Span, Switch, Timeline, Track};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::touch::{end_at, line, still, text, tight};

const WIDTH: f32 = 640.0;
const GAP: f32 = 32.0;
const CAPTION_GAP: f32 = 8.0;
const CAPTION_HEIGHT: f32 = 16.0;
const TIMELINE_HEIGHT: f32 = 2.0 + size::RULER + 4.0 * size::TRACK;
const GRAPH_HEIGHT: f32 = 104.0;

pub(super) fn draw(ui: &Ui, at: [f32; 2]) {
    let _pose = crate::ui::kit::touch::pose(Some(Pose::Rest));
    let graph_at = [at[0] + WIDTH + GAP, at[1]];
    let time_room = panel(ui, at, TIMELINE_HEIGHT);
    timeline(ui, time_room);
    let graph_room = panel(ui, graph_at, GRAPH_HEIGHT);
    graph(ui, graph_room);

    let paint = theme::paint();
    text(
        ui,
        &paint,
        at[0],
        at[1] + TIMELINE_HEIGHT + CAPTION_GAP,
        CAPTION_HEIGHT,
        WIDTH,
        t::DIM,
        "Ruler 20, tracks 20, waveforms 40. Cinematics, clips, effects and sound share it.",
    );
    text(
        ui,
        &paint,
        graph_at[0],
        at[1] + GRAPH_HEIGHT + CAPTION_GAP,
        CAPTION_HEIGHT,
        WIDTH,
        t::DIM,
        "Boxes 20 a row on a 16 point grid. Materials, animation graphs and game logic share it.",
    );
    end_at(
        ui,
        [
            graph_at[0] + WIDTH,
            at[1] + GRAPH_HEIGHT + CAPTION_GAP + CAPTION_HEIGHT,
        ],
    );
}

fn panel(ui: &Ui, at: [f32; 2], height: f32) -> [f32; 2] {
    line(
        &theme::paint(),
        at,
        [at[0] + WIDTH, at[1] + height],
        t::LINE,
    );
    ui.set_cursor_screen_pos([at[0] + 1.0, at[1] + 1.0]);
    [WIDTH - 2.0, height - 2.0]
}

fn timeline(ui: &Ui, room: [f32; 2]) {
    // The drawing's ruler advances one second every 80 CSS pixels.
    let seconds = |x: f32| x / 80.0;
    let clip = |id, name, [from, to]: [f32; 2], [r, g, b]: [u8; 3]| Clip {
        id,
        name,
        from: seconds(from),
        to: seconds(to),
        colour: [
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            1.0,
        ],
        ..Clip::default()
    };
    let track = |id, name, icon| Track {
        id,
        name,
        icon: Some(icon),
        switch: Some(Switch {
            icon: Icon::Lock,
            on: false,
            tip: Tip::new("Lock", "Lock this track"),
        }),
        ..Track::default()
    };

    let tracks = [
        Track {
            clips: vec![
                clip(1, "Shot 1", [0.0, 200.0], [0x2b, 0x5f, 0x86]),
                clip(2, "Shot 2", [201.0, 381.0], [0x2b, 0x5f, 0x86]),
            ],
            ..track(1, "Camera", Icon::Camera)
        },
        Track {
            keys: [20.0, 96.0, 150.0, 260.0, 330.0]
                .into_iter()
                .zip(1..)
                .map(|(x, id)| Key {
                    id,
                    at: seconds(x),
                    value: None,
                })
                .collect(),
            ..track(2, "Position", Icon::Path)
        },
        Track {
            clips: vec![clip(3, "walk_rifle", [0.0, 380.0], [0x3f, 0x6b, 0x3a])],
            ..track(3, "Master Chief", Icon::Players)
        },
        Track {
            clips: vec![clip(
                4,
                "They let me pick",
                [90.0, 240.0],
                [0x7a, 0x5a, 0x22],
            )],
            ..track(4, "Dialogue", Icon::Sound)
        },
    ];

    let length = 6.0;
    let mut span = Span::default();
    span.look(Some([0.0, length]));
    span.pick(Item::Clip(2));
    Timeline {
        id: "system-sheet-timeline",
        length,
        clock: Clock::Seconds,
        step: 0.0,
        tracks: &tracks,
        marks: &[],
        range: None,
        snap: false,
        takes: None,
        off: None,
    }
    .show(ui, room, &mut span);
}

fn graph(ui: &Ui, room: [f32; 2]) {
    let dot = |name| Dot {
        name,
        colour: t::DIM,
        joined: true,
        ..Dot::default()
    };
    let node = |id, at, icon, name, takes, gives| Node {
        id,
        at,
        icon,
        name,
        does: "",
        picture: None,
        screen: false,
        takes,
        gives,
        wrong: None,
        off: false,
    };
    let nodes = [
        node(
            1,
            [24.0, 12.0],
            Icon::Picture,
            "Picture",
            vec![],
            vec![dot("chassis_diffuse")],
        ),
        node(
            2,
            [24.0, 62.0],
            Icon::Picture,
            "Picture",
            vec![],
            vec![dot("chassis_detail")],
        ),
        node(
            3,
            [272.0, 28.0],
            Icon::Material,
            "Mix",
            vec![dot("Multiply, 2×"), dot("")],
            vec![dot("")],
        ),
        node(
            4,
            [476.0, 28.0],
            Icon::Colour,
            "Out",
            vec![dot("Colour")],
            vec![],
        ),
    ];
    let wire = |from, to, row| Wire {
        from: End {
            node: from,
            row: 0,
            gives: true,
        },
        to: End {
            node: to,
            row,
            gives: false,
        },
        bends: &[],
        broken: false,
    };
    let wires = [wire(1, 3, 0), wire(2, 3, 1), wire(3, 4, 0)];
    let mut view = View::default();
    view.pick([3]);

    // Give the fit calculation its normal margins outside the sheet's crop,
    // so the graph's rows, icons and text stay at full size.
    let margin = 32.0;
    tight(ui, || {
        still(ui, "##system-sheet-graph-viewport", room, || {
            let at = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos(at.map(|edge| edge - margin));
            Canvas {
                id: "system-sheet-graph",
                nodes: &nodes,
                wires: &wires,
                groups: &[],
                joins: &|_, _| Ok(()),
                off: None,
            }
            .show(ui, room.map(|length| length + 2.0 * margin), &mut view);
        });
    });
}
