//! Face data in the bottom pane of Inspect.
use dear_imgui_rs::{Key, MouseButton, TableColumnWidth, Ui};
use geometry_edit::mesh_edit::seams::{Finding, Kind, Shared, Tolerances};

use crate::app::App;
use crate::app::graph::Address;
use crate::app::inspect::{Explained, FaceAddr};
use crate::ui::frame;
use crate::ui::kit::{
    icon::{self, Icon},
    layout::{self, Len},
    row::{Table, TableRow},
    tabs,
    tips::{self, Tip},
    tokens::{self as t, size, space},
    touch::label,
    words,
};

pub(super) const ROW: TableRow = TableRow::Dense;

const TABS: [&str; 2] = ["Neighbours", "Vertices"];
const TIPS: [&str; 2] = ["Shows the faces across each edge", "Shows the positions, normals and UVs at each corner"];

pub(super) fn show(ui: &Ui, app: &mut App, e: &Explained, edge: &mut usize, vertices: &mut bool) {
    if let Some(tab) = tabs::segmented_tips(ui, &TABS, &TIPS, "face-table", usize::from(*vertices)) {
        *vertices = tab == 1;
    }
    body(ui, app, e, edge, *vertices, [0.0; 2]);
}

pub(super) fn body(ui: &Ui, app: &mut App, e: &Explained, edge: &mut usize, vertices: bool, room: [f32; 2]) {
    if vertices {
        vertex_table(ui, e, room);
    } else if let Some(address) = neighbour_table(ui, e, edge, room) {
        frame::hop(app, address);
    }
}

/// The pick reports intersections in distance order, not the colours of
/// individual draw passes. Keep object bounds distinct from exact surfaces.
pub(super) fn hits(ui: &Ui, app: &mut App, room: [f32; 2]) {
    let inspect = &app.pairing.inspect;
    let hits = inspect.sample.as_ref().and_then(|v| v["hits"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let selected = match inspect.landed.as_ref() {
        Some(Address::Other { rest, .. }) if crate::app::inspect::place_of(rest) == crate::app::inspect::Place::Pixel => {
            let pixel = format!("game:{rest}");
            inspect.hits.get(&pixel).and_then(super::hit_address)
                .or_else(|| hits.iter().find_map(super::hit_address))
        }
        landed => landed.cloned(),
    };
    let mut other = hits.iter().enumerate().filter_map(|(i, hit)| {
        let address = super::hit_address(hit);
        (selected.is_none() || address != selected).then_some((i, hit, address))
    }).peekable();
    if other.peek().is_none() {
        super::inspector_note(ui, "There are no other hits at this pixel.");
        return;
    }
    let Some(table) = Table::data(ui, "##inspect-hits", 4, room) else { return };
    for (heading, weight) in [("Hit", 1.0), ("Distance", 1.0), ("Tested", 1.0), ("Material or object", 2.0)] {
        table.column(heading, Some(TableColumnWidth::Stretch(weight)));
    }
    table.freeze_head();
    table.head(&[]);
    let mut hop = None;
    for (i, hit, address) in other {
        let target = match &address {
            Some(Address::Other { rest, .. }) => super::title(rest),
            _ => hit["kind"].as_str().unwrap_or("Unknown").to_owned(),
        };
        let source = hit["shader"].as_str().or_else(|| hit["definition"].as_str()).unwrap_or("–");
        let distance = hit["distance"].as_f64().map(|d| format!("{d:.2} units")).unwrap_or_else(|| "–".to_owned());
        let tested = match hit["tested"].as_str() {
            Some("triangles") => "Surface",
            Some("bounding_sphere") => "Object bounds",
            Some(other) => other,
            None => "–",
        };
        table.row(ROW.height());
        table.next_cell();
        if let Some(address) = address {
            let item = label(&target, &format!("inspect-hit-{i}"));
            let tip = Tip::new(&target, "Opens this hit").note(source);
            if table.pick(&item, &tip, false, 0.0) {
                hop = Some(address);
            }
        } else {
            coloured_cell(ui, &target, t::DIM);
        }
        for value in [distance.as_str(), tested, source] {
            table.next_cell();
            text_cell(ui, value);
        }
    }
    drop(table);
    if let Some(address) = hop {
        frame::hop(app, address);
    }
}

fn neighbour_table(ui: &Ui, e: &Explained, edge: &mut usize, room: [f32; 2]) -> Option<Address> {
    let table = Table::data(ui, "##face-neighbours", 6, room)?;
    let columns = [
        ("Edge", "3 to 1", 0.8),
        ("Other face", "Unavailable", 1.4),
        ("Angle", "180.0°", 0.8),
        ("Texture gap", "", 1.1),
        ("Lightmap gap", "", 1.2),
    ];
    let widths = columns.map(|(heading, sample, _)| {
        ui.calc_text_size(heading)[0].max(ui.calc_text_size(sample)[0]).ceil()
    });
    let width = if room[0] > 0.0 { room[0] } else { ui.content_region_avail()[0] };
    let fits = width >= widths.iter().sum::<f32>()
        + ui.calc_text_size("Finding")[0]
        + 2.0 * space::EDGE * (columns.len() + 1) as f32;
    for ((heading, _, weight), width) in columns.into_iter().zip(widths) {
        let width = if fits { TableColumnWidth::Fixed(width) } else { TableColumnWidth::Stretch(weight) };
        table.column(heading, Some(width));
    }
    table.column("Finding", Some(TableColumnWidth::Stretch(1.6)));
    if room[1] > 0.0 {
        table.freeze_head();
    }
    table.head(&[]);

    let mut hop = None;
    for (n, address) in &e.neighbours {
        let i = usize::from(n.edge);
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
                let area = super::place_words(face.area);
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
        let name = format!("Edge {}", i + 1);
        let action = if other.is_some() {
            "Click or press Space to select. Double-click or press Return to open the other face."
        } else {
            "Click or press Space or Return to select."
        };
        let finding = edge_findings(e, i);

        table.row(ROW.height());
        table.next_cell();
        let ends = edge_ends(e, i);
        let item = label(&ends, &format!("face-neighbour-{i}"));
        let details = if finding.is_empty() { details } else { format!("{details} {finding}") };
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
        coloured_cell(ui, &target, if other.is_some() { t::LINK } else { t::DIM });
        for (index, value) in [
            format!("{:.1}°", n.normal_angle.to_degrees()),
            format!("{:.3}", n.uv_gap),
            format!("{:.3}", n.lightmap_gap),
        ].into_iter().enumerate() {
            table.next_cell();
            let ink = if index == 2 && n.lightmap_gap > 0.0 { t::GOLD } else { t::TEXT };
            coloured_cell(ui, if n.triangle.is_some() { &value } else { "–" }, ink);
        }
        table.next_cell();
        if finding.is_empty() {
            coloured_cell(ui, "None", t::DIM);
        } else if let Some(first) = e.findings.iter().find(|f| on_edge(e, f, i))
            && ui.content_region_avail()[0] > size::TOOL
        {
            let room = [ui.content_region_avail()[0], size::ICON];
            layout::across(ui, room, &[Len::Is(size::ICON), Len::REST], space::ICON, |n, cell| {
                if n == 0 {
                    icon::draw(ui, finding_icon(first.kind), cell.corners().0);
                } else {
                    text_cell(ui, &finding);
                }
            });
        } else {
            text_cell(ui, &finding);
        }
    }
    hop
}

pub(super) fn edge_ends(e: &Explained, i: usize) -> String {
    format!("{} to {}", i + 1, (i + 1) % e.face.positions.len() + 1)
}

pub(super) fn on_edge(e: &Explained, finding: &Finding, i: usize) -> bool {
    let Some([p, q]) = finding.edge else { return false };
    let [a, b] = [e.face.positions[i], e.face.positions[(i + 1) % e.face.positions.len()]];
    let tolerance = 2.0 * Tolerances::default().weld;
    let near = |p: [f32; 3], q: [f32; 3]| {
        p.into_iter().zip(q).all(|(p, q)| (p - q).abs() <= tolerance)
    };
    near(p, a) && near(q, b) || near(p, b) && near(q, a)
}

fn edge_findings(e: &Explained, i: usize) -> String {
    let mut names = Vec::new();
    for finding in e.findings.iter().filter(|finding| on_edge(e, finding, i)) {
        let name = finding_name(finding.kind);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

pub(super) fn finding_name(kind: Kind) -> &'static str {
    match kind {
        Kind::OpenEdge => "Open edge",
        Kind::TJunction => "T-junction",
        Kind::Crack => "Crack",
        Kind::NormalSplit => "Normal split",
        Kind::LightmapSeam => "Lightmap seam",
        Kind::LightmapBleed => "Lightmap bleed",
        Kind::Degenerate => "Degenerate face",
        Kind::InstanceGap => "Gap at placement",
    }
}

pub(super) fn finding_icon(kind: Kind) -> Icon {
    if kind == Kind::LightmapSeam || crate::app::inspect::severity(kind) == "warning" {
        Icon::Warning
    } else {
        Icon::Info
    }
}

fn vertex_table(ui: &Ui, e: &Explained, room: [f32; 2]) {
    let Some(table) = Table::data(ui, "##face-vertices", 5, room) else { return };
    for (heading, weight) in [
        ("Vertex", 0.7),
        ("Position", 1.6),
        ("Normal", 1.6),
        ("Texture UV", 1.1),
        ("Lightmap UV", 1.1),
    ] {
        table.column(heading, Some(TableColumnWidth::Stretch(weight)));
    }
    if room[1] > 0.0 {
        table.freeze_head();
    }
    table.head(&[]);
    let f = &e.face;
    for (i, &[x, y, z]) in f.positions.iter().enumerate() {
        let [nx, ny, nz] = f.normals[i];
        let [u, v] = f.uvs[i];
        let [lu, lv] = f.lightmap_uvs[i];
        table.row(ROW.height());
        for value in [
            (i + 1).to_string(),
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
    coloured_cell(ui, value, t::TEXT);
}

fn coloured_cell(ui: &Ui, value: &str, ink: [f32; 4]) {
    ui.align_text_to_frame_padding();
    let shown = words::fit(ui, value, ui.content_region_avail()[0]);
    words::coloured(ui, ink, &shown);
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
        findings: bool,
    }

    impl FaceTable {
        fn frame(&mut self, ctx: &mut Context) -> Vec<crate::probe::Item> {
            let ui = ctx.frame();
            crate::probe::begin();
            crate::ui::kit::keys::take();
            ui.window("Face table test")
                .position([0.0, 0.0], Condition::Always)
                .size([760.0, 260.0], Condition::Always)
                .build(|| {
                    if self.findings {
                        layout::column(ui, |column| {
                            column.put(|_| super::super::face_findings(ui, &self.explained, &mut self.edge));
                        });
                    } else {
                        show(ui, &mut self.app, &self.explained, &mut self.edge, &mut self.vertices);
                    }
                });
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
    fn findings_are_contiguous_and_picking_one_selects_its_edge() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([800.0, 400.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let face = FaceAddr::parse("face/0/c4/1/0").unwrap();
        let mut explained = explain(&level(), &face, None).unwrap();
        let seam = explained.findings.iter().find(|f| f.kind == Kind::LightmapSeam).unwrap().clone();
        let [a, b, _] = explained.face.positions;
        explained.findings = vec![Finding { edge: Some([a, b]), ..seam.clone() }, seam];
        let mut table = FaceTable { app: App::new(), explained, edge: 0, vertices: false, findings: true };
        // Two that say the same are one row with their count until it is opened.
        let several = "###inspect-findings-Lightmap seam";
        assert!(!table.frame(&mut ctx).iter().any(|item| item.label.contains("###inspect-finding-")));
        table.point_at(&mut ctx, several);
        table.click(&mut ctx);
        let items = table.frame(&mut ctx);
        let row = |id: &str| items.iter().find(|item| item.label.ends_with(id)).unwrap().rect;
        let first = row("###inspect-finding-0");
        let second = row("###inspect-finding-1");
        assert_eq!(first[0], second[0]);
        assert_eq!(second[1] - first[1], t::size::TREE_ROW);
        table.point_at(&mut ctx, "###inspect-finding-1");
        table.click(&mut ctx);
        assert_eq!(table.edge, 2);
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
            findings: false,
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
