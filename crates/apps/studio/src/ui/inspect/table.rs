//! Face data in the bottom pane of Inspect.
use dear_imgui_rs::{Key, MouseButton, TableColumnWidth, Ui};
use geometry_edit::mesh_edit::seams::{Kind, Shared, Tolerances};

use crate::app::App;
use crate::app::graph::Address;
use crate::app::inspect::{Area, Explained, FaceAddr};
use crate::ui::frame;
use crate::ui::kit::{
    row::{self, Table},
    tabs,
    tips::{self, Tip},
    tokens::density::row_h,
    touch::label,
    words,
};

pub(super) fn show(ui: &Ui, app: &mut App, e: &Explained, edge: &mut usize, vertices: &mut bool) {
    if let Some(tab) = tabs::segmented_tips(
        ui,
        &["Neighbours", "Vertices"],
        &["Shows the faces across each edge", "Shows the positions, normals and UVs at each corner"],
        "face-table",
        usize::from(*vertices),
    ) {
        *vertices = tab == 1;
    }

    if *vertices {
        vertex_table(ui, e);
    } else if let Some(address) = neighbour_table(ui, e, edge) {
        frame::hop(app, address);
    }
}

fn neighbour_table(ui: &Ui, e: &Explained, edge: &mut usize) -> Option<Address> {
    let table = Table::data(ui, "##face-neighbours", 6, [0.0; 2])?;
    for (heading, weight) in [
        ("Edge", 0.8),
        ("Other face", 1.4),
        ("Angle", 0.8),
        ("Texture gap", 1.1),
        ("Lightmap gap", 1.2),
        ("Finding", 1.6),
    ] {
        table.column(heading, Some(TableColumnWidth::Stretch(weight)));
    }
    table.head(&[2, 3, 4]);

    let mut hop = None;
    for (n, address) in &e.neighbours {
        let i = usize::from(n.edge);
        let next = (i + 1) % e.face.positions.len();
        let other = address
            .as_deref()
            .and_then(|a| a.strip_prefix("game:"))
            .and_then(|rest| FaceAddr::parse(rest).ok());
        let target = match (other, n.triangle) {
            (Some(face), _) => format!("Face {}", face.triangle),
            (None, Some(_)) => "Unavailable".to_owned(),
            (None, None) => "Boundary".to_owned(),
        };
        let details = match (other, n.triangle) {
            (Some(face), _) => {
                let area = match face.area {
                    Area::Cluster(n) => format!("cluster {n}"),
                    Area::Instance(n) => format!("placement {n}"),
                };
                let join = match n.shared {
                    Shared::Welded => "The faces share both vertices.",
                    Shared::Coincident => "The vertices meet at the same positions.",
                    Shared::None => "",
                };
                format!(
                    "{target}, BSP {}, {area}, part {}. {join}",
                    face.bsp, face.part
                )
            }
            (None, Some(_)) => "The other face has no address in this level.".to_owned(),
            (None, None) => "This edge has no adjoining face.".to_owned(),
        };
        let name = format!("Edge {i}");
        let action = if other.is_some() {
            "Click or press Space to select. Double-click or press Return to open the other face."
        } else {
            "Click or press Space or Return to select."
        };
        let finding = edge_findings(e, i, next);

        table.row(row_h());
        table.next_cell();
        let ends = format!("{i} to {next}");
        let item = label(&ends, &format!("face-neighbour-{i}"));
        let selected = table.pick(&item, &Tip::new(&name, action).note(&details), *edge == i, 0.0);
        let focused = ui.is_item_focused();
        let enter = ui.is_key_pressed_with_repeat(Key::Enter, false)
            || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false);
        let open = (focused && enter)
            || (ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left));
        if selected || open || (focused && ui.is_key_pressed(Key::Space)) {
            *edge = i;
        }
        if open {
            hop = other.map(|face| face.address());
        }

        table.next_cell();
        text_cell(ui, &target);
        for value in [
            format!("{:.1}°", n.normal_angle.to_degrees()),
            format!("{:.3}", n.uv_gap),
            format!("{:.3}", n.lightmap_gap),
        ] {
            table.next_cell();
            ui.align_text_to_frame_padding();
            row::cell_right(ui, if n.triangle.is_some() { &value } else { "–" });
        }
        table.next_cell();
        text_cell(ui, &finding);
    }
    hop
}

fn edge_findings(e: &Explained, i: usize, next: usize) -> String {
    let [a, b] = [e.face.positions[i], e.face.positions[next]];
    let tolerance = 2.0 * Tolerances::default().weld;
    let near = |p: [f32; 3], q: [f32; 3]| {
        p.into_iter().zip(q).all(|(p, q)| (p - q).abs() <= tolerance)
    };
    let mut names = Vec::new();
    for finding in &e.findings {
        let Some([p, q]) = finding.edge else { continue };
        if !(near(p, a) && near(q, b) || near(p, b) && near(q, a)) {
            continue;
        }
        let name = match finding.kind {
            Kind::OpenEdge => "Open edge",
            Kind::TJunction => "T-junction",
            Kind::Crack => "Crack",
            Kind::NormalSplit => "Normal split",
            Kind::LightmapSeam => "Lightmap seam",
            Kind::LightmapBleed => "Lightmap bleed",
            Kind::Degenerate => "Degenerate face",
            Kind::InstanceGap => "Gap at placement",
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

fn vertex_table(ui: &Ui, e: &Explained) {
    let Some(table) = Table::data(ui, "##face-vertices", 5, [0.0; 2]) else { return };
    for (heading, weight) in [
        ("Vertex", 0.7),
        ("Position", 1.6),
        ("Normal", 1.6),
        ("Texture UV", 1.1),
        ("Lightmap UV", 1.1),
    ] {
        table.column(heading, Some(TableColumnWidth::Stretch(weight)));
    }
    table.head(&[]);
    let f = &e.face;
    for (i, &[x, y, z]) in f.positions.iter().enumerate() {
        let [nx, ny, nz] = f.normals[i];
        let [u, v] = f.uvs[i];
        let [lu, lv] = f.lightmap_uvs[i];
        table.row(row_h());
        for value in [
            i.to_string(),
            format!("{x:.2} {y:.2} {z:.2}"),
            format!("{nx:.2} {ny:.2} {nz:.2}"),
            format!("{u:.3} {v:.3}"),
            format!("{lu:.3} {lv:.3}"),
        ] {
            table.next_cell();
            text_cell(ui, &value);
        }
    }
}

fn text_cell(ui: &Ui, value: &str) {
    ui.align_text_to_frame_padding();
    let shown = words::fit(ui, value, ui.content_region_avail()[0]);
    words::body(ui, &shown);
    if shown != value {
        tips::says(ui, value);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::inspect::{explain, tests::level};
    use dear_imgui_rs::{Condition, Context};

    struct FaceTable {
        app: App,
        explained: Explained,
        edge: usize,
        vertices: bool,
    }

    impl FaceTable {
        fn frame(&mut self, ctx: &mut Context) -> Vec<crate::probe::Item> {
            let ui = ctx.frame();
            crate::probe::begin();
            crate::ui::kit::keys::take();
            ui.window("Face table test")
                .position([0.0, 0.0], Condition::Always)
                .size([760.0, 260.0], Condition::Always)
                .build(|| show(ui, &mut self.app, &self.explained, &mut self.edge, &mut self.vertices));
            let items = crate::probe::items();
            let _ = ctx.render_legacy();
            items
        }

        fn point_at(&mut self, ctx: &mut Context, id: &str) {
            let items = self.frame(ctx);
            let item = items.iter().find(|item| item.label.ends_with(id)).expect(id);
            let [l, t, r, b] = item.rect;
            ctx.io_mut().add_mouse_pos_event([(l + r) / 2.0, (t + b) / 2.0]);
            self.frame(ctx);
        }

        fn click(&mut self, ctx: &mut Context) {
            ctx.io_mut().add_mouse_button_event(MouseButton::Left, true);
            self.frame(ctx);
            ctx.io_mut().add_mouse_button_event(MouseButton::Left, false);
            self.frame(ctx);
        }

        fn current(&self) -> String {
            self.app.frame.chain.current().unwrap().address.to_string()
        }
    }

    #[test]
    fn face_tabs_select_edges_and_open_the_neighbour_from_the_row() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([800.0, 400.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let face = FaceAddr::parse("face/0/c4/1/0").unwrap();
        let mut table = FaceTable {
            app: App::new(),
            explained: explain(&level(), &face, None).unwrap(),
            edge: 1,
            vertices: false,
        };
        table.app.hop_to(face.address(), "primary");

        table.point_at(&mut ctx, "###face-table-1");
        table.click(&mut ctx);
        assert!(table.vertices);
        assert!(!table.frame(&mut ctx).iter().any(|item| item.label.contains("###face-neighbour-")));

        table.point_at(&mut ctx, "###face-table-0");
        table.click(&mut ctx);
        assert!(!table.vertices);
        table.point_at(&mut ctx, "###face-neighbour-0");
        table.click(&mut ctx);
        assert_eq!(table.edge, 0);
        assert_eq!(table.current(), table.explained.address);

        table.point_at(&mut ctx, "###face-neighbour-2");
        table.click(&mut ctx);
        assert_eq!(table.edge, 2);
        assert_eq!(table.current(), table.explained.address);
        ctx.io_mut().add_key_event(Key::Enter, true);
        table.frame(&mut ctx);
        ctx.io_mut().add_key_event(Key::Enter, false);
        assert_eq!(table.current(), "game:face/0/c4/0/0");

        table.app.hop_to(face.address(), "primary");
        ctx.io_mut().set_delta_time(0.5);
        table.frame(&mut ctx);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        table.click(&mut ctx);
        assert_eq!(table.current(), table.explained.address);
        table.click(&mut ctx);
        assert_eq!(table.current(), "game:face/0/c4/0/0");
    }
}
