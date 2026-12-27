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

use std::sync::Arc;

use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::{self, Camera, Vec3};
use scenario_edit::native_view::preview::{Acting, Ghost, Matrix, Piece, Standing};

use super::placing::{self, Placed};
use super::stage::Stage;
use super::tools::Pointer;
use super::world_marks::{MARK_WIDTH, Marks};
use super::{Gpu, Over, ViewportView};
use crate::theme;

/// How much of a ghost shows: less than the thing itself does.
const SHOWN: f32 = 0.82;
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
    pub piece: Arc<Piece>,
    /// Each of its bones, in the level.
    pub nodes: Vec<Matrix>,
    /// What holds all of it: where, and how far round.
    pub sphere: (Vec3, f32),
}

#[derive(Default)]
pub(crate) struct Ghosts {
    /// What the screen asks for each frame: taken as it is drawn.
    pub(crate) next: Option<Next>,
    pub(crate) standing: Vec<(Arc<Piece>, Vec<Stand>)>,
    pub(crate) people: Vec<Person>,
    /// Where the next one goes, as last drawn.
    landing: Option<Placed>,
    shown: Option<Shown<Standing>>,
    acting: Option<Shown<Acting>>,
}

/// The picture and what is in it.
struct Shown<T> {
    pieces: Vec<Arc<Piece>>,
    ghost: Ghost,
    id: ExternalTextureId,
    drawn: Option<(Vec<T>, Camera)>,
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
            *held = Some(Shown { pieces, ghost, id, drawn: None });
        }
        let shown = held.as_mut()?;
        let texture = shown.ghost.texture();
        if [texture.width(), texture.height()] != size {
            shown.ghost.resize(gpu.device, size);
            shown.drawn = None;
            gpu.renderer.update_external_texture(shown.id, &shown.ghost.texture().create_view(&Default::default())).ok()?;
        }
        if shown.drawn.as_ref().is_none_or(|(was, from)| *was != now || from != camera) {
            draw(&mut shown.ghost, gpu, &now, camera);
            shown.drawn = Some((now, *camera));
        }
        Some(shown.id)
    }

    fn put_away(held: &mut Option<Self>, gpu: &mut Gpu<'_>) {
        if let Some(shown) = held.take() {
            let _ = gpu.renderer.unregister_external_texture(shown.id);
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
fn cast(people: Vec<Person>) -> (Vec<Arc<Piece>>, Vec<Acting>) {
    let mut pieces: Vec<Arc<Piece>> = Vec::new();
    let posed = |p: Person| Acting { piece: place(&mut pieces, &p.piece), nodes: p.nodes, sphere: p.sphere };
    let acting = people.into_iter().take(MOST).map(posed).collect();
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
        marks.ring(next.at, RING, theme::ACCENT, MARK_WIDTH);
        marks.line(next.at, to, theme::ACCENT, MARK_WIDTH);
    }
}

impl ViewportView {
    /// Draws what is asked for over the picture. `free` is a pointer on the
    /// picture and off everything over it.
    pub(super) fn ghosts(&mut self, ui: &Ui, stage: &dyn Stage, gpu: &mut Gpu<'_>, over: &Over<'_>, free: bool) {
        self.people(ui, gpu, over);
        let next = self.tools.ghost.next.take();
        let mut groups = std::mem::take(&mut self.tools.ghost.standing);
        self.tools.ghost.landing = next.as_ref().and_then(|next| self.landing(ui, stage, over, next.way, free));
        if next.is_none() && groups.is_empty() {
            return Shown::put_away(&mut self.tools.ghost.shown, gpu);
        }
        if let (Some(Next { piece: Some(piece), .. }), Some(to)) = (&next, self.tools.ghost.landing) {
            groups.insert(0, (piece.clone(), vec![Stand::turned(to.at, to.ypr, 1.0)]));
        }
        let draw: Draws<Standing> = |ghost, gpu, standing, camera| ghost.render(gpu.device, gpu.queue, standing, camera);
        let shown = &mut self.tools.ghost.shown;
        let Some(id) = Shown::picture(shown, gpu, sorted(&groups), over.camera, pixels(ui, over), draw) else { return };
        lay(ui, over, id, SHOWN);
    }

    /// The people of a cinematic, over the picture and under the ghosts.
    fn people(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, over: &Over<'_>) {
        let people = std::mem::take(&mut self.tools.ghost.people);
        let acting = &mut self.tools.ghost.acting;
        if people.is_empty() {
            return Shown::put_away(acting, gpu);
        }
        let draw: Draws<Acting> = |ghost, gpu, acting, camera| ghost.render_acting(gpu.device, gpu.queue, acting, camera);
        let Some(id) = Shown::picture(acting, gpu, cast(people), over.camera, pixels(ui, over), draw) else { return };
        lay(ui, over, id, 1.0);
    }

    /// Where the next one goes with the pointer where it is.
    fn landing(&self, ui: &Ui, stage: &dyn Stage, over: &Over<'_>, way: Way, free: bool) -> Option<Placed> {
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
                let jitter = options.jitter();
                let hit = self.level_hit(stage, &pointer)?;
                Some(placing::resolve(&options, desk.session.world().0, desk.session.markers(), hit, jitter))
            }
            Way::Press => None,
            Way::Drop => {
                let at = desk.session.surface_hit_visible(&pointer.ray, desk.layers)?;
                Some(Placed { at, ypr: [0.0; 3], turned: false })
            }
        }
    }
}

/// How large a picture over all of `over` is.
fn pixels(ui: &Ui, over: &Over<'_>) -> [u32; 2] {
    let scale = ui.io().display_framebuffer_scale();
    std::array::from_fn(|k| (over.size[k] * scale[k]).round().clamp(1.0, 8192.0) as u32)
}

/// Picture `id` over all of `over`, `shown` of it.
fn lay(ui: &Ui, over: &Over<'_>, id: ExternalTextureId, shown: f32) {
    let (a, b) = (over.origin, [over.origin[0] + over.size[0], over.origin[1] + over.size[1]]);
    ui.get_window_draw_list().add_image(id.texture_id(), a, b, [0.0; 2], [1.0; 2], theme::ink([1.0, 1.0, 1.0, shown]));
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn two_people_of_one_model_hold_it_once_and_keep_their_poses() {
        let (a, b) = (piece(), piece());
        let person = |piece: &Arc<Piece>, x: f32| Person {
            piece: piece.clone(),
            nodes: vec![Stand::turned([x, 0.0, 0.0], [0.0; 3], 1.0).matrix()],
            sphere: ([x, 0.0, 0.0], 1.0),
        };
        let (pieces, acting) = cast(vec![person(&a, 1.0), person(&b, 2.0), person(&a, 3.0)]);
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
        ghosts.landing = Some(Placed { at: [1.0, 2.0, 3.0], ypr: [std::f32::consts::FRAC_PI_2, 0.0, 0.0], turned: true });
        ghosts.world(&mut marks);
        let wires = marks.geometry().wires;
        let last = wires.iter().flat_map(|w| &w.segments).last().unwrap();
        assert!((last[1][1] - 2.0 - FACES).abs() < 1e-5 && (last[1][0] - 1.0).abs() < 1e-5, "{last:?}");
    }
}
