//! Bounded structural census of E10's decoded BSPs; never prints payload bytes.
use evolved_tags::{Struct, Value};

fn visit(s: &Struct, path: &str, depth: usize) {
    for f in &s.fields {
        let name = format!("{path}/{}", f.name);
        match &f.value {
            Value::Data(b) if !b.is_empty() => println!(" data {name} bytes={}", b.len()),
            Value::Raw(b) if !b.is_empty() => println!(" raw {name} bytes={}", b.len()),
            Value::Block(b) if !b.is_empty() && depth < 8 => {
                println!(" block {name} count={}", b.len());
                visit(&b[0], &name, depth + 1);
            }
            Value::Struct(v) if depth < 8 => visit(v, &name, depth + 1),
            Value::Array(v) if !v.is_empty() && depth < 8 => visit(&v[0], &name, depth + 1),
            _ => {}
        }
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paks = std::env::var("EVOLVED_PAKS")?;
    let definitions = std::env::var("EVOLVED_DEFINITIONS")?;
    let defs = evolved_tags::Definitions::load_dir(std::path::Path::new(&definitions))?;
    let mut container = evolved_map::Container::open(
        &std::path::Path::new(&paks).join("pakchunk510-Windows.utoc"),
    )?;
    if std::env::args().nth(1).as_deref() == Some("--map") {
        let bytes = container.read_package("Levels/Halo1/Solo/Extra/E10/E10.umap")?;
        let package = evolved_map::ZenPackage::read(&bytes)?;
        println!(
            "map {} names={} exports={}",
            package.name,
            package.names.len(),
            package.exports.len()
        );
        for name in package
            .names
            .iter()
            .filter(|n| {
                let n = n.to_ascii_lowercase();
                n.contains("mesh") || n.contains("landscape") || n.contains("geometry")
            })
            .take(40)
        {
            println!(" name {name}");
        }
        return Ok(());
    }
    let filter = std::env::args().nth(1).unwrap_or_default();
    let names: Vec<_> = container
        .packages()
        .iter()
        .filter(|p| {
            p.name.contains("/E10/_Generated_/BSP_")
                && p.name.contains(&filter)
                && p.name.ends_with("-scenario_structure_bsp.uasset")
        })
        .map(|p| p.name.clone())
        .collect();
    for name in names {
        let tag = evolved_tags::read_tag(&mut container, &name, &defs)?;
        println!("BSP {name}");
        if let Some(render) = tag.root.structure("render geometry") {
            let meshes = render.block("meshes").unwrap_or_default();
            let temporary = render.block("per mesh temporary").unwrap_or_default();
            let vertices: usize = temporary
                .iter()
                .map(|t| t.block("raw vertices").map_or(0, |v| v.len()))
                .sum();
            let indices: usize = temporary
                .iter()
                .map(|t| {
                    t.block("raw indices").map_or(0, |v| v.len())
                        + t.block("raw indices32").map_or(0, |v| v.len())
                })
                .sum();
            let parts: usize = meshes
                .iter()
                .map(|m| m.block("parts").map_or(0, |v| v.len()))
                .sum();
            println!(
                " CENSUS meshes={} parts={parts} temporary={} vertices={vertices} indices={indices}",
                meshes.len(),
                temporary.len()
            );
        }
        println!(
            " collision_extract={:?}",
            evolved_convert::source::collision_from_raw_items(&tag.root).map(|v| v.len())
        );
        if let Ok(faces) = evolved_convert::source::collision_from_raw_items(&tag.root) {
            let bsp = evolved_convert::Bsp {
                name: name.clone(),
                materials: vec![],
                collision: Some(faces),
                instances: vec![],
            };
            println!(
                " collision_compile={:?}",
                evolved_convert::compile_collision(&bsp)
                    .map(|c| (c.bsp.surfaces.len(), c.report.dropped.len()))
            );
        }
        println!(
            " instance_extract={:?}",
            evolved_convert::source::instances(&tag.root).map(|v| v.len())
        );
        if let (Ok(placements), Some(items)) = (
            evolved_convert::source::instances(&tag.root),
            tag.root
                .structure("resource interface")
                .and_then(|i| i.block("raw_resources"))
                .and_then(|r| r.first())
                .and_then(|r| r.structure("raw_items")),
        ) {
            let definitions = items
                .block("instanced geometries definitions")
                .unwrap_or_default();
            let mut counts = [0usize; 3];
            let mut unresolved = 0;
            for p in &placements {
                let info = usize::try_from(p.definition)
                    .ok()
                    .and_then(|i| definitions.get(i))
                    .and_then(|d| d.structure("collision info"));
                if let Some(info) = info {
                    for (i, n) in ["surfaces", "edges", "vertices"].iter().enumerate() {
                        counts[i] += info.block(n).map_or(0, |b| b.len());
                    }
                } else {
                    unresolved += 1;
                }
            }
            println!(
                " flattened_instance_collision surfaces={} edges={} vertices={} unresolved={unresolved}",
                counts[0], counts[1], counts[2]
            );
        }
        for field in ["render geometry", "resource interface"] {
            if let Some(s) = tag.root.structure(field) {
                visit(s, field, 0);
            }
        }
        println!(
            " instances={}",
            tag.root
                .block("instanced geometry instances")
                .map_or(0, |b| b.len())
        );
    }
    Ok(())
}
