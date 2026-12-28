//! A shader dropped on the level's surface (docs/apps/studio/bsp-editing.md,
//! "Drop a shader on the surface"): the faces of the built level under the
//! pointer change material, in place, through the whole-BSP edit
//! (`MeshOp::SetMaterial` on every cluster, one undo step).
//!
//! [`App::surface_plan`] says what a drop would do without changing
//! anything (`drop.check`, the hover outline); [`App::surface_apply`] runs
//! it. A shader the BSP's material list lacks is added to the structure's
//! materials block in the same call ([`App::whole_op_new_slot`] does the
//! same for `bsp.whole.op`'s `set_material`).

use geometry_edit::Target as GeoTarget;
use geometry_edit::material_list::ELEMENT;
use geometry_edit::mesh_edit::coplanar::coplanar_faces;
use geometry_edit::mesh_edit::{FaceId, Mesh, MeshOp, SelectHow, SelectMode};
use geometry_edit::whole::Steps;
use map::TagId;
use scenario_edit::geometry::Ray;

use super::bsp_whole::{NOT_OPEN, WholeAction, WholeMaterial, material_at};
use super::interact::{asset_tag, list_at};
use super::tag_doc::{BSP_GROWTH_REFUSAL, BlockOp, TagWrite};
use super::tag_tree::leaf;
use super::App;

/// The offset of the shader reference in a material element
/// (`sbsp +0xa4`, element 0x20 bytes; the id is at +0xc).
const SHADER_AT: u32 = 0x8;

/// Which faces a drop reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceScope {
    /// Every face of the hit face's material, across the clusters.
    Material,
    /// The faces joined to the hit face within the coplanar defaults.
    FlatArea,
    /// The selected faces: the hit face is one of them.
    Selection,
}

/// What a shader dropped on the surface would do.
#[derive(Clone, Debug)]
pub struct SurfacePlan {
    /// The sentence `drop.check` answers.
    pub says: String,
    pub scope: SurfaceScope,
    /// The dropped shader and its group's four bytes.
    pub shader: TagId,
    pub group: u32,
    /// The shader's short name.
    pub label: String,
    /// Its slot in the BSP's material list, or none: it is added.
    pub slot: Option<u16>,
    /// The faces to change, by cluster.
    pub faces: Vec<(GeoTarget, Vec<FaceId>)>,
    /// The whole BSP is not open: the drop opens it, then plans again.
    pub opens: bool,
}

impl SurfacePlan {
    pub fn count(&self) -> usize {
        self.faces.iter().map(|(_, f)| f.len()).sum()
    }
}

fn faces_word(n: usize) -> String {
    if n == 1 { "1 face".into() } else { format!("{n} faces") }
}

impl App {
    /// What dropping the shader `asset` on the ray's surface would do, or
    /// why it is refused. Reads only.
    pub fn surface_plan(&self, asset: &str, origin: [f32; 3], dir: [f32; 3], narrow: bool) -> Result<SurfacePlan, String> {
        if !origin.iter().chain(&dir).all(|x| x.is_finite()) || dir == [0.0; 3] {
            return Err("the pointer's ray is not a finite origin and a direction".into());
        }
        if self.session.source().is_none() {
            return Err("no level is open".into());
        }
        let t = asset_tag(&self.tags, asset)?;
        let (group, shader, name) = (t.group, t.id, t.name.clone());
        if group.0 != *b"shad" {
            return Err(format!("{} is not a shader: only a shader changes the material of a surface", leaf(&name)));
        }
        let label = leaf(&name).to_owned();
        let ray = Ray { origin, dir };
        let plan = |says: String, scope, slot, faces, opens| SurfacePlan { says, scope, shader, group: group.as_u32(), label: label.clone(), slot, faces, opens };
        let Some(w) = &self.bsp.whole else {
            if self.session.surface_hit_visible(&ray, &self.layers).is_none() {
                return Err("the pointer meets no surface of the level: drop it on the level".into());
            }
            return Ok(plan(
                format!("open the whole BSP, then change the material of the faces under the pointer to {label}"),
                SurfaceScope::Material,
                None,
                Vec::new(),
                true,
            ));
        };
        let hit = self.desk().whole_hit(&ray).ok_or("the pointer meets no surface of the level: drop it on the level")?;
        let slot = w.materials.iter().find(|m| m.shader == Some(shader)).map(|m| m.index);
        let old = w
            .materials
            .iter()
            .find(|m| m.index == hit.material)
            .map_or_else(|| format!("material {}", hit.material), |m| leaf(&m.name).to_owned());
        let meshes = self.desk().whole_meshes();
        let selected = meshes.iter().any(|(t, m)| *t == hit.target && m.selection().has_face(hit.face));
        let (scope, faces): (SurfaceScope, Vec<(GeoTarget, Vec<FaceId>)>) = if selected {
            let faces = meshes
                .iter()
                .map(|(t, m)| (*t, m.selection().faces().filter(|&f| m.is_face(f)).collect::<Vec<_>>()))
                .filter(|(_, f)| !f.is_empty())
                .collect();
            (SurfaceScope::Selection, faces)
        } else if narrow {
            let (_, m) = meshes.iter().find(|(t, _)| *t == hit.target).ok_or("the hit cluster is not open")?;
            (SurfaceScope::FlatArea, vec![(hit.target, coplanar_faces(m, &[hit.face], self.bsp.coplanar))])
        } else {
            let faces = meshes
                .iter()
                .map(|(t, m)| (*t, m.face_ids().filter(|&f| m.face_material(f) == hit.material).collect::<Vec<_>>()))
                .filter(|(_, f)| !f.is_empty())
                .collect();
            (SurfaceScope::Material, faces)
        };
        let n: usize = faces.iter().map(|(_, f)| f.len()).sum();
        if let Some(k) = slot {
            let all_there = faces.iter().all(|(t, fs)| {
                meshes.iter().find(|(m, _)| m == t).is_some_and(|(_, m)| fs.iter().all(|&f| m.face_material(f) == k))
            });
            if all_there {
                return Err(match scope {
                    SurfaceScope::Material => format!("this surface already uses {label}"),
                    SurfaceScope::FlatArea => format!("this flat area already uses {label}"),
                    SurfaceScope::Selection => format!("the selected faces already use {label}"),
                });
            }
        }
        let mut says = match scope {
            SurfaceScope::Material => format!("{old} → {label}, {}", faces_word(n)),
            SurfaceScope::FlatArea => format!("{old} → {label}, {} of this flat area", faces_word(n)),
            SurfaceScope::Selection => format!("{old} → {label}, the {n} selected {}", if n == 1 { "face" } else { "faces" }),
        };
        if slot.is_none() {
            // The slot is an element added to the materials block: what
            // `add_slot`'s Add would be refused for, the check says now.
            if let Some(why) = self.slot_refusal(w.tag) {
                return Err(format!("{label} is not among the BSP's materials and cannot be added: {why}"));
            }
            says.push_str(" (the shader is added to the BSP's materials)");
        }
        Ok(plan(says, scope, slot, faces, false))
    }

    /// Run a shader drop on the surface: one undo step of the whole BSP
    /// (the shader's slot added with it when the BSP lacks it), the
    /// selection as it was. Opens the whole BSP for the default structure
    /// first when none is open.
    pub fn surface_apply(&mut self, asset: &str, origin: [f32; 3], dir: [f32; 3], narrow: bool) -> Result<String, String> {
        let mut plan = self.surface_plan(asset, origin, dir, narrow)?;
        if plan.opens {
            self.run_whole(WholeAction::Open { tag: None, instances: false })
                .map_err(|e| format!("the whole BSP cannot be opened for this drop: {e}"))?;
            plan = self.surface_plan(asset, origin, dir, narrow)?;
            if plan.opens {
                return Err("the whole BSP did not open".into());
            }
        }
        let next = self.bsp.whole.as_ref().ok_or(NOT_OPEN)?.materials.len() as u16;
        let k = plan.slot.unwrap_or(next);
        let steps = self.surface_steps(&plan, k);
        match plan.slot {
            Some(_) => self.whole_apply(steps, None)?,
            None => {
                let material = self.new_material(next, plan.shader)?;
                self.slot_step(&plan.label, plan.shader, plan.group, |app| app.whole_apply(steps, None))?;
                if let Some(w) = &mut self.bsp.whole {
                    w.materials.push(material);
                }
            }
        }
        Ok(plan.says)
    }

    /// `bsp.whole.op`'s `set_material` with a shader the BSP lacks: its slot
    /// is added and the selected faces take it, as one call.
    pub fn whole_op_new_slot(&mut self, shader: &str, merge: Option<u64>) -> Result<(), String> {
        self.sync_tags();
        let next = self.bsp.whole.as_ref().ok_or(NOT_OPEN)?.materials.len() as u16;
        let (id, group, name) = self.shader_named(shader)?;
        let material = self.new_material(next, id)?;
        self.slot_step(leaf(&name), id, group, |app| app.whole_op(vec![MeshOp::SetMaterial { material: next }], merge))?;
        if let Some(w) = &mut self.bsp.whole {
            w.materials.push(material);
        }
        Ok(())
    }

    /// [`Self::add_slot`] and the `edit` that uses it, as one step: neither
    /// is done when the other is refused.
    fn slot_step(&mut self, label: &str, shader: TagId, group: u32, edit: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<(), String> {
        let bsp = self.bsp.whole.as_ref().ok_or(NOT_OPEN)?.tag;
        let had = self.modeling.session.added_materials(bsp).len();
        let done = self.tag_step(format!("add {label} to the BSP's materials"), |app| {
            app.add_slot(shader, group)?;
            edit(app)
        });
        if done.is_err() {
            self.modeling.session.keep_materials(bsp, had);
        }
        done
    }

    /// Whether the whole BSP's material list holds a shader named `shader`
    /// (a tag name or a hex id).
    pub fn whole_has_shader(&self, shader: &str) -> bool {
        let id = u32::from_str_radix(shader.strip_prefix("0x").unwrap_or(shader), 16).ok();
        let shader = shader.replace('/', "\\");
        self.bsp
            .whole
            .as_ref()
            .is_some_and(|w| w.materials.iter().any(|m| m.name == shader || (id.is_some() && m.shader.map(|t| t.0) == id)))
    }

    /// The shader tag of the open map that `name` (a tag name, with `\` or
    /// `/`, or a hex id) names: its id, group word and name.
    fn shader_named(&self, name: &str) -> Result<(TagId, u32, String), String> {
        let id = u32::from_str_radix(name.strip_prefix("0x").unwrap_or(name), 16).ok();
        let path = name.replace('/', "\\");
        self.tags
            .tags()
            .iter()
            .find(|t| t.group.0 == *b"shad" && (t.name == path || id == Some(t.id.0)))
            .map(|t| (t.id, t.group.as_u32(), t.name.clone()))
            .ok_or_else(|| format!("{name:?} is not a shader of the open map"))
    }

    /// The material the BSP's list gains: slot `index`, shader `shader`.
    fn new_material(&self, index: u16, shader: TagId) -> Result<WholeMaterial, String> {
        let source = self.session.source().cloned().ok_or("no map is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        Ok(material_at(&mut map, index as usize, shader))
    }

    /// Why one element cannot be added to BSP `bsp`'s materials block (a
    /// full block with growing off, ...), if it cannot: [`Self::add_slot`]'s
    /// refusal, read without writing.
    fn slot_refusal(&self, bsp: TagId) -> Option<String> {
        let (pair, child) = match list_at(&self.tags, bsp, "materials") {
            Ok(at) => at,
            Err(e) => return Some(format!("this BSP's materials cannot be extended here: {e}")),
        };
        // A structure's own list grows with the geometry ([`Self::add_slot`]).
        self.tags.block_refusal(bsp, pair, &child, &BlockOp::Add).filter(|&why| why != BSP_GROWTH_REFUSAL).map(str::to_owned)
    }

    /// One element added to the structure's materials block, naming
    /// `shader`. A full block has no room in the map: the element goes with
    /// the geometry, whose save makes the list longer
    /// (`geometry_edit::material_list`).
    fn add_slot(&mut self, shader: TagId, group: u32) -> Result<(), String> {
        let bsp = self.bsp.whole.as_ref().ok_or(NOT_OPEN)?.tag;
        let (pair, child) = list_at(&self.tags, bsp, "materials")
            .map_err(|e| format!("this BSP's materials cannot be extended here: {e}"))?;
        let (n, _) = self.tags.pair(bsp, pair).ok_or("the materials block does not read")?;
        if n >= self.tags.capacity(bsp, pair) {
            if let Some(why) = self.slot_refusal(bsp) {
                return Err(why);
            }
            let mut element: [u8; ELEMENT] = child.blank().try_into().map_err(|_| "a material is not of the size the map has")?;
            let at = SHADER_AT as usize;
            element[at..at + 4].copy_from_slice(&group.to_le_bytes());
            element[at + 4..at + 8].copy_from_slice(&shader.0.to_le_bytes());
            self.modeling.session.add_material(bsp, element);
            return Ok(());
        }
        self.tags.block_op(bsp, pair, &child, &BlockOp::Add)?;
        let (n, start) = self
            .tags
            .block(bsp, pair, &child)
            .ok_or("the materials block is outside the BSP's address space")?;
        let mut bytes = group.to_le_bytes().to_vec();
        bytes.extend_from_slice(&shader.0.to_le_bytes());
        self.tags.write(TagWrite {
            tag: bsp,
            address: start + (n - 1) * child.size + SHADER_AT,
            bytes,
            label: "shader".into(),
            merge: None,
        })
    }

    /// The steps that give `plan`'s faces material `k` and leave every
    /// cluster's selection as it was.
    fn surface_steps(&self, plan: &SurfacePlan, k: u16) -> Steps {
        let meshes = self.desk().whole_meshes();
        let mut steps = Steps::new();
        for (t, faces) in &plan.faces {
            let Some((_, m)) = meshes.iter().find(|(mt, _)| mt == t) else {
                continue;
            };
            if plan.scope == SurfaceScope::Selection {
                steps.push((*t, vec![MeshOp::SetMaterial { material: k }]));
                continue;
            }
            steps.push((*t, retexture_ops(m, faces, k)));
        }
        steps
    }
}

/// Ops that set the faces `faces` of `m` to material `k` through a face
/// selection, then put the selection back as it was.
fn retexture_ops(m: &Mesh, faces: &[FaceId], k: u16) -> Vec<MeshOp> {
    let sel = m.selection();
    let mode = sel.mode();
    let mut ops = Vec::new();
    if mode != SelectMode::Face {
        ops.push(MeshOp::Mode { mode: SelectMode::Face });
    }
    ops.push(MeshOp::Select { ids: faces.iter().map(|f| f.0).collect(), how: SelectHow::Set });
    ops.push(MeshOp::SetMaterial { material: k });
    let before: Vec<u32> = match mode {
        SelectMode::Vert => sel.verts().filter(|&v| m.is_vert(v)).map(|v| v.0).collect(),
        SelectMode::Edge => sel.edges().filter(|&e| m.is_edge(e)).map(|e| e.0).collect(),
        SelectMode::Face => sel.faces().filter(|&f| m.is_face(f)).map(|f| f.0).collect(),
    };
    if mode != SelectMode::Face {
        ops.push(MeshOp::Mode { mode });
    }
    if before.is_empty() {
        ops.push(MeshOp::SelectNone);
    } else {
        ops.push(MeshOp::Select { ids: before, how: SelectHow::Set });
    }
    ops
}
