//! Things in the level before they are placed
//! (docs/apps/studio/editor-scenario.md, "The ghost"): the piece Place has
//! in hand where the next press puts it, one carried in from the Library
//! where it would land, and those placed from another map, whose models the
//! game does not have. Each is its own model, drawn over the game's picture from the camera that
//! picture was drawn from. What is nearer in the level does not hide it. The
//! people of a cinematic are drawn the same way, whole and in their poses
//! (`app::cinematics::troupe`).
//!
//! The screen says what there is each frame ([`Ghosts::next`],
//! [`Ghosts::standing`], [`Ghosts::people`]). Where the one in hand goes is worked out here, by
//! what a press uses ([`super::placing::resolve`]), so the two never differ.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::{self, Camera, Ray, Vec3};
use scenario_edit::native_view::preview::{Acting, Ghost, Lit, Matrix, Piece, Standing};

use super::bsp_area::Outlines;
use super::placing::{self, Placed};
use super::selection_outline::{OutlineDepth, Style};
use super::stage::Stage;
use super::tools::Pointer;
use super::world_marks::{MARK_WIDTH, Marks};
use super::{Gpu, Over, StageAction, ViewportView};
use crate::app::CinematicAction;
use crate::app::cinematics::authored::Pick;
use crate::app::cinematics::told::Light;
use crate::theme;
use crate::ui::kit::drag::{self, Carried};

/// How much of a ghost shows: less than the thing itself does.
const SHOWN: f32 = 0.82;
/// What a thing on its way left shows less still, and blue, so that it is not
/// taken for the thing.
const LEFT: [f32; 4] = [0.55, 0.78, 1.0, 0.4];
/// The most that stand at once. A scatter of more shows its first.
const MOST: usize = 400;
/// The ring where one goes, and the line that says which way it faces, for
/// a piece with no model: world units.
const RING: f32 = 0.3;
const FACES: f32 = 0.6;

/// How the next one comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// The next press puts it down, as the tool's options say.
    Press,
    /// It is carried in, and lands upright where it is let go of.
    Drop,
}

/// The thing that goes down next. With no piece it has no model, or that is
/// still read.
#[derive(Clone)]
pub(crate) struct Next {
    pub way: Way,
    pub piece: Option<Arc<Piece>>,
    /// What it is, to say over the place a press puts it.
    pub card: Option<Carried>,
}

/// Where one stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stand {
    pub at: Vec3,
    /// Forward, left, up.
    pub axes: [Vec3; 3],
    pub scale: f32,
}

/// Somebody in a pose.
#[derive(Clone)]
pub(crate) struct Person {
    pub track: Option<u64>,
    pub selected: bool,
    pub piece: Arc<Piece>,
    /// Each of its bones, in the level.
    pub nodes: Vec<Matrix>,
    /// What holds all of it: where, and how far round.
    pub sphere: (Vec3, f32),
}

impl Person {
    fn triangles(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        let model = &self.piece.model.model;
        let posed: Vec<_> = model.vertices.iter().map(|v| model.skin(v, &self.nodes)).collect();
        model.draws.iter().flat_map(|draw| {
            let start = draw.first_index as usize;
            model.indices[start..start + draw.index_count as usize].as_chunks::<3>().0
        }).map(move |ids| ids.map(|id| posed[id as usize]))
    }

    fn hit(&self, ray: &Ray) -> Option<f32> {
        ray.sphere(self.sphere.0, self.sphere.1)?;
        self.triangles().filter_map(|t| ray.triangle(&t)).min_by(f32::total_cmp)
    }
}

#[derive(Default)]
pub(crate) struct Ghosts {
    /// What the screen asks for each frame: taken as it is drawn.
    pub(crate) next: Option<Next>,
    pub(crate) standing: Vec<(Arc<Piece>, Vec<Stand>)>,
    /// What a building in hand has already: drawn as solid as the level, under
    /// the ghosts.
    pub(crate) built: Vec<(Arc<Piece>, Vec<Stand>)>,
    /// Where what is on its way stood ([`super::left_behind`]).
    pub(super) left: Vec<(Arc<Piece>, Vec<Stand>)>,
    pub(crate) people: Vec<Person>,
    /// What a cutscene of the disc lights them with. None is Studio's own.
    pub(crate) light: Option<Lit>,
    /// Where the next one goes, as last drawn.
    landing: Option<Placed>,
    shown: Option<Shown<Standing>>,
    left_shown: Option<Shown<Standing>>,
    built_shown: Option<Shown<Standing>>,
    acting: Option<Shown<Acting>>,
    people_outlines: Outlines,
    people_depth: OutlineDepth,
    people_depth_key: Option<(u64, [u32; 2])>,
}

/// The picture and what is in it.
struct Shown<T> {
    pieces: Vec<Arc<Piece>>,
    ghost: Ghost,
    id: ExternalTextureId,
    drawn: Option<(Vec<T>, Camera)>,
    lit: Option<Lit>,
}

/// The light a cutscene has on, as the picture can have it: one light with a
/// direction, which is white, and one from all round. The second light the
/// game has goes in with that one, by how much of it reaches a round thing on
/// average.
pub(crate) fn lit(light: Light) -> Lit {
    const ROUND: f32 = 0.25;
    let [r, g, b] = light.primary.map_or([0.0; 3], |p| p.colour);
    let (second, all) = (light.secondary.map_or([0.0; 3], |s| s.colour), light.ambient.unwrap_or_default());
    Lit {
        ambient: std::array::from_fn(|i| all[i] + second[i] * ROUND),
        towards: light.primary.map_or([0.0, 0.0, 1.0], |p| p.towards),
        strength: 0.2126 * r + 0.7152 * g + 0.0722 * b,
    }
}

type Draws<T> = fn(&mut Ghost, &Gpu<'_>, &[T], &Camera);

impl<T: PartialEq> Shown<T> {
    /// The picture of `now`, which `pieces` are in, `size` pixels large.
    /// `None` with nothing in it, or when it could not be made.
    fn picture(
        held: &mut Option<Self>,
        gpu: &mut Gpu<'_>,
        (pieces, now): (Vec<Arc<Piece>>, Vec<T>),
        camera: &Camera,
        size: [u32; 2],
        lit: Option<Lit>,
        draw: Draws<T>,
    ) -> Option<ExternalTextureId> {
        if pieces.is_empty() {
            return None;
        }
        let same = |shown: &Self| shown.pieces.len() == pieces.len() && shown.pieces.iter().zip(&pieces).all(|(a, b)| Arc::ptr_eq(a, b));
        if !held.as_ref().is_some_and(same) {
            Self::put_away(held, gpu);
            let models: Vec<&Piece> = pieces.iter().map(Arc::as_ref).collect();
            let ghost = Ghost::new(gpu.device, gpu.queue, &models, size);
            let id = gpu.renderer.register_external_texture(&ghost.texture().create_view(&Default::default())).ok()?;
            *held = Some(Shown { pieces, ghost, id, drawn: None, lit: None });
        }
        let shown = held.as_mut()?;
        let texture = shown.ghost.texture();
        if [texture.width(), texture.height()] != size {
            shown.ghost.resize(gpu.device, size);
            shown.drawn = None;
            gpu.renderer.update_external_texture(shown.id, &shown.ghost.texture().create_view(&Default::default())).ok()?;
        }
        if shown.lit != lit {
            shown.ghost.light(lit);
            (shown.lit, shown.drawn) = (lit, None);
        }
        if shown.drawn.as_ref().is_none_or(|(was, from)| *was != now || from != camera) {
            draw(&mut shown.ghost, gpu, &now, camera);
            shown.drawn = Some((now, *camera));
        }
        Some(shown.id)
    }

    fn put_away(held: &mut Option<Self>, gpu: &mut Gpu<'_>) {
        if let Some(shown) = held.take() {
            gpu.retire(shown.id);
        }
    }
}

impl Stand {
    pub(crate) fn turned(at: Vec3, ypr: Vec3, scale: f32) -> Self {
        Self { at, axes: geometry::rotation(ypr), scale }
    }

    fn matrix(&self) -> Matrix {
        let [forward, left, up] = self.axes;
        Matrix { scale: self.scale, forward, left, up, position: self.at }
    }
}

/// The place of `piece` in `pieces`, which it joins when it is not there.
fn place(pieces: &mut Vec<Arc<Piece>>, piece: &Arc<Piece>) -> usize {
    pieces.iter().position(|p| Arc::ptr_eq(p, piece)).unwrap_or_else(|| {
        pieces.push(piece.clone());
        pieces.len() - 1
    })
}

/// The pieces of `groups`, each once, and where each stands.
fn sorted(groups: &[(Arc<Piece>, Vec<Stand>)]) -> (Vec<Arc<Piece>>, Vec<Standing>) {
    let mut pieces: Vec<Arc<Piece>> = Vec::new();
    let mut standing = Vec::new();
    for (piece, stands) in groups.iter().filter(|(_, stands)| !stands.is_empty()) {
        let n = place(&mut pieces, piece);
        standing.extend(stands.iter().map(|s| (n, s.matrix())));
    }
    standing.truncate(MOST);
    (pieces, standing)
}

/// The pieces of `people`, each once, and the pose of each of them.
fn cast(people: &[Person]) -> (Vec<Arc<Piece>>, Vec<Acting>) {
    let mut pieces: Vec<Arc<Piece>> = Vec::new();
    let posed = |p: &Person| Acting { piece: place(&mut pieces, &p.piece), nodes: p.nodes.clone(), sphere: p.sphere };
    let acting = people.iter().take(MOST).map(posed).collect();
    (pieces, acting)
}

impl Ghosts {
    /// Where the next one goes, while the pointer is over the level.
    #[cfg(test)]
    pub(crate) fn landing(&self) -> Option<Placed> {
        self.landing
    }

    /// A ring where the next one goes and a line that says which way it
    /// faces, for the game to draw in the level.
    pub(super) fn world(&self, marks: &mut Marks) {
        let Some(next) = self.landing else { return };
        let to = geometry::add(next.at, geometry::scale(geometry::rotation(next.ypr)[0], FACES));
        marks.ring(next.at, RING, theme::OK, MARK_WIDTH);
        marks.line(next.at, to, theme::OK, MARK_WIDTH);
    }
}

const STAND: Draws<Standing> = |ghost, gpu, standing, camera| ghost.render(gpu.device, gpu.queue, standing, camera);

impl ViewportView {
    /// What was left, under every handle.
    pub(super) fn ghosts_left(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, over: &Over<'_>) {
        let left = std::mem::take(&mut self.tools.ghost.left);
        let shown = &mut self.tools.ghost.left_shown;
        if left.is_empty() {
            return Shown::put_away(shown, gpu);
        }
        if let Some(id) = Shown::picture(shown, gpu, sorted(&left), over.camera, pixels(ui, over), None, STAND) {
            lay(ui, over, id, LEFT);
        }
    }

    /// What is built of a building in hand, under every ghost.
    fn ghosts_built(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, over: &Over<'_>) {
        let built = std::mem::take(&mut self.tools.ghost.built);
        let shown = &mut self.tools.ghost.built_shown;
        if built.is_empty() {
            return Shown::put_away(shown, gpu);
        }
        if let Some(id) = Shown::picture(shown, gpu, sorted(&built), over.camera, pixels(ui, over), None, STAND) {
            lay(ui, over, id, [1.0; 4]);
        }
    }

    /// Draws what is asked for over the picture. `free` is a pointer on the
    /// picture and off everything over it.
    pub(super) fn ghosts(&mut self, ui: &Ui, stage: &mut dyn Stage, gpu: &mut Gpu<'_>, over: &Over<'_>, free: bool) -> bool {
        let show_handles = !stage.desk().cinematics.hide_points && !stage.desk().cinematics.in_shot;
        let actor = self.people(ui, gpu, over, free && !ui.io().key_alt(), show_handles);
        if let Some(track) = actor.filter(|_| ui.is_mouse_clicked(MouseButton::Left)) {
            stage.dispatch(StageAction::Cinematic(CinematicAction::AuthorPick(Some(Pick::Track(track)))));
        }
        self.ghosts_built(ui, gpu, over);
        let next = self.tools.ghost.next.take();
        let mut groups = std::mem::take(&mut self.tools.ghost.standing);
        self.tools.ghost.landing = next.as_ref().and_then(|next| self.landing(ui, stage, over, next.way, free));
        if next.is_none() && groups.is_empty() {
            Shown::put_away(&mut self.tools.ghost.shown, gpu);
            return actor.is_some();
        }
        if let (Some(Next { piece: Some(piece), .. }), Some(to)) = (&next, self.tools.ghost.landing) {
            groups.insert(0, (piece.clone(), vec![Stand::turned(to.at, to.ypr, to.scale)]));
        }
        let shown = &mut self.tools.ghost.shown;
        if let Some(id) = Shown::picture(shown, gpu, sorted(&groups), over.camera, pixels(ui, over), None, STAND) {
            lay(ui, over, id, [1.0, 1.0, 1.0, SHOWN]);
        }
        // While it is turned the card would only be in the way.
        if let (Some(card), Some(to)) = (next.and_then(|next| next.card), self.tools.ghost.landing)
            && self.turning_piece.is_none()
            && let Some(uv) = over.camera.project(to.at, over.size[0] / over.size[1].max(1.0))
        {
            let at = std::array::from_fn(|i| over.origin[i] + uv[i] * over.size[i]);
            drag::over(ui, &card, "Place here", at, over.rect());
        }
        actor.is_some()
    }

    /// The people of a cinematic, over the picture and under the ghosts.
    fn people(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, over: &Over<'_>, free: bool, show_handles: bool) -> Option<u64> {
        let people = std::mem::take(&mut self.tools.ghost.people);
        let light = self.tools.ghost.light.take();
        let acting = &mut self.tools.ghost.acting;
        if people.is_empty() {
            Shown::put_away(acting, gpu);
            return None;
        }
        let draw: Draws<Acting> = |ghost, gpu, acting, camera| ghost.render_acting(gpu.device, gpu.queue, acting, camera);
        let Some(id) = Shown::picture(acting, gpu, cast(&people), over.camera, pixels(ui, over), light, draw) else {
            return None;
        };
        lay(ui, over, id, [1.0; 4]);
        if !show_handles {
            return None;
        }

        let mouse = ui.io().mouse_pos();
        let uv: [f32; 2] = std::array::from_fn(|i| (mouse[i] - over.origin[i]) / over.size[i].max(1.0));
        let hovered = if free && uv.iter().all(|u| (0.0..=1.0).contains(u)) {
            let ray = over.camera.ray(uv[0], uv[1], over.size[0] / over.size[1].max(1.0));
            people.iter().take(MOST).enumerate().filter_map(|(i, p)| Some((i, p.hit(&ray)?)))
                .min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
        } else {
            None
        };
        let matrix = over.camera.view_proj(over.size[0] / over.size[1].max(1.0));
        let size = over.size.map(|v| v.round().max(1.0) as u32);
        let mut key = DefaultHasher::new();
        matrix.map(|axis| axis.map(f32::to_bits)).hash(&mut key);
        for person in people.iter().take(MOST) {
            Arc::as_ptr(&person.piece).hash(&mut key);
            for n in &person.nodes {
                n.scale.to_bits().hash(&mut key);
                [n.position, n.forward, n.left, n.up].map(|axis| axis.map(f32::to_bits)).hash(&mut key);
            }
        }
        let picked = |p: &Person| p.selected;
        let has_pick = people.iter().take(MOST).any(picked);
        let highlighted = hovered.filter(|&i| !people[i].selected && people[i].track.is_some());
        if has_pick || highlighted.is_some() {
            let paint = &mut self.tools.ghost;
            let clip = |[x, y, z]: [f32; 3]| geometry::transform(&matrix, [x, y, z, 1.0]);
            let depth_key = (key.finish(), size);
            if paint.people_depth_key != Some(depth_key) {
                paint.people_depth.reset(size);
                for person in people.iter().take(MOST) {
                    for tri in person.triangles() {
                        paint.people_depth.push_clip(tri.map(clip));
                    }
                }
                paint.people_depth_key = Some(depth_key);
            }
            let depth = &paint.people_depth;
            for (outline, style) in [
                (&mut paint.people_outlines.hovered, Style::Hovered),
                (&mut paint.people_outlines.selected, Style::Selected),
            ] {
                let mut key = key.clone();
                match style {
                    Style::Hovered => highlighted.hash(&mut key),
                    Style::Selected => people.iter().take(MOST).map(picked).for_each(|p| p.hash(&mut key)),
                }
                outline.update(key.finish(), size, |o| {
                    o.enable_depth();
                    for (i, person) in people.iter().take(MOST).enumerate() {
                        if (style == Style::Selected && person.selected)
                            || (style == Style::Hovered && highlighted == Some(i))
                        {
                            for tri in person.triangles() {
                                o.push_clip(tri.map(clip));
                            }
                        }
                    }
                    o.apply_occlusion(depth);
                });
                outline.draw(ui, over.rect(), style);
            }
        }
        hovered.and_then(|i| people[i].track)
    }

    /// Where the next one goes with the pointer where it is.
    fn landing(&self, ui: &Ui, stage: &dyn Stage, over: &Over<'_>, way: Way, free: bool) -> Option<Placed> {
        if let Some(drag) = self.turning_piece {
            return Some(drag.current);
        }
        let mouse = ui.io().mouse_pos();
        let uv: [f32; 2] = std::array::from_fn(|k| (mouse[k] - over.origin[k]) / over.size[k].max(1.0));
        if !uv.iter().all(|c| (0.0..=1.0).contains(c)) {
            return None;
        }
        let pointer = Pointer::at(*over.camera, uv, over.size[0] / over.size[1].max(1.0));
        let desk = stage.desk();
        match way {
            Way::Press if free => {
                // A copy: the press draws the same turn from the tool's own.
                let mut options = *desk.tool_options;
                let hit = self.level_hit(stage, &pointer)?;
                if self.placing_tag.is_some() {
                    Some(options.piece(desk.session.world().0, desk.session.markers(), hit, ui.io().key_shift()))
                } else {
                    let jitter = options.jitter();
                    Some(placing::resolve(&options, desk.session.world().0, desk.session.markers(), hit, jitter))
                }
            }
            Way::Press => None,
            Way::Drop => {
                let at = desk.session.surface_hit_visible(&pointer.ray, desk.layers)?;
                Some(Placed { at, ypr: [0.0; 3], turned: false, scale: 1.0 })
            }
        }
    }
}

/// How large a picture over all of `over` is.
fn pixels(ui: &Ui, over: &Over<'_>) -> [u32; 2] {
    let scale = ui.io().display_framebuffer_scale();
    std::array::from_fn(|k| (over.size[k] * scale[k]).round().clamp(1.0, 8192.0) as u32)
}

/// Picture `id` over all of `over`, in `ink`.
fn lay(ui: &Ui, over: &Over<'_>, id: ExternalTextureId, ink: [f32; 4]) {
    let (a, b) = (over.origin, [over.origin[0] + over.size[0], over.origin[1] + over.size[1]]);
    ui.get_window_draw_list().add_image(id.texture_id(), a, b, [0.0; 2], [1.0; 2], theme::ink(ink));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::cinematics::told::Ray;

    fn piece() -> Arc<Piece> {
        Arc::new(Piece {
            model: scenario_edit::native_view::NativeModel::of_model(map::TagId(1), Default::default()),
            mode: map::TagId(1),
            untextured: Vec::new(),
            picked: Vec::new(),
            left_off: Vec::new(),
            skeleton: Vec::new(),
            node_names: Vec::new(),
        })
    }

    #[test]
    fn each_piece_is_held_once_however_many_stand() {
        let (a, b) = (piece(), piece());
        let stand = |x: f32| Stand::turned([x, 0.0, 0.0], [0.0; 3], 1.0);
        let (pieces, standing) = sorted(&[(a.clone(), vec![stand(1.0), stand(2.0)]), (b.clone(), Vec::new()), (b, vec![stand(3.0)]), (a, vec![stand(4.0)])]);
        assert_eq!(pieces.len(), 2, "one with nowhere to stand is not held for nothing");
        let at: Vec<(usize, f32)> = standing.iter().map(|(n, m)| (*n, m.position[0])).collect();
        assert_eq!(at, [(0, 1.0), (0, 2.0), (1, 3.0), (0, 4.0)]);
        let (_, many) = sorted(&[(piece(), vec![stand(0.0); MOST + 5])]);
        assert_eq!(many.len(), MOST);
    }

    #[test]
    fn a_cutscenes_light_is_one_with_a_direction_and_the_rest_all_round() {
        let ray = |towards, colour| Some(Ray { towards, colour });
        let on = lit(Light { primary: ray([1.0, 0.0, 0.0], [0.5; 3]), secondary: ray([0.0, 1.0, 0.0], [0.4, 0.0, 0.0]), ambient: Some([0.1; 3]) });
        assert_eq!(on.towards, [1.0, 0.0, 0.0]);
        assert!((on.strength - 0.5).abs() < 1e-6, "{}", on.strength);
        assert!(on.ambient.iter().zip([0.2, 0.1, 0.1]).all(|(a, b)| (a - b).abs() < 1e-6), "{:?}", on.ambient);
        // Only what the script sets is on.
        assert_eq!(lit(Light { ambient: Some([0.1; 3]), ..Light::default() }).strength, 0.0);
    }

    #[test]
    fn two_people_of_one_model_hold_it_once_and_keep_their_poses() {
        let (a, b) = (piece(), piece());
        let person = |piece: &Arc<Piece>, x: f32| Person {
            track: None,
            selected: false,
            piece: piece.clone(),
            nodes: vec![Stand::turned([x, 0.0, 0.0], [0.0; 3], 1.0).matrix()],
            sphere: ([x, 0.0, 0.0], 1.0),
        };
        let (pieces, acting) = cast(&[person(&a, 1.0), person(&b, 2.0), person(&a, 3.0)]);
        assert_eq!(pieces.len(), 2);
        let at: Vec<(usize, f32)> = acting.iter().map(|p| (p.piece, p.nodes[0].position[0])).collect();
        assert_eq!(at, [(0, 1.0), (1, 2.0), (0, 3.0)]);
    }

    #[test]
    fn a_ring_says_where_and_a_line_which_way() {
        let mut ghosts = Ghosts::default();
        let mut marks = Marks::default();
        ghosts.world(&mut marks);
        assert!(marks.is_empty(), "nothing is in hand");
        ghosts.landing = Some(Placed { at: [1.0, 2.0, 3.0], ypr: [std::f32::consts::FRAC_PI_2, 0.0, 0.0], turned: true, scale: 1.0 });
        ghosts.world(&mut marks);
        let wires = marks.geometry().wires;
        let last = wires.iter().flat_map(|w| &w.segments).last().unwrap();
        assert!((last[1][1] - 2.0 - FACES).abs() < 1e-5 && (last[1][0] - 1.0).abs() < 1e-5, "{last:?}");
    }
}
