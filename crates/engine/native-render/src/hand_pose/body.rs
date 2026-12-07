//! The player's own body in VR: the unit's own render model, the one its
//! third-person biped draws (posed by the sim's unit nodes, so its legs
//! walk and crouch with the unit), moved under the headset and turned to
//! the arms' body heading, its head and the arms the IK draws folded away,
//! and lowered until none of its skin is near the eye
//! (docs/extensions/game/vr-head-look.md, "The own body"). Render only:
//! nothing here reaches the sim.

use frame_scene::NodeMatrix;
use frame_types::vr_tuning::OwnBody;

use super::BodyAnchor;

type V = [f32; 3];

/// What a node of the body is, by its name alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPart {
    /// `head`: the helmet. Never drawn in VR.
    Head,
    /// `neck` (an Elite's `neck1` too): where the body hangs under the
    /// headset. Never drawn in VR.
    Neck,
    /// An `l_`/`r_` node from the upper arm to the fingertips: drawn only
    /// where the IK arms do not draw that side.
    Arm { left: bool },
    /// An `l_`/`r_` thigh, calf, foot or toe.
    Leg,
    /// The pelvis, the spine, the clavicles and anything else.
    Torso,
}

impl BodyPart {
    /// Halo 2's spelling (`head`, `l_upperarm`), or the 3ds Max Biped one
    /// that converted Halo 1 models keep (`bip01 head`, `bip01 l upperarm`):
    /// the `bip01 ` prefix is dropped and a side's space read as `_`.
    pub fn from_node_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let name = match lower.strip_prefix("bip01 ") {
            Some(rest) => match rest.split_at_checked(2) {
                Some((side @ ("l " | "r "), tail)) => format!("{}_{tail}", &side[..1]),
                _ => rest.to_owned(),
            },
            None => lower.clone(),
        };
        if name.starts_with("head") {
            return Self::Head;
        }
        // An Elite's neck is two nodes, `neck` and `neck1`.
        if name.starts_with("neck") {
            return Self::Neck;
        }
        let left = if name.starts_with("l_") {
            true
        } else if name.starts_with("r_") {
            false
        } else {
            return Self::Torso;
        };
        let rest = &name[2..];
        // An Elite's leg has a third bone, the `horselink`.
        if ["thigh", "calf", "foot", "toe", "leg", "knee", "ankle", "shin", "horselink"].iter().any(|p| rest.contains(p)) {
            Self::Leg
        } else if rest.contains("clavicle") {
            Self::Torso
        } else {
            Self::Arm { left }
        }
    }
}

/// One node of the body's model: its part and its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyNode {
    /// What it is: its name's part, except that every node under a head,
    /// an arm or a leg is that head, arm or leg ([`BodyRig::new`]). `None`
    /// for an unnamed node with no such ancestor.
    pub part: Option<BodyPart>,
    pub parent: Option<usize>,
}

/// One skinned vertex of the body: up to four nodes, each with its weight
/// and the vertex in that node's rest frame (the node's inverse rest
/// matrix applied to the model-space vertex), so a pose's node matrices
/// skin it as the palette does: `Σ weight · node(local)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinVertex {
    pub influences: [(u16, f32, V); 4],
    pub count: u8,
}

/// The unit's own render model as the own body poses it: its nodes and
/// its skin, read once when the model loads (`native_first_person_load`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyRig {
    pub nodes: Vec<BodyNode>,
    /// Every section's skin, for the clearance of the eye.
    pub skin: Vec<SkinVertex>,
    /// Each section's `region/permutation/lod` uses (`;` between several),
    /// for `vr.body`; empty when not read.
    pub sections: Vec<String>,
    /// Each drawn part of each section with its own skin ([`BodyRig::add_part`]):
    /// whether it is folded away ([`BodyRig::folded_parts`]) and where it
    /// lies from the eye (`vr.body`).
    pub parts: Vec<RigPart>,
    /// Where the head and neck fold to ([`BodyRig::collar_of`],
    /// [`BodyRig::seam_collar`]): a torso
    /// node and a point in its rest frame, the middle of the seam where
    /// the neck's skin meets the torso's. `None` with no such seam: they
    /// fold onto the neck joint.
    pub collar: Option<(u16, V)>,
    /// The neck node's place in the rest pose (model space: the unit's
    /// origin, `+x` forward, `+z` up), for the eye's offset from it
    /// ([`BodyRig::eye_from_camera`]).
    pub neck_rest: Option<V>,
    /// The head node's height in the rest pose, the skull's base: skin
    /// standing above it beside the folded head ([`BodyRig::rises`]) is
    /// dropped with it. `None` with no head node.
    pub ceiling: Option<f32>,
    /// Each section's vertices by index, as the near clip skins them;
    /// `None` for one naming no node.
    pub section_skin: Vec<Vec<Option<SkinVertex>>>,
}

/// A part the near clip cut ([`BodyRig::near_clip`]): its `count`
/// cells, those `visible`, and how many it clipped.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub section: u16,
    pub part: u8,
    pub count: u16,
    pub visible: Vec<u16>,
    pub clipped: usize,
}

/// The live cuts of the own body ([`BodyRig::near_clip_cut`]), from the
/// tuning (`own_body.chest_cut`, `draw_arms_tp`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cut {
    /// A cell whose every vertex stands higher than this (world z) is not
    /// drawn.
    pub above: Option<f32>,
    /// The third-person arm parts ([`BodyRig::arm_part`]) are not drawn.
    pub hide_arm_parts: bool,
}

impl Cut {
    /// The cuts the tuning `t` asks for with the neck pivot at height
    /// `pivot_z`.
    pub fn of(t: &OwnBody, pivot_z: Option<f32>) -> Self {
        Self {
            above: pivot_z.filter(|_| t.chest_cut > 0.0).map(|z| z - t.chest_cut),
            hide_arm_parts: !t.draw_arms_tp,
        }
    }
}

/// One part of a section of the rig: the vertices its indices name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RigPart {
    pub section: u16,
    pub part: u8,
    pub skin: Vec<SkinVertex>,
    /// The triangles the part draws, by section vertex, in the order of
    /// the near clip's cells ([`BodyRig::near_clip`]): the loader draws
    /// each as one subpart of the part. Empty with none set.
    pub cells: Vec<[u16; 3]>,
}

/// The skin vertex of `position` (model space) with `indices` and
/// `weights`, each influence in its node's rest frame. Influences naming
/// no node, or weighing nothing, are dropped and the rest renormalised;
/// `None` when none is left.
fn skin_vertex(inverse_rest: &[NodeMatrix], position: V, indices: [u16; 4], weights: [f32; 4]) -> Option<SkinVertex> {
    let mut v = SkinVertex { influences: [(0, 0.0, [0.0; 3]); 4], count: 0 };
    let mut total = 0.0;
    for (&node, &w) in indices.iter().zip(&weights) {
        let Some(rest) = inverse_rest.get(usize::from(node)).filter(|_| w > 0.0 && w.is_finite()) else { continue };
        v.influences[usize::from(v.count)] = (node, w, rest.point(position));
        v.count += 1;
        total += w;
    }
    if v.count == 0 {
        return None;
    }
    for influence in &mut v.influences[..usize::from(v.count)] {
        influence.1 /= total;
    }
    Some(v)
}

/// The most skin vertices a rig keeps: beyond it every `n`th is kept.
pub const SKIN_LIMIT: usize = 16384;

impl BodyRig {
    /// The rig of a model whose nodes have `names` and `parents` (`-1` a
    /// root) and inverse rest matrices `inverse_rest`, and whose vertices
    /// are (model-space position, model node indices, weights). A node's
    /// part is its name's ([`BodyPart::from_node_name`]) unless an
    /// ancestor is a head, an arm or a leg: then it is that ancestor's, so
    /// an Elite's mandibles go with its head and every finger, whatever
    /// its name, with its arm. Influences naming no node, or weighing
    /// nothing, are dropped and the rest renormalised.
    pub fn new(
        names: &[Option<&str>],
        parents: &[i16],
        inverse_rest: &[NodeMatrix],
        vertices: impl IntoIterator<Item = (V, [u16; 4], [f32; 4])>,
    ) -> Self {
        let n = names.len();
        let parent = |i: usize| parents.get(i).and_then(|&p| usize::try_from(p).ok()).filter(|&p| p < n && p != i);
        let own: Vec<Option<BodyPart>> = names.iter().map(|name| name.map(BodyPart::from_node_name)).collect();
        let nodes: Vec<BodyNode> = (0..n)
            .map(|i| {
                // A head at or above the node, else the nearest arm or leg
                // at or above it; the walk stops at a cycle in a broken tag.
                let mut at = Some(i);
                let (mut head, mut limb) = (false, None);
                for _ in 0..n {
                    let Some(j) = at else { break };
                    match own[j] {
                        Some(BodyPart::Head) => head = true,
                        Some(part @ (BodyPart::Arm { .. } | BodyPart::Leg)) => limb = limb.or(Some(part)),
                        _ => {}
                    }
                    at = parent(j);
                }
                let part = if head { Some(BodyPart::Head) } else { limb.or(own[i]) };
                BodyNode { part, parent: parent(i) }
            })
            .collect();
        let find = |want: BodyPart| nodes.iter().position(|n| n.part == Some(want));
        let neck_rest = find(BodyPart::Neck).or_else(|| find(BodyPart::Head)).and_then(|i| rest_position(inverse_rest.get(i)?));
        let ceiling = find(BodyPart::Head).and_then(|i| rest_position(inverse_rest.get(i)?)).map(|p| p[2]);
        let mut skin: Vec<SkinVertex> = vertices
            .into_iter()
            .filter_map(|(position, indices, weights)| skin_vertex(inverse_rest, position, indices, weights))
            .collect();
        if skin.len() > SKIN_LIMIT {
            let step = skin.len().div_ceil(SKIN_LIMIT);
            skin = skin.into_iter().step_by(step).collect();
        }
        let collar = Self::collar_of(&nodes, &skin);
        Self { nodes, skin, sections: Vec::new(), parts: Vec::new(), collar, neck_rest, ceiling, section_skin: Vec::new() }
    }

    /// The eye's offset from the neck node, `[forward, up]`, with the
    /// unit's first-person camera `camera_height` over its origin (the
    /// biped's standing camera height, `bipd +0x218`, where retail puts
    /// the first-person camera on the unit's vertical axis): up, that
    /// height over the neck node; forward, the axis ahead of the neck
    /// node, none when the node is ahead of it. The head pivots on the
    /// neck node with the headset, so these are the eye's offset from the
    /// pivot in the head's frame. `None` with no neck or head node, or a
    /// camera not above the neck.
    pub fn eye_from_camera(&self, camera_height: f32) -> Option<[f32; 2]> {
        let neck = self.neck_rest?;
        let eye = [(-neck[0]).max(0.0), camera_height - neck[2]];
        (eye.iter().all(|c| c.is_finite()) && eye[1] > 0.0).then_some(eye)
    }

    /// The collar from shared skin: of the skin vertices the head or neck
    /// share with a torso or leg node (an Elite's head sections share a
    /// few with `spine1`), each by its heaviest such node, the node most of
    /// them hang on and the mean of their places in its rest frame.
    /// Folding the head and the neck there, rather than onto the neck
    /// joint, lays the neck's skin across the collar's opening as a cap,
    /// so looking down shows no hole into the torso. A model whose neck
    /// skin is wholly the neck's (the Chief's) shares none: the loader
    /// finds its collar by the mesh's edges ([`BodyRig::seam_collar`]).
    pub fn collar_of(nodes: &[BodyNode], skin: &[SkinVertex]) -> Option<(u16, V)> {
        let head = |n: u16| is_head(nodes, n);
        collar_mean(nodes, skin.iter().filter(|v| v.influences[..usize::from(v.count)].iter().any(|i| head(i.0))))
    }

    /// The collar from the mesh: `seam` holds the vertices on the torso's
    /// side of a triangle that also has a head or neck vertex (the
    /// collar's ring where the Chief's neck, skinned to `neck` and `head`
    /// alone, joins his chest, skinned to `spine1` alone), as (model-space
    /// position, model node indices, weights). Their mean, in the frame
    /// of the torso node most hang on, is the rig's collar. With no seam
    /// the collar is left as it was.
    pub fn seam_collar(&mut self, inverse_rest: &[NodeMatrix], seam: impl IntoIterator<Item = (V, [u16; 4], [f32; 4])>) {
        let skin: Vec<SkinVertex> = seam
            .into_iter()
            .filter_map(|(position, indices, weights)| skin_vertex(inverse_rest, position, indices, weights))
            .collect();
        if let Some(collar) = collar_mean(&self.nodes, skin.iter()) {
            self.collar = Some(collar);
        }
    }

    /// Whether a vertex with `indices` and `weights` hangs at all on the
    /// head or the neck.
    pub fn on_head(&self, indices: [u16; 4], weights: [f32; 4]) -> bool {
        indices.iter().zip(&weights).any(|(&n, &w)| w > 0.0 && is_head(&self.nodes, n))
    }

    /// Whether part `part` of section `section` hangs mostly on the arms:
    /// the third-person arms, drawn whole when the IK leaves an arm to
    /// them.
    pub fn arm_part(&self, section: u16, part: u8) -> bool {
        self.parts.iter().find(|p| p.section == section && p.part == part).is_some_and(|p| {
            !p.skin.is_empty() && p.skin.iter().map(|v| weight_on(v, |n| is_arm(&self.nodes, n))).sum::<f32>() > 0.5 * p.skin.len() as f32
        })
    }

    /// Whether the own body draws no triangle with the vertex of model
    /// node `indices` and `weights`: more than half its weight hangs on
    /// the head and the neck, or, in a part that is not an arm's
    /// ([`BodyRig::arm_part`]), on them and the arms. Those nodes fold to
    /// a point with no axes ([`pose`]), where such a vertex would shade
    /// black: the neck's ring into the collar drew as a dark funnel.
    pub fn drops(&self, indices: [u16; 4], weights: [f32; 4], arm_part: bool) -> bool {
        let (mut total, mut hidden) = (0.0f32, 0.0f32);
        for (&n, &w) in indices.iter().zip(&weights) {
            if !(w > 0.0) || usize::from(n) >= self.nodes.len() {
                continue;
            }
            total += w;
            if is_head(&self.nodes, n) || (!arm_part && is_arm(&self.nodes, n)) {
                hidden += w;
            }
        }
        total > 0.0 && hidden > 0.5 * total
    }

    /// The shoulder sockets (right, left) where `nodes` put them: each
    /// side's arm root, its topmost arm node (the upper arm; the clavicle
    /// is the torso's). The first-person arms root there
    /// (`arms::Scene::shoulders`). `None` for a side with no arm node.
    pub fn shoulders(&self, nodes: &[NodeMatrix]) -> [Option<V>; 2] {
        [false, true].map(|left| {
            let arm = |i: usize| self.nodes.get(i).is_some_and(|n| n.part == Some(BodyPart::Arm { left }));
            (0..self.nodes.len())
                .find(|&i| arm(i) && !self.nodes[i].parent.is_some_and(arm))
                .and_then(|i| nodes.get(i))
                .map(|n| n.position)
                .filter(|p| p.iter().all(|c| c.is_finite()))
        })
    }

    /// Whether a vertex at model-space rest `position` stands above the
    /// head node ([`BodyRig::ceiling`]): outside the arms' parts the own
    /// body drops it with the head and the neck. An Elite's armour
    /// rising beside its head would stand above the eye.
    pub fn rises(&self, position: V) -> bool {
        self.ceiling.is_some_and(|c| position[2] > c)
    }

    /// Adds the next section's vertices by index, as [`BodyRig::new`]
    /// takes them, for the near clip.
    pub fn add_section_skin(&mut self, inverse_rest: &[NodeMatrix], vertices: impl IntoIterator<Item = (V, [u16; 4], [f32; 4])>) {
        let skin = vertices.into_iter().map(|(position, indices, weights)| skin_vertex(inverse_rest, position, indices, weights)).collect();
        self.section_skin.push(skin);
    }

    /// Gives part `part` of section `section` its triangles, the near
    /// clip's cells.
    /// Its skin becomes the vertices those triangles name (with the
    /// section's skin known and any named), so its fold and its bounds
    /// (`vr.body`) are those of what it draws.
    pub fn set_cells(&mut self, section: u16, part: u8, cells: Vec<[u16; 3]>) {
        let Some(p) = self.parts.iter_mut().find(|p| p.section == section && p.part == part) else { return };
        if let Some(by_index) = self.section_skin.get(usize::from(section)) {
            let mut used: Vec<u16> = cells.iter().flatten().copied().collect();
            used.sort_unstable();
            used.dedup();
            let mut skin: Vec<SkinVertex> = used.into_iter().filter_map(|i| by_index.get(usize::from(i)).copied().flatten()).collect();
            if skin.len() > SKIN_LIMIT {
                let step = skin.len().div_ceil(SKIN_LIMIT);
                skin = skin.into_iter().step_by(step).collect();
            }
            if !skin.is_empty() {
                p.skin = skin;
            }
        }
        p.cells = cells;
    }

    /// The near clip: of each drawn part (not folded away) with cells,
    /// the cells (triangles) none of whose vertices `nodes` put nearer
    /// `eye` than `near`. Only the parts that lose a cell are listed; a
    /// part of more cells than a subpart mask counts is not clipped. The
    /// body hangs where the neck pivot puts it, and what reaches the eye
    /// is not drawn, rather than the body moved away.
    pub fn near_clip(&self, nodes: &[NodeMatrix], eye: V, near: f32) -> Vec<Clip> {
        self.near_clip_cut(nodes, eye, near, &Cut::default())
    }

    /// [`BodyRig::near_clip`] with the live cuts `cut` as well: the cells
    /// wholly above its height, and every cell of an arm part.
    pub fn near_clip_cut(&self, nodes: &[NodeMatrix], eye: V, near: f32, cut: &Cut) -> Vec<Clip> {
        let folded = self.folded_parts(nodes);
        let mut near_of: Vec<Option<Vec<bool>>> = vec![None; self.section_skin.len()];
        let mut high_of: Vec<Option<Vec<bool>>> = vec![None; self.section_skin.len()];
        let mut out = Vec::new();
        for p in &self.parts {
            if p.cells.is_empty() || folded.contains(&(p.section, p.part)) {
                continue;
            }
            let Ok(count) = u16::try_from(p.cells.len()) else { continue };
            if cut.hide_arm_parts && self.arm_part(p.section, p.part) {
                out.push(Clip { section: p.section, part: p.part, count, clipped: p.cells.len(), visible: Vec::new() });
                continue;
            }
            let Some(slot) = near_of.get_mut(usize::from(p.section)) else { continue };
            let flags = slot.get_or_insert_with(|| {
                self.section_skin[usize::from(p.section)]
                    .iter()
                    .map(|v| v.as_ref().is_some_and(|v| length(sub(skin_point(v, nodes), eye)) < near))
                    .collect()
            });
            let high = cut.above.map(|limit| {
                high_of[usize::from(p.section)].get_or_insert_with(|| {
                    self.section_skin[usize::from(p.section)]
                        .iter()
                        .map(|v| v.as_ref().is_some_and(|v| skin_point(v, nodes)[2] > limit))
                        .collect()
                })
            });
            let at = |flags: &[bool], i: u16| flags.get(usize::from(i)).copied().unwrap_or(false);
            let visible: Vec<u16> = (0..count)
                .filter(|&k| {
                    let cell = &p.cells[usize::from(k)];
                    !cell.iter().any(|&i| at(flags, i)) && !high.as_ref().is_some_and(|h| cell.iter().all(|&i| at(h, i)))
                })
                .collect();
            if visible.len() < p.cells.len() {
                out.push(Clip { section: p.section, part: p.part, count, clipped: p.cells.len() - visible.len(), visible });
            }
        }
        out
    }

    /// Adds part `part` of section `section`, whose vertices are
    /// (model-space position, model node indices, weights) as
    /// [`BodyRig::new`] takes them. Each part keeps at most
    /// [`SKIN_LIMIT`] vertices, every `n`th beyond it.
    pub fn add_part(
        &mut self,
        inverse_rest: &[NodeMatrix],
        section: u16,
        part: u8,
        vertices: impl IntoIterator<Item = (V, [u16; 4], [f32; 4])>,
    ) {
        let mut skin: Vec<SkinVertex> = vertices
            .into_iter()
            .filter_map(|(position, indices, weights)| skin_vertex(inverse_rest, position, indices, weights))
            .collect();
        if skin.len() > SKIN_LIMIT {
            let step = skin.len().div_ceil(SKIN_LIMIT);
            skin = skin.into_iter().step_by(step).collect();
        }
        self.parts.push(RigPart { section, part, skin, cells: Vec::new() });
    }

    /// The parts most of whose skin weight hangs on folded nodes (scale 0
    /// in `nodes`, as [`pose`] folds the head, the neck and the arms the
    /// IK draws): the helmet and head, and the third-person arms with the
    /// straps that join them to the chest. The walk draws none of them. A
    /// part that is mostly torso or legs draws, its folded vertices
    /// tapering to their joints. A part with no skin read is never folded.
    /// A part of a section only the `head` or `helmet` region uses
    /// ([`BodyRig::sections`]) folds whatever its weights: the Elite's
    /// head region has a collar ring hung on its spine that the eye,
    /// looking down, would see from inside.
    pub fn folded_parts(&self, nodes: &[NodeMatrix]) -> Vec<(u16, u8)> {
        let folded = |node: u16| nodes.get(usize::from(node)).is_some_and(|n| n.scale == 0.0);
        self.parts
            .iter()
            .filter(|p| {
                if self.head_section(p.section) {
                    return true;
                }
                let on_folded: f32 = p
                    .skin
                    .iter()
                    .flat_map(|v| &v.influences[..usize::from(v.count)])
                    .filter(|&&(node, _, _)| folded(node))
                    .map(|&(_, w, _)| w)
                    .sum();
                !p.skin.is_empty() && on_folded > 0.5 * p.skin.len() as f32
            })
            .map(|p| (p.section, p.part))
            .collect()
    }

    /// Whether the draw draws section `s`: one of the finest level every
    /// region has a section at, the level the world draw picks for the
    /// body (render-bridge `sections::finest_lod`). Each level of detail
    /// is a whole body, so a vertex of another level stands where no
    /// drawn triangle is. Every section with no label read.
    pub fn drawn_section(&self, s: u16) -> bool {
        fn uses(label: &str) -> impl Iterator<Item = (&str, u8)> {
            label.split(';').filter_map(|u| {
                let mut names = u.split('/');
                let region = names.next()?;
                Some((region, names.nth(1)?.parse::<u8>().ok()?))
            })
        }
        let mut regions: Vec<(&str, Vec<u8>)> = Vec::new();
        for (region, lod) in self.sections.iter().flat_map(|l| uses(l)) {
            match regions.iter_mut().find(|(r, _)| *r == region) {
                Some((_, lods)) => lods.push(lod),
                None => regions.push((region, vec![lod])),
            }
        }
        if regions.is_empty() {
            return true;
        }
        let finest = (0..=u8::MAX).rev().find(|l| regions.iter().all(|(_, lods)| lods.contains(l)));
        self.sections.get(usize::from(s)).is_some_and(|l| uses(l).any(|(_, lod)| Some(lod) == finest))
    }

    /// Whether only the `head` and `helmet` regions use section `s`
    /// (its [`BodyRig::sections`] label); `false` with no label read.
    fn head_section(&self, s: u16) -> bool {
        self.sections.get(usize::from(s)).is_some_and(|label| {
            !label.is_empty() && label.split(';').all(|u| matches!(u.split('/').next(), Some("head" | "helmet")))
        })
    }

    /// The node the body hangs under the headset by: its neck, else its
    /// head.
    fn neck(&self) -> Option<usize> {
        let find = |want: BodyPart| self.nodes.iter().position(|n| n.part == Some(want));
        find(BodyPart::Neck).or_else(|| find(BodyPart::Head))
    }
}

/// The share of `v`'s weight on the nodes `on` picks (its influences
/// weigh 1 together).
fn weight_on(v: &SkinVertex, on: impl Fn(u16) -> bool) -> f32 {
    v.influences[..usize::from(v.count)].iter().filter(|i| on(i.0)).map(|i| i.1).sum()
}

/// Where a node stands in the rest pose, from its inverse rest matrix:
/// the point that matrix takes to the origin.
fn rest_position(inverse: &NodeMatrix) -> Option<V> {
    let p = inverse.position;
    let back = |axis: V| -dot(axis, p) / inverse.scale;
    let at = [back(inverse.forward), back(inverse.left), back(inverse.up)];
    (inverse.scale != 0.0 && at.iter().all(|c| c.is_finite())).then_some(at)
}

/// Whether node `n` is an arm's.
fn is_arm(nodes: &[BodyNode], n: u16) -> bool {
    matches!(nodes.get(usize::from(n)).and_then(|n| n.part), Some(BodyPart::Arm { .. }))
}

/// Whether node `n` is the head, under it, or the neck.
fn is_head(nodes: &[BodyNode], n: u16) -> bool {
    matches!(nodes.get(usize::from(n)).and_then(|n| n.part), Some(BodyPart::Head | BodyPart::Neck))
}

/// Of `vertices`, each by its heaviest torso or leg node (not the head,
/// the neck or an arm), the node most hang on and the mean of their
/// places in its rest frame.
fn collar_mean<'a>(nodes: &[BodyNode], vertices: impl Iterator<Item = &'a SkinVertex>) -> Option<(u16, V)> {
    let torso = |n: u16| {
        usize::from(n) < nodes.len() && !is_head(nodes, n) && !matches!(nodes[usize::from(n)].part, Some(BodyPart::Arm { .. }))
    };
    let mut seams: Vec<(u16, V, usize)> = Vec::new();
    for v in vertices {
        let influences = &v.influences[..usize::from(v.count)];
        let Some(&(node, _, local)) = influences.iter().filter(|i| torso(i.0)).max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        match seams.iter_mut().find(|s| s.0 == node) {
            Some(s) => {
                for k in 0..3 {
                    s.1[k] += local[k];
                }
                s.2 += 1;
            }
            None => seams.push((node, local, 1)),
        }
    }
    let (node, sum, n) = seams.into_iter().max_by_key(|s| s.2)?;
    let mean = sum.map(|c| c / n as f32);
    mean.iter().all(|c| c.is_finite()).then_some((node, mean))
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

/// The yaw of `v` across the floor, `None` for a vertical one.
fn yaw_of(v: V) -> Option<f32> {
    (v[0].hypot(v[1]) > 1e-6).then(|| v[1].atan2(v[0]))
}

/// The eye's offset from the neck pivot, `[forward, up]` in the head's
/// frame: from the unit's first-person camera height
/// ([`BodyRig::eye_from_camera`]), else the tuning's. [`pose`] takes it
/// from the tuning it is given: the caller puts it there
/// ([`OwnBody::with_eye`]).
pub fn eye_from_neck(rig: &BodyRig, camera_height: Option<f32>, t: &OwnBody) -> [f32; 2] {
    camera_height.and_then(|h| rig.eye_from_camera(h)).unwrap_or([t.eye_forward, t.eye_above])
}

/// The neck pivot under a headset `head` (the eye, its forward and up):
/// the head is a rigid body that turns on the neck, its eyes `eye`
/// (`[forward, up]`) from it in its own frame, so the pivot is the eye
/// less that offset turned with the head. Looking down carries the eyes
/// forward and down from the pivot, past the collar, over the chest.
pub fn neck_pivot(head: &NodeMatrix, eye: [f32; 2]) -> V {
    let unit = |a: V| {
        let n = length(a);
        if n > 0.0 { [a[0] / n, a[1] / n, a[2] / n] } else { a }
    };
    let (f, u) = (unit(head.forward), unit(head.up));
    let e = head.position;
    std::array::from_fn(|k| e[k] - f[k] * eye[0] - u[k] * eye[1])
}

/// The rigid move that takes the unit's body (its neck at `neck`, facing
/// `facing`) to the neck `pivot` ([`neck_pivot`]), less `t.torso_back`
/// along the heading and `t.torso_down` down, the height taken only
/// `follow_height` of the way from the unit's own neck, turned about the
/// vertical from the unit's facing to the heading: upright, the body's
/// yaw alone, never the head's pitch or roll.
pub fn place(neck: V, facing: V, anchor: &BodyAnchor, pivot: V, t: &OwnBody) -> Option<NodeMatrix> {
    let turn = yaw_of(anchor.heading)? - yaw_of(facing)?;
    let (s, c) = turn.sin_cos();
    let r = NodeMatrix { scale: 1.0, forward: [c, s, 0.0], left: [-s, c, 0.0], up: [0.0, 0.0, 1.0], position: [0.0; 3] };
    // Hung `torso_back` behind the pivot along the heading and
    // `torso_down` below it.
    let h = (anchor.heading[0] * anchor.heading[0] + anchor.heading[1] * anchor.heading[1]).sqrt();
    let back = if h > 0.0 { [anchor.heading[0] / h * t.torso_back, anchor.heading[1] / h * t.torso_back] } else { [0.0; 2] };
    let to = [pivot[0] - back[0], pivot[1] - back[1], neck[2] + (pivot[2] - t.torso_down - neck[2]) * t.follow_height];
    let turned = r.point(neck);
    let m = NodeMatrix { position: sub(to, turned), ..r };
    m.is_finite().then_some(m)
}

/// A node folded away: no axes and no scale, so every draw (the palette,
/// which multiplies by the scale, and one that reads the axes alone) puts
/// all its skin on `at`.
fn folded(at: V) -> NodeMatrix {
    NodeMatrix { scale: 0.0, forward: [0.0; 3], left: [0.0; 3], up: [0.0; 3], position: at }
}

/// Why [`pose`] drew no body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotPosed {
    /// The rig has no neck or head node, or not one node per pose node.
    NoNeck,
    /// The heading or the unit's facing is vertical, or the move is not
    /// finite.
    NoHeading,
}

/// The own body as [`pose`] left it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posed {
    /// The rigid move from the unit's pose to the drawn body.
    pub moved: NodeMatrix,
    /// The neck pivot ([`neck_pivot`]), world, before the drop.
    pub pivot: V,
    /// The nearest of its drawn skin to the eye, before the near clip.
    pub nearest: f32,
}

/// Poses the body's `nodes` (world, as the sim posed the unit)
/// for the headset:
///
/// 1. each moved by [`place`] (`facing` the unit's forward) to hang from
///    the neck pivot ([`neck_pivot`], the eye `t.eye_forward` and
///    `t.eye_above` from it: [`eye_from_neck`]);
/// 2. its head and neck, and the arms of the sides in `hide_arms` (right,
///    left), folded ([`folded`]) where they meet the drawn body: the head
///    and neck onto the collar ([`BodyRig::collar_of`]; the neck joint
///    with none), each arm onto its shoulder joint, so the skin they share
///    with it tapers there instead of reaching for a far point, and the
///    neck's skin closes over the collar's opening;
/// 3. nothing moved for the eye: what reaches within `near_eye` of it is
///    cut by the near clip ([`BodyRig::near_clip`]).
///
/// The nodes are left untouched when it returns an error.
pub fn pose(nodes: &mut [NodeMatrix], rig: &BodyRig, facing: V, anchor: &BodyAnchor, hide_arms: [bool; 2], t: &OwnBody) -> Result<Posed, NotPosed> {
    if rig.nodes.len() != nodes.len() {
        return Err(NotPosed::NoNeck);
    }
    let neck = rig.neck().ok_or(NotPosed::NoNeck)?;
    let pivot = neck_pivot(&anchor.head, [t.eye_forward, t.eye_above]);
    let m = place(nodes[neck].position, facing, anchor, pivot, t).ok_or(NotPosed::NoHeading)?;
    let hidden = |i: usize| match rig.nodes[i].part {
        Some(BodyPart::Head | BodyPart::Neck) => true,
        Some(BodyPart::Arm { left }) => hide_arms[usize::from(left)],
        _ => false,
    };
    let moved: Vec<NodeMatrix> = nodes.iter().map(|n| m.compose(n)).collect();
    let collar = rig
        .collar
        .filter(|&(node, _)| usize::from(node) < moved.len() && !hidden(usize::from(node)))
        .map(|(node, local)| moved[usize::from(node)].point(local));
    let mut posed = moved.clone();
    for (i, node) in posed.iter_mut().enumerate() {
        if !hidden(i) {
            continue;
        }
        // The topmost hidden node of the chain this one hangs in.
        let mut root = i;
        for _ in 0..nodes.len() {
            match rig.nodes[root].parent.filter(|&p| hidden(p)) {
                Some(p) => root = p,
                None => break,
            }
        }
        // The head and neck on the collar, an arm on its shoulder.
        let at = match rig.nodes[root].part {
            Some(BodyPart::Head | BodyPart::Neck) => collar.unwrap_or(moved[root].position),
            _ => moved[root].position,
        };
        *node = folded(at);
    }
    let eye = anchor.head.position;
    let relative = |posed: &[NodeMatrix]| -> Vec<V> {
        if rig.skin.is_empty() {
            // No skin read: the drawn joints stand in for it.
            return (0..posed.len()).filter(|&i| !hidden(i)).map(|i| sub(posed[i].position, eye)).collect();
        }
        // A vertex mostly on hidden nodes is not drawn (`BodyRig::drops`).
        skinned(rig, posed)
            .into_iter()
            .zip(&rig.skin)
            .filter(|(_, v)| weight_on(v, |n| hidden(usize::from(n))) <= 0.5)
            .map(|(p, _)| sub(p, eye))
            .collect()
    };
    let nearest = relative(&posed).iter().map(|q| length(*q)).fold(f32::INFINITY, f32::min);
    nodes.copy_from_slice(&posed);
    Ok(Posed { moved: m, nearest, pivot })
}

#[cfg(test)]
mod tests;

/// Every vertex of `rig`'s skin as `nodes` draw it (world): each
/// influence's node applied to the vertex in its rest frame, weighted, as
/// the palette's rows skin it.
pub fn skinned(rig: &BodyRig, nodes: &[NodeMatrix]) -> Vec<V> {
    skin_points(&rig.skin, nodes)
}

/// A vertex as `nodes` draw it (world).
fn skin_point(v: &SkinVertex, nodes: &[NodeMatrix]) -> V {
    let mut p = [0.0; 3];
    for &(node, w, local) in &v.influences[..usize::from(v.count)] {
        let Some(n) = nodes.get(usize::from(node)) else { continue };
        let q = n.point(local);
        for k in 0..3 {
            p[k] += w * q[k];
        }
    }
    p
}

/// Every vertex of `skin` as `nodes` draw it (world).
fn skin_points(skin: &[SkinVertex], nodes: &[NodeMatrix]) -> Vec<V> {
    skin.iter().map(|v| skin_point(v, nodes)).collect()
}

/// The newest own-body extract, for `vr.body`
/// (docs/extensions/agent/agent-api-input.md): what was read, how it was
/// posed and what was drawn. Every extract with the gun at the hand
/// replaces it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// What the extract did: `drawn`, or why no body drew (`off`,
    /// `no_row`, `no_set`, `refused`, `unloaded`, `no_rig`, `no_hand`, `no_anchor`,
    /// `node_count`, `not_posed`, `no_row_left`, `error`).
    pub outcome: &'static str,
    /// The detail of a `not_posed` or `node_count` outcome.
    pub detail: Option<String>,
    /// Who wrote the row: `retail` (the guest's pose gather) or `own`
    /// (`own_body::write_row`); `None` with no row.
    pub row: Option<&'static str>,
    pub row_index: Option<u32>,
    /// The row's model datum, its node count (`mode +0x48`) and the
    /// rig's, and the node matrices the unit's pose holds
    /// (`body +0x114 / 0x34`).
    pub model: Option<u32>,
    pub model_nodes: Option<u32>,
    pub rig_nodes: usize,
    pub unit_nodes: Option<u32>,
    /// The unit's body flags (`+4`): bit 30 set and bit 29 clear is the
    /// pose waiting to be evaluated (`palette::object_pose`'s dirty pose),
    /// so its node block may be stale.
    pub unit_flags: Option<u32>,
    /// The unit's forward (body `+0x70`), the headset's eye and the body
    /// heading, and the neck pivot ([`neck_pivot`]) before the drop.
    pub facing: Option<V>,
    pub eye: Option<V>,
    pub heading: Option<V>,
    pub neck_pivot: Option<V>,
    /// The eye's offset from the pivot, `[forward, up]` in the head's
    /// frame ([`eye_from_neck`]), and the unit's first-person camera
    /// height it came from (`bipd +0x218`; `None`: the tuning's).
    pub eye_from_neck: Option<[f32; 2]>,
    pub camera_height: Option<f32>,
    /// The neck pivot in eye space (forward, left, up of the head).
    pub neck_pivot_eye: Option<V>,
    /// The sternum: of the drawn vertices whose heaviest node is the
    /// torso's, above the middle of the root and the neck, the one
    /// farthest along the heading; in eye space, and the angle in degrees
    /// from the view direction to it.
    pub sternum_eye: Option<V>,
    pub sternum_angle: Option<f32>,
    /// The tuning's `torso_back` and `torso_down` the body was hung by
    /// from the pivot ([`place`]).
    pub torso_back: Option<f32>,
    pub torso_down: Option<f32>,
    /// The tuning's `chest_cut` and `draw_arms_tp`, and the arm
    /// IK's `upper_arm` ([`Cut`]).
    pub chest_cut: Option<f32>,
    pub draw_arms_tp: Option<bool>,
    pub upper_arm: Option<bool>,
    /// The first-person arms' roots (right, left; world) and where each
    /// came from: `body` (the own body's shoulder socket,
    /// [`BodyRig::shoulders`]) or `head` (`arms::shoulder`)
    /// ([`publish_shoulders`]).
    pub shoulders: [Option<V>; 2],
    pub shoulder_sources: [Option<&'static str>; 2],
    pub nearest: Option<f32>,
    /// The triangles the near clip cut this extract (`near_eye`).
    pub clipped: usize,
    /// The nearest vertex to the eye of the parts the walk draws (of the
    /// drawn level of detail and not folded away), world units; `None`
    /// with no part read.
    pub nearest_drawn: Option<f32>,
    /// The move from the unit's pose to the drawn body.
    pub moved: Option<NodeMatrix>,
    /// Each node: its part, whether it is folded, and its world position
    /// in the unit's pose and as drawn.
    pub nodes: Vec<ReportNode>,
    /// The skinned vertices as drawn, relative to the eye: the least and
    /// the greatest on each axis, and how many.
    pub skin_min: Option<V>,
    pub skin_max: Option<V>,
    pub skin_count: usize,
    /// What the first-person walk drew of the body's row: its parts
    /// (section, part) and whether the instance took the posed nodes.
    pub drawn_parts: Vec<(u16, u8)>,
    pub instance_posed: Option<bool>,
    /// The model's sections as `region/permutation/lod`
    /// ([`BodyRig::sections`]).
    pub sections: Vec<String>,
    /// Each part of the rig: its region and permutation, whether it is
    /// folded away and whether the walk drew it, and its skin's bounds in
    /// eye space.
    pub parts: Vec<ReportPart>,
    /// The first-person loader's state for the row's model; `None` before
    /// the first draw that asked.
    pub load: Option<ModelLoad>,
}

/// The first-person loader's state for one model (`vr.body`'s `load`):
/// whether the draw asked for it, whether it went to the load worker and
/// how often, whether it is loaded or waiting to be swapped in, and why it
/// failed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelLoad {
    /// In the loader's `requested` set: the draw asked for it this map.
    pub asked: bool,
    /// Sent to the load worker (`tried`).
    pub tried: bool,
    /// Times it was sent, the first included.
    pub sends: u32,
    /// In the live set's definitions.
    pub loaded: bool,
    /// In a built set waiting to be swapped in.
    pub pending: bool,
    /// Why the worker could not build it.
    pub failed: Option<String>,
    /// The load worker is running.
    pub worker: bool,
    /// What the worker is doing: empty while it sleeps, else `lane`,
    /// `opening`, `loading 0x...` or `stopped: ...`.
    pub phase: String,
    /// For a model the worker left out: the tag the datum resolved to
    /// (`native_map::tag_of`), as `group datum name`, or why none did.
    pub tag: Option<String>,
}

/// One part of [`Report`]: a part of a section of the body's model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportPart {
    pub section: u16,
    pub part: u8,
    /// The region and permutation of the section's first use
    /// ([`BodyRig::sections`]); `-` when the model names none.
    pub region: String,
    pub permutation: String,
    /// Most of its skin weight hangs on folded nodes
    /// ([`BodyRig::folded_parts`]): the walk does not draw it.
    pub folded: bool,
    /// The first-person walk drew it this extract ([`publish_draw`]).
    pub drawn: bool,
    /// Its skin as drawn in eye space (world units along the headset's
    /// forward, left and up from the eye): the least and the greatest on
    /// each axis, and how many vertices. `None` with no skin.
    pub eye_min: Option<V>,
    pub eye_max: Option<V>,
    pub vertices: usize,
    /// Its triangles the near clip cut.
    pub clipped: usize,
    /// Its triangles the draw keeps (not cut by the near clip or the live
    /// cuts), and of those, the ones whose geometric normal
    /// `(b - a) x (c - a)` points at the eye ([`facing_cells`]). An eye
    /// inside a closed shell sees every face from its back: `facing` 0 or
    /// `kept` there, where from outside about half face it. 0 for a folded
    /// part or one with no cells.
    pub kept: usize,
    pub facing: usize,
    /// Why it was not drawn ([`part_why`]); `None` when drawn.
    pub why: Option<String>,
}

/// What the first-person walk made of the own body's records, for each
/// part's `why` ([`part_why`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawWhy {
    /// The sections with a record this extract, each with the reason the
    /// item walk left the whole record out (`None`: it walked it).
    pub sections: Vec<(u16, Option<String>)>,
    /// The parts the item walk or the draw left out, with the reason.
    pub parts: Vec<((u16, u8), String)>,
    /// The records the walk wrote, and how many of them were read (at
    /// most 32).
    pub records: (u32, u32),
}

/// Why part `part` of section `section` did not draw: `None` when
/// `drawn`; folded away; the reason the walk gave it or its record; or
/// its section with no record (the region drew another permutation or
/// level of detail, or the record was past the 32 read).
pub fn part_why(section: u16, part: u8, drawn: bool, folded: bool, why: &DrawWhy) -> Option<String> {
    if drawn {
        return None;
    }
    if folded {
        return Some("folded: most of its skin hangs on folded nodes".into());
    }
    if let Some((_, w)) = why.parts.iter().find(|(k, _)| *k == (section, part)) {
        return Some(w.clone());
    }
    match why.sections.iter().find(|(s, _)| *s == section) {
        Some((_, Some(w))) => Some(format!("its record was left out: {w}")),
        Some((_, None)) => Some("its record was walked and made no item of it".into()),
        None if why.records.0 > why.records.1 => Some(format!(
            "its section has no record read: the walk wrote {} records and {} are read; or its region drew another permutation or level of detail",
            why.records.0, why.records.1
        )),
        None => Some("its section has no record: its region drew another permutation or level of detail".into()),
    }
}

/// One node of [`Report`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportNode {
    pub part: Option<BodyPart>,
    pub parent: Option<usize>,
    pub folded: bool,
    pub unit: V,
    /// The node's scale in the unit's pose.
    pub unit_scale: f32,
    pub drawn: V,
}

static REPORT: std::sync::Mutex<Option<Report>> = std::sync::Mutex::new(None);

fn report_lock() -> std::sync::MutexGuard<'static, Option<Report>> {
    REPORT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Publishes an extract's report, replacing the one before.
pub fn publish(mut report: Report) {
    let mut lock = report_lock();
    if let Some(old) = lock.as_ref() {
        if old.model == report.model {
            report.load = report.load.take().or_else(|| old.load.clone());
        }
    }
    *lock = Some(report);
}

/// The model of the newest report, for the loader's state.
pub fn report_model() -> Option<u32> {
    report_lock().as_ref().and_then(|r| r.model)
}

/// Adds the loader's state for the report's model to the newest report.
pub fn publish_load(load: Option<ModelLoad>) {
    if let Some(r) = report_lock().as_mut() {
        r.load = load;
    }
}

/// Adds what the walk drew of the body to the newest report, marking
/// each drawn part of [`Report::parts`].
pub fn publish_draw(parts: Vec<(u16, u8)>, instance_posed: Option<bool>, why: &DrawWhy) {
    if let Some(r) = report_lock().as_mut() {
        for p in &mut r.parts {
            p.drawn = parts.contains(&(p.section, p.part));
            p.why = part_why(p.section, p.part, p.drawn, p.folded, why);
        }
        r.drawn_parts = parts;
        r.instance_posed = instance_posed;
    }
}

/// Adds the first-person arms' roots to the newest report: `points`
/// (right, left; world) of the arms the IK posed, each `from_body` (the
/// body's socket) or the head's rule.
pub fn publish_shoulders(points: [Option<V>; 2], from_body: [bool; 2]) {
    if let Some(r) = report_lock().as_mut() {
        r.shoulders = points;
        r.shoulder_sources = std::array::from_fn(|i| points[i].map(|_| if from_body[i] { "body" } else { "head" }));
    }
}

/// The newest report; `None` before any first-person extract.
pub fn report() -> Option<Report> {
    report_lock().clone()
}

/// The report's pose half: `rig`'s nodes in the unit's pose `unit` and as
/// drawn `drawn`, the skin's bounds relative to the eye of `head` (world
/// axes), and each part with its region, its fold and its bounds in eye
/// space (`head`'s forward, left and up).
pub fn describe(report: &mut Report, rig: &BodyRig, unit: &[NodeMatrix], drawn: &[NodeMatrix], head: &NodeMatrix, heading: V, near: f32, clips: &[Clip]) {
    let eye = head.position;
    report.sections = rig.sections.clone();
    report.nodes = rig
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| ReportNode {
            part: n.part,
            parent: n.parent,
            folded: drawn.get(i).is_some_and(|d| d.scale == 0.0),
            unit: unit.get(i).map_or([f32::NAN; 3], |u| u.position),
            unit_scale: unit.get(i).map_or(f32::NAN, |u| u.scale),
            drawn: drawn.get(i).map_or([f32::NAN; 3], |d| d.position),
        })
        .collect();
    let points = skinned(rig, drawn);
    report.skin_count = points.len();
    if let Some((lo, hi)) = bounds(points.iter().map(|p| sub(*p, eye))) {
        report.skin_min = Some(lo);
        report.skin_max = Some(hi);
    }
    let folded = rig.folded_parts(drawn);
    let unit_axis = |a: V| {
        let n = length(a);
        if n > 0.0 { [a[0] / n, a[1] / n, a[2] / n] } else { a }
    };
    let axes = [unit_axis(head.forward), unit_axis(head.left), unit_axis(head.up)];
    let mut nearest_drawn: Option<f32> = None;
    // Each section with a drawn part's cells, skinned once.
    let mut section_points: Vec<Option<Vec<Option<V>>>> = vec![None; rig.section_skin.len()];
    for p in rig.parts.iter().filter(|p| !p.cells.is_empty() && !folded.contains(&(p.section, p.part))) {
        if let Some(slot) = section_points.get_mut(usize::from(p.section)).filter(|slot| slot.is_none()) {
            *slot = Some(rig.section_skin[usize::from(p.section)].iter().map(|v| v.as_ref().map(|v| skin_point(v, drawn))).collect());
        }
    }
    report.parts = rig
        .parts
        .iter()
        .map(|p| {
            let first = rig.sections.get(usize::from(p.section)).and_then(|l| l.split(';').next()).unwrap_or("");
            let mut names = first.split('/');
            let mut name = || names.next().filter(|n| !n.is_empty()).unwrap_or("-").to_owned();
            let (region, permutation) = (name(), name());
            let folded = folded.contains(&(p.section, p.part));
            // A drawn part's vertices mostly on folded nodes are dropped
            // with their triangles (`BodyRig::drops`).
            let on_folded = |n: u16| drawn.get(usize::from(n)).is_some_and(|d| d.scale == 0.0);
            let skin: Vec<SkinVertex> = p.skin.iter().filter(|v| folded || weight_on(v, on_folded) <= 0.5).copied().collect();
            let points = skin_points(&skin, drawn);
            // A vertex within `near` draws in no triangle: the near clip
            // cut every one it is in.
            if !folded && rig.drawn_section(p.section) {
                for q in &points {
                    let d = length(sub(*q, eye));
                    if d >= near {
                        nearest_drawn = Some(nearest_drawn.map_or(d, |n| n.min(d)));
                    }
                }
            }
            let clip = clips.iter().find(|c| c.section == p.section && c.part == p.part);
            let clipped = clip.map_or(0, |c| c.clipped);
            let (kept, facing) = match section_points.get(usize::from(p.section)).and_then(Option::as_ref) {
                Some(points) if !folded => {
                    let kept: Vec<[u16; 3]> = match clip {
                        Some(c) => c.visible.iter().filter_map(|&k| p.cells.get(usize::from(k)).copied()).collect(),
                        None => p.cells.clone(),
                    };
                    (kept.len(), facing_cells(&kept, points, eye))
                }
                _ => (0, 0),
            };
            let range = bounds(points.iter().map(|q| {
                let d = sub(*q, eye);
                [dot(d, axes[0]), dot(d, axes[1]), dot(d, axes[2])]
            }));
            ReportPart {
                section: p.section,
                part: p.part,
                region,
                permutation,
                folded,
                drawn: false,
                eye_min: range.map(|r| r.0),
                eye_max: range.map(|r| r.1),
                vertices: points.len(),
                clipped,
                kept,
                facing,
                why: None,
            }
        })
        .collect();
    report.nearest_drawn = nearest_drawn;
    report.clipped = clips.iter().map(|c| c.clipped).sum();
    let in_eye = |p: V| {
        let d = sub(p, eye);
        [dot(d, axes[0]), dot(d, axes[1]), dot(d, axes[2])]
    };
    report.neck_pivot_eye = report.neck_pivot.map(in_eye);
    let sternum = sternum(rig, drawn, heading);
    report.sternum_eye = sternum.map(in_eye);
    report.sternum_angle = sternum.and_then(|p| {
        let d = sub(p, eye);
        let n = length(d);
        (n > 0.0).then(|| (dot(d, axes[0]) / n).clamp(-1.0, 1.0).acos().to_degrees())
    });
}

/// The sternum as `nodes` draw the body: of the vertices of its drawn
/// parts (of the drawn level of detail, [`BodyRig::drawn_section`]; not
/// folded away, not mostly on folded nodes) whose heaviest
/// node is the torso's and that stand above the middle of the root node
/// and the neck node, the one farthest along `heading` across the floor.
/// `None` with no such vertex or a vertical heading.
pub fn sternum(rig: &BodyRig, nodes: &[NodeMatrix], heading: V) -> Option<V> {
    let flat = [heading[0], heading[1], 0.0];
    let n = length(flat);
    if n < 1e-6 {
        return None;
    }
    let h = [flat[0] / n, flat[1] / n, 0.0];
    let root = rig.nodes.iter().position(|b| b.parent.is_none())?;
    let neck = rig.neck()?;
    let mid = (nodes.get(root)?.position[2] + nodes.get(neck)?.position[2]) / 2.0;
    let folded = rig.folded_parts(nodes);
    let on_folded = |i: u16| nodes.get(usize::from(i)).is_some_and(|d| d.scale == 0.0);
    let torso = |v: &SkinVertex| {
        let heaviest = v.influences[..usize::from(v.count)].iter().max_by(|a, b| a.1.total_cmp(&b.1));
        heaviest.is_some_and(|i| rig.nodes.get(usize::from(i.0)).is_some_and(|b| b.part == Some(BodyPart::Torso)))
    };
    let skin: Vec<SkinVertex> = rig
        .parts
        .iter()
        .filter(|p| rig.drawn_section(p.section) && !folded.contains(&(p.section, p.part)))
        .flat_map(|p| p.skin.iter())
        .filter(|v| weight_on(v, on_folded) <= 0.5 && torso(v))
        .copied()
        .collect();
    skin_points(&skin, nodes).into_iter().filter(|p| p[2] > mid).max_by(|a, b| dot(*a, h).total_cmp(&dot(*b, h)))
}

/// Of `cells` (triangles by index into `points`, a section's vertices as
/// drawn), how many have the geometric normal `(b - a) x (c - a)` pointing
/// at `eye`. A cell with a vertex not skinned counts as not facing.
pub fn facing_cells(cells: &[[u16; 3]], points: &[Option<V>], eye: V) -> usize {
    cells
        .iter()
        .filter(|cell| {
            let at = |i: u16| points.get(usize::from(i)).copied().flatten();
            let (Some(a), Some(b), Some(c)) = (at(cell[0]), at(cell[1]), at(cell[2])) else { return false };
            let (u, v) = (sub(b, a), sub(c, a));
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            dot(n, sub(eye, a)) > 0.0
        })
        .count()
}

/// The least and the greatest of `points` on each axis; `None` for none.
fn bounds(points: impl IntoIterator<Item = V>) -> Option<(V, V)> {
    let mut any = false;
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for q in points {
        any = true;
        for k in 0..3 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    any.then_some((lo, hi))
}
