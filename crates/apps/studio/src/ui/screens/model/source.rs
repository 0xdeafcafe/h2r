//! An authored mesh in the Model stage, before a level contains its tag.
use std::sync::Arc;

use content_kit::mesh::Mesh;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::WELL_BACKGROUND;

use crate::app::map_pack::Picture;
use crate::app::model_view::{framing, raster};
use crate::app::shell::Page;
use crate::app::{App, Doc, assets::SourceView};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::form::layout as form;
use crate::ui::kit::layout::{self, Area};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::Tip;
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen};

const PICTURE: &str = "authored-model-stage";
/// The longest edge of the CPU raster, in texture pixels.
const MAX_SAMPLE_EDGE: f32 = 1024.0;

#[derive(Default)]
pub(in crate::ui::screens) struct SourceModel {
    mesh: Option<Arc<Mesh>>,
    camera: Option<Camera>,
    wire: bool,
    drawn: Option<(Camera, [u32; 2], bool, Arc<Picture>)>,
}

fn mesh(app: &App, page: Page) -> Option<&Arc<Mesh>> {
    let Page::Doc(doc @ Doc::SourceAsset(_)) = page else { return None };
    match &app.source_asset(doc)?.view {
        SourceView::Model(mesh) => Some(mesh),
        _ => None,
    }
}

impl Screen for SourceModel {
    fn id(&self) -> &'static str { "authored-model" }

    fn shows(&self, app: &App, page: Page) -> bool { mesh(app, page).is_some() }

    fn bars(&self, _: &App) -> Bars { Bars { tools: true, strip: false } }

    fn panes(&self, _: &App) -> Vec<Pane> {
        vec![Pane::new("authored-model-mesh", "Mesh", Icon::Mesh, Place::Right)]
    }

    fn pane(&mut self, _: &str, cx: &mut Cx<'_, '_>) {
        let Some(mesh) = mesh(cx.app, cx.page) else { return };
        let ui = cx.ui;
        let labels = form::section_column(ui, &[("Parts", ""), ("Vertices", ""), ("Triangles", "")]);
        layout::column(ui, |column| {
            for (name, value) in [("Parts", mesh.parts.len()), ("Vertices", mesh.vertices()), ("Triangles", mesh.triangles())] {
                column.put(|_| form::fact_row(ui, name, "", &value.to_string(), labels, None));
            }
        });
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        bar::tools(cx.ui, "authored-model-tools", cx.room[0], 0.0, |end, _| {
            if end != End::Left { return }
            if Tool::new("authored-model-fit", Icon::Fit, "Fit", "Shows the whole model").show(cx.ui) {
                crate::ui::kit::touch::acted("fit");
                self.camera = None;
            }
            bar::next(cx.ui);
            if Tool::new("authored-model-wire", Icon::Mesh, "Wireframe", "Shows triangle edges instead of faces").switch(self.wire).show(cx.ui) {
                self.wire = !self.wire;
            }
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(mesh) = mesh(cx.app, cx.page).cloned() else { return };
        if self.mesh.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &mesh)) {
            self.camera = None;
            self.drawn = None;
            self.mesh = Some(mesh.clone());
        }
        let ui = cx.ui;
        Area::here(ui, cx.room).draw(ui, |area| self.stage(cx, &mesh, area));
    }
}

impl SourceModel {
    fn stage(&mut self, cx: &mut Cx<'_, '_>, mesh: &Mesh, area: Area) {
        let ui = cx.ui;
        let room = area.size();
        let scale = ui.io().display_framebuffer_scale();
        // Keep the CPU preview bounded even in high-density windows.
        let longest = (room[0] * scale[0]).max(room[1] * scale[1]).max(1.0);
        let sample = (MAX_SAMPLE_EDGE / longest).min(1.0);
        let size = std::array::from_fn(|i| (room[i] * scale[i] * sample).round().max(1.0) as u32);
        let bounds = mesh.bounds();
        let texture = if mesh.triangles() == 0 {
            None
        } else {
            let camera = self.camera.unwrap_or_else(|| framing::fit(bounds, &[], framing::angles(*b"mode", bounds), size, 0.0));
            if self.drawn.as_ref().is_none_or(|(was, pixels, wire, _)| {
                *was != camera || *pixels != size || *wire != self.wire
            }) {
                self.drawn = Some((camera, size, self.wire, draw(mesh, &camera, size, self.wire)));
            }
            let texture = self.drawn.as_ref().and_then(|(_, _, _, picture)| cx.studio.map_list.picture(cx.gpu, PICTURE, picture));
            Some((camera, texture))
        };
        let stage = Stage {
            id: PICTURE,
            tip: Tip::new("Authored model", "Drag to turn the model. Scroll to move nearer or further away"),
            picture: texture.and_then(|(_, texture)| texture),
            icon: Icon::Mesh,
            words: if mesh.triangles() == 0 { "This model has no triangles" } else if texture.is_some_and(|(_, p)| p.is_none()) { "The model preview could not upload" } else { "" },
            busy: false,
        };
        let hit = stage.show_as(ui, room, &[], Some(crate::ui::kit::pad::Does { slides: false, picked: Some("Shows the whole model") }));
        if let Some((camera, _)) = texture && (hit.moved() || hit.picked) {
            crate::perf::keep_drawing("model stage moved");
            self.camera = if hit.picked {
                None
            } else {
                Some(framing::navigate(camera, bounds, size[0] as f32 / size[1] as f32, hit.turn, [0.0; 2], hit.nearer, [0.5; 2]))
            };
        }
    }
}

fn draw(mesh: &Mesh, camera: &Camera, size: [u32; 2], wire: bool) -> Arc<Picture> {
    let mut canvas = raster::Canvas::new(size, WELL_BACKGROUND);
    for part in &mesh.parts {
        let world: Vec<_> = part.vertices.iter().map(|vertex| vertex.position).collect();
        let triangles = part.triangles.iter().map(|triangle| triangle.map(usize::from));
        raster::surface_vertices(&mut canvas, &world, triangles, camera, wire);
    }
    Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba })
}
