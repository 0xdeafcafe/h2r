//! An open section's mesh as the Model tab draws it over the saved one.

use geometry_edit::mesh_edit::Mesh;
use scenario_edit::native_view::preview::SectionEdit;

/// What the Model tab draws of section `section`'s open `mesh`: `None`
/// when it is still what was imported. `bones` is the model's bones its
/// weights name, where an edit chose them (`GeometrySession::edited_bones`).
pub(crate) fn section_edit(section: usize, mesh: &Mesh, bones: Option<&[u8]>) -> Option<SectionEdit> {
    let e = mesh.export();
    let unedited = mesh.source().is_some_and(|s| {
        e.positions.len() == s.positions.len()
            && e.triangles == s.triangles
            && e.materials == s.materials
            && e.corners.iter().all(|c| c.dirty == 0)
    });
    (!unedited).then(|| SectionEdit {
        section,
        uvs: e.corners.iter().map(|c| c.uv).collect(),
        normals: e.corners.iter().map(|c| c.normal).collect(),
        skins: e.skins.iter().map(|s| s.map(|s| (s.nodes, s.weights))).collect(),
        node_map: bones.map(<[u8]>::to_vec),
        positions: e.positions,
        triangles: e.triangles,
        groups: e.groups,
        materials: e.materials,
    })
}
