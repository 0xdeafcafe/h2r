//! Bake the shared HUD silhouette from the Pogo kit. Run from the root:
//! cargo run -p workspace --example pogo_icon > content/pogo/hud-mask.txt
use content_kit::{Style, mesh, source::Source};
use weapon_glyph::draw::{Tri, Weapon, glyph};

fn main() -> anyhow::Result<()> {
    let source = Source::builtin(Style::Unsc)?;
    let model = mesh::build(&source)?;
    let mut tris = Vec::with_capacity(model.triangles());
    for (id, part) in model.parts.iter().enumerate() {
        for face in &part.triangles {
            let vertices = face.map(|i| part.vertices[usize::from(i)]);
            tris.push(Tri {
                id: id as u32,
                p: vertices.map(|v| v.position),
                n: vertices.map(|v| v.normal),
            });
        }
    }
    let (icon, _) = glyph(&Weapon {
        label: source.name.clone(),
        tris,
        markers: vec![("hand".into(), source.marker("grip_right").unwrap())],
    })?;
    for row in icon.alpha.chunks_exact(usize::from(icon.width)) {
        for a in row {
            print!("{a:x}");
        }
        println!();
    }
    Ok(())
}
