//! Studio's component kit (docs/apps/studio/component-kit.md): every
//! control a screen shows is one of these, and a screen draws none itself
//! (`raw::screens_draw_through_the_kit`). Tools > Component kit shows each
//! in every state ([`page`]).

pub(crate) mod adjust;
pub(crate) mod anchored;
pub(crate) mod arena;
pub(crate) mod art;
pub(crate) mod audit;
pub(crate) mod audio;
pub(crate) mod bar;
pub(crate) mod bsp_map;
pub(crate) mod weapon_mark;
pub(crate) mod button;
pub(crate) mod card;
pub(crate) mod chart;
pub(crate) mod choice;
pub(crate) mod code;
pub(crate) mod colour;
pub(crate) mod compare;
pub(crate) mod control_preview;
pub(crate) mod control_tiles;
pub(crate) mod control_canvas;
pub(crate) mod curve;
pub(crate) mod coin;
pub(crate) mod countdown;
pub(crate) mod mission;
pub(crate) mod event_strip;
pub(crate) mod call_map;
pub(crate) mod skull_art;
pub(crate) mod day;
pub(crate) mod delta;
pub(crate) mod device;
pub(crate) mod dialog;
pub(crate) mod disclosure;
pub(crate) mod drag;
pub(crate) mod drawer;
pub(crate) mod easel;
pub(crate) mod either;
pub(crate) mod face_pair;
pub(crate) mod feedback;
pub(crate) mod field;
pub(crate) mod field_picture;
pub(crate) mod find;
pub(crate) mod findings;
pub(crate) mod flags;
pub(crate) mod flat;
pub(crate) mod focus;
pub(crate) mod game_art;
pub(crate) mod form;
pub(crate) mod graph;
pub(crate) mod grid;
pub(crate) mod haze;
pub(crate) mod hex;
pub(crate) mod held;
pub(crate) mod icon;
mod icon_art;
pub(crate) mod inset;
#[cfg(all(feature = "native", debug_assertions))]
pub(crate) mod look_values;
pub(crate) mod key_strip;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod lines;
pub(crate) mod list;
pub(crate) mod live;
pub(crate) mod markdown;
pub(crate) mod marks;
pub(crate) mod menu;
pub(crate) mod moment;
pub(crate) mod motion;
pub(crate) mod number;
#[cfg(feature = "native")]
pub(crate) mod offer;
pub(crate) mod overlay;
pub(crate) mod pad;
pub(crate) mod pads;
pub(crate) mod page;
pub(crate) mod page_head;
pub(crate) use page_head::page_head;
pub(crate) mod pane;
pub(crate) mod pane_head;
pub(crate) mod picks;
pub(crate) mod piece;
pub(crate) mod plot;
pub(crate) mod section_view;
pub(crate) mod small_graph;

#[cfg(feature = "native")]
pub(crate) mod pointed;
pub(crate) mod popup_anchor;
pub(crate) mod prose;
#[cfg(test)]
mod never;
#[cfg(test)]
mod raw;
#[cfg(all(test, feature = "native"))]
mod stress;
#[cfg(test)]
mod told;
pub(crate) mod rename;
pub(crate) mod row;
pub(crate) mod report;
pub(crate) mod run;
pub(crate) mod said;
pub(crate) mod selection;
pub(crate) mod splash;
pub(crate) mod split;
pub(crate) mod stage;
pub(crate) mod stages;
pub(crate) mod step_card;
pub(crate) mod steps;
pub(crate) mod strip;
pub(crate) mod start;
pub(crate) mod steer;
pub(crate) mod string_id;
pub(crate) mod sweep;
pub(crate) mod tabs;
pub(crate) mod talk;
pub(crate) mod things;
pub(crate) mod tile;
pub(crate) mod tips;
pub(crate) mod two_up;
pub(crate) mod tokens;
pub(crate) mod timeline;
pub(crate) mod tools;
pub(crate) mod touch;
pub(crate) mod unwrap;
pub(crate) mod view_head;
pub(crate) mod waveform;
pub(crate) mod when;
pub(crate) mod weight;
#[cfg(feature = "native")]
pub(crate) mod spark;
pub(crate) mod words;
pub(crate) mod works;

use dear_imgui_rs::Ui;

/// Before the window's first part draws.
pub(crate) fn begin_frame(ui: &Ui) {
    drag::begin(ui);
    selection::begin(ui);
    tips::begin();
    keys::begin(ui);
    colour::begin(ui);
}

/// After its last: what floats over every window.
pub(crate) fn end_frame(ui: &Ui) {
    colour::end(ui);
    drag::draw(ui);
    tips::draw(ui);
    focus::end(ui);
    keys::draw(ui);
    menu::end(ui);
    code::end_frame(ui);
}
