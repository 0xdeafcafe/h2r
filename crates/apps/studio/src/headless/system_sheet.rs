//! Compare the real component sheet with the 1440 × 4540 point drawing.

use super::{ONE_CONTEXT, gate, write_png};
use crate::ui::kit;
use dear_imgui_rs::{Condition, StyleColor, StyleVar, WindowFlags};

/// Render at native density, splitting at section boundaries so that the
/// longest texture stays below even a 4096 pixel adapter limit.
#[test]
fn studio_component_sheet_2x() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = gate::renderer([1440.0, 1416.0], 2.0) else {
        return;
    };
    let mut image = Vec::with_capacity(2880 * 9080 * 4);
    for [top, bottom] in [[0, 1416], [1416, 2307], [2307, 3445], [3445, 4540]] {
        let size = [1440.0, (bottom - top) as f32];
        h.resize(size);
        for _ in 0..3 {
            h.build(|ui, studio, _, gpu| {
                kit::icon::upload(gpu, &mut studio.map_list);
                let fonts = studio.fonts();
                crate::ui::states::begin(fonts);
                kit::begin_frame(ui);
                let _ground = ui.push_style_color(StyleColor::WindowBg, kit::tokens::DOCUMENT);
                let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
                ui.window("##system-sheet")
                    .position([0.0; 2], Condition::Always)
                    .size(size, Condition::Always)
                    .flags(WindowFlags::NO_DECORATION | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_MOVE)
                    .build(|| kit::page::sheet::draw(ui, &fonts, top));
                kit::end_frame(ui);
                let _ = crate::ui::states::end();
            })
            .unwrap();
        }
        let (pixels, extent) = h.shot().unwrap();
        assert_eq!(extent, [2880, (bottom - top) as u32 * 2]);
        image.extend_from_slice(&pixels);
    }
    assert_eq!(image.len(), 2880 * 9080 * 4);
    let path = std::env::temp_dir().join("studio-frame-shots/system-2x.png");
    write_png(&path, &image, 2880, 9080).unwrap();
    eprintln!("{}", path.display());
}

/// Look for the actual four image vertices. A correctly sized item with a
/// scaled-down picture or a shifted gutter should fail this test too.
fn assert_quad([x, y]: [f32; 2], side: f32) {
    let corners = [[x, y], [x + side, y], [x + side, y + side], [x, y + side]];
    // SAFETY: called inside Begin/End on the rendering thread. The window
    // owns this populated buffer and no drawing occurs during the scan.
    let found = unsafe {
        let v = &(*dear_imgui_rs::sys::igGetWindowDrawList()).VtxBuffer;
        v.Size >= 4 && std::slice::from_raw_parts(v.Data, v.Size as usize).windows(4).any(|quad| quad.iter().zip(corners).all(|(p, q)| [p.pos.x, p.pos.y] == q))
    };
    assert!(found, "missing {side} pt image at {x},{y}");
}

#[test]
fn studio_kit_layout_matches_drawing_at_both_scales() {
    use kit::{
        button::{Button, Tool},
        icon::Icon,
        menu::MenuRow,
        row::Row,
        tips::Tip,
    };
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let size = [800.0, 360.0];
    for scale in [1.0, 2.0] {
        let Some(mut h) = gate::renderer(size, scale) else {
            return;
        };
        h.build(|ui, studio, _, gpu| {
            kit::icon::upload(gpu, &mut studio.map_list);
            crate::ui::states::begin(studio.fonts());
            kit::begin_frame(ui);
            let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
            let _gap = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
            ui.window("##kit-measure")
                .position([0.0; 2], Condition::Always)
                .size(size, Condition::Always)
                .flags(WindowFlags::NO_DECORATION | WindowFlags::NO_SAVED_SETTINGS)
                .build(|| {
                    let extent = || {
                        let a = ui.item_rect_min();
                        let b = ui.item_rect_max();
                        [b[0] - a[0], b[1] - a[1]]
                    };
                    Button::new("bake", "Bake", "Bake this area").show(ui);
                    assert_eq!(extent(), [(ui.calc_text_size("Bake")[0] + 18.0).ceil(), 20.0]);
                    Button::new("place", "Place", "Place here").wide(ui).show(ui);
                    assert_eq!(extent(), [80.0, 24.0]);
                    Tool::new("ground", Icon::Ground, "Ground", "Shape ground").show(ui);
                    assert_eq!(extent(), [24.0; 2]);
                    let [x, y] = ui.item_rect_min();
                    assert_quad([x + 4.0, y + 4.0], 16.0);
                    kit::bar::next(ui);
                    Tool::new("snap", Icon::Snap, "Snap", "Snap to grid").show(ui);
                    assert_eq!(ui.item_rect_min(), [x + 26.0, y]);
                    let width = ui.content_region_avail()[0];
                    kit::tabs::switch(ui, "segments", &[("A", "Show A"), ("B", "Show B")], 0);
                    assert_eq!(extent()[1], 20.0);
                    let row = Row::new("stone", "Stone").show(ui).at;
                    let next = Row::new("water", "Water").show(ui).at;
                    assert_eq!(row.max[0] - row.min[0], width);
                    assert_eq!(row.max[1] - row.min[1], 20.0);
                    assert_eq!(next.min[1], row.max[1]);
                    MenuRow::new("drop", "Drop to ground").icon(Icon::Drop).show(ui);
                    assert_eq!(extent(), [width, 24.0]);
                    let [x, y] = ui.item_rect_min();
                    assert_quad([x + 6.0, y + 4.0], 16.0);
                    let [x, y] = ui.cursor_screen_pos();
                    kit::field::search(ui, "find", Tip::new("Search", "Find tags"), "Search", &mut String::new(), width);
                    assert_eq!(ui.cursor_screen_pos()[1], y + 24.0);
                    assert_quad([x + width - 19.0, y + 5.0], 14.0);

                    let columns = [
                        kit::row::Column { title: "Name", width: 0.0, right: false },
                        kit::row::Column { title: "Count", width: 96.0, right: true },
                    ];
                    let [x, y] = ui.cursor_screen_pos();
                    kit::row::table_head(ui, "columns", &columns, None);
                    let cells = kit::row::table_row(ui, "values", &columns, &["Seat", "4"], false, false, None);
                    assert_eq!(cells.min, [x, y + 24.0]);
                    assert_eq!(cells.max, [x + width, y + 44.0]);

                    let binding = kit::row::TableRow::Binding.show(ui, "keys", &columns, &["Find", "⌘K"], false, false, None);
                    assert_eq!(binding.min, [x, y + 44.0]);
                    assert_eq!(binding.max, [x + width, y + 68.0]);

                    let [x, y] = ui.cursor_screen_pos();
                    kit::form::band(ui, "vehicle-section", "Vehicle", "", &mut true);
                    // Foot of the preceding content, head, then the open group's inset.
                    assert_eq!(ui.cursor_screen_pos()[1], y + 8.0 + 24.0 + 4.0);
                    let prop = kit::form::Property { id: "speed", tip: Tip::new("Speed", "Top speed"), ..Default::default() };
                    prop.show(ui, |w, _| {
                        assert_eq!(ui.cursor_screen_pos(), [x + 108.0, y + 37.0]);
                        Button::new("property-value", "Reset", "Reset speed").width(w).show(ui);
                    });
                    assert_eq!(ui.cursor_screen_pos()[1], y + 58.0);
                    let prop = kit::form::Property { id: "seats", tip: Tip::new("Seats", "Seat count"), ..Default::default() };
                    prop.form(ui, |w, _| {
                        assert_eq!(ui.cursor_screen_pos(), [x + 208.0, y + 59.0]);
                        assert_eq!(w, 440.0);
                        kit::field::TextField::new("tag-value", Tip::new("Name", "Name of the seat"), "Name", w).show(ui, &mut String::new());
                        assert_eq!(extent(), [440.0, 20.0]);
                    });
                    assert_eq!(ui.cursor_screen_pos()[1], y + 80.0);
                });
            kit::end_frame(ui);
            let _ = crate::ui::states::end();
        })
        .unwrap();
    }
}
