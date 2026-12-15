//! Bounded structural census of E10's decoded BSPs; never prints payload bytes.
use campaign_evolved_tags::{Struct, Value};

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
    let paks = std::env::var("CAMPAIGN_EVOLVED_PAKS")?;
    let definitions = std::env::var("CAMPAIGN_EVOLVED_DEFINITIONS")?;
    let defs = campaign_evolved_tags::Definitions::load_dir(std::path::Path::new(&definitions))?;
    let mut container = campaign_evolved_map::Container::open(
        &std::path::Path::new(&paks).join("pakchunk510-Windows.utoc"),
    )?;
    if std::env::args().nth(1).as_deref() == Some("--map") {
        let bytes = container.read_package("Levels/Halo1/Solo/Extra/E10/E10.umap")?;
        let package = campaign_evolved_map::ZenPackage::read(&bytes)?;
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
        let tag = campaign_evolved_tags::read_tag(&mut container, &name, &defs)?;
        println!("BSP {name}");
        match campaign_evolved_convert::source::gray_box(&name, &tag.root) {
            Ok(bsp) => {
                let triangles: usize = bsp.materials.iter().map(|m| m.triangles.len()).sum();
                println!(
                    " GRAY triangles={triangles} indices={} parts={} definitions={} instances={}",
                    triangles.saturating_mul(3),
                    bsp.materials.len(),
                    bsp.instance_definitions.len(),
                    bsp.instances.len()
                );
                println!(" GRAY losses={:?}", bsp.losses);
                for material in bsp.materials.iter().take(8) {
                    println!(
                        " GRAY material={} name={}",
                        material.material_index, material.material
                    );
                }
                if std::env::args().any(|a| a == "--write") {
                    if let Some(def) = bsp.instance_definitions.get(37) {
                        for face in def
                            .iter()
                            .filter(|f| f.source_flags & 0x100 == 0 && !f.degenerate)
                            .take(2)
                        {
                            println!(
                                " GRAY definition37 face material={} flags={:#x} points={:?}",
                                face.material_index,
                                face.source_flags,
                                &face.points[..face.points.len().min(8)]
                            );
                        }
                    }
                    let mut set = map::build::TagSet::new(
                        map::CacheType::Multiplayer,
                        "e10",
                        "invented\\e10",
                    );
                    for g in [b"sbsp", b"ltmp"] {
                        set.add_group(map::FourCC(*g), None, None);
                    }
                    let sbsp = set.add_tag(
                        map::FourCC(*b"sbsp"),
                        "invented\\e10",
                        map::build::TagPayload::Empty,
                    )?;
                    let ltmp = set.add_tag(
                        map::FourCC(*b"ltmp"),
                        "invented\\e10",
                        map::build::TagPayload::Empty,
                    )?;
                    let n = bsp
                        .materials
                        .iter()
                        .map(|m| usize::from(m.material_index) + 1)
                        .max()
                        .unwrap_or(1);
                    println!(
                        " GRAY writer={:?}",
                        campaign_evolved_convert::write_structure(
                            &bsp,
                            &mut set,
                            sbsp,
                            ltmp,
                            &vec![map::TagId::NULL; n],
                            &vec![0; n]
                        )
                    );
                }
            }
            Err(e) => println!(" GRAY error={e}"),
        }
        if let Some(def) = tag
            .root
            .structure("resource interface")
            .and_then(|i| i.block("raw_resources"))
            .and_then(|v| v.first())
            .and_then(|r| r.structure("raw_items"))
            .and_then(|i| i.block("instanced geometries definitions"))
            .and_then(|v| v.first())
        {
            println!(
                " SAMPLE mesh={:?} compression={:?}",
                def.integer("mesh index"),
                def.integer("compression index")
            );
            if let Some(collision) = def.structure("collision info") {
                match campaign_evolved_convert::source::collision_faces(collision, 0x7fff) {
                    Ok(faces) => println!(
                        " SAMPLE triangulation faces={} triangles={}",
                        faces.len(),
                        faces
                            .iter()
                            .map(|f| f.points.len().saturating_sub(2))
                            .sum::<usize>()
                    ),
                    Err(e) => println!(" SAMPLE triangulation error={e}"),
                }
            }
            for name in [
                "collision info",
                "render bsp",
                "surfaces",
                "surface to triangle mapping",
            ] {
                if let Some(s) = def.structure(name) {
                    for field in ["planes", "surfaces", "edges", "vertices"] {
                        if let Some(rows) = s.block(field) {
                            println!(
                                " SAMPLE {name}/{field} count={} first={:?}",
                                rows.len(),
                                rows.first()
                            );
                        }
                    }
                }
                if let Some(rows) = def.block(name) {
                    println!(" SAMPLE {name} count={}", rows.len());
                    if name != "render bsp" {
                        println!(" SAMPLE {name} first={:?}", rows.first());
                    } else if let Some(s) = rows.first() {
                        for f in ["planes", "surfaces", "edges", "vertices"] {
                            println!(
                                " SAMPLE render bsp/{f} count={}",
                                s.block(f).map_or(0, |v| v.len())
                            );
                        }
                    }
                }
            }
        }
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
            campaign_evolved_convert::source::collision_from_raw_items(&tag.root).map(|v| v.len())
        );
        if let Ok(faces) = campaign_evolved_convert::source::collision_from_raw_items(&tag.root) {
            let bsp = campaign_evolved_convert::Bsp {
                name: name.clone(),
                materials: vec![],
                collision: Some(faces),
                instances: vec![],
                instance_definitions: vec![],
                instance_trees: vec![],
                losses: vec![],
            };
            println!(
                " collision_compile={:?}",
                campaign_evolved_convert::compile_collision(&bsp)
                    .map(|c| (c.bsp.surfaces.len(), c.report.dropped.len()))
            );
        }
        println!(
            " instance_extract={:?}",
            campaign_evolved_convert::source::instances(&tag.root).map(|v| v.len())
        );
        if let (Ok(placements), Some(items)) = (
            campaign_evolved_convert::source::instances(&tag.root),
            tag.root
                .structure("resource interface")
                .and_then(|i| i.block("raw_resources"))
                .and_then(|r| r.first())
                .and_then(|r| r.structure("raw_items")),
        ) {
            let definitions = items
                .block("instanced geometries definitions")
                .unwrap_or_default();
            let render_bsps: usize = definitions
                .iter()
                .map(|d| d.block("render bsp").map_or(0, |v| v.len()))
                .sum();
            let surface_records: usize = definitions
                .iter()
                .map(|d| d.block("surfaces").map_or(0, |v| v.len()))
                .sum();
            let mappings: usize = definitions
                .iter()
                .map(|d| {
                    d.block("surface to triangle mapping")
                        .map_or(0, |v| v.len())
                })
                .sum();
            let empty_shapes = definitions
                .iter()
                .filter(|d| {
                    d.structure("collision info")
                        .and_then(|b| b.block("surfaces"))
                        .is_none_or(|s| s.is_empty())
                })
                .count();
            println!(
                " definition_resources render_bsps={render_bsps} surfaces={surface_records} mappings={mappings} empty_collision={empty_shapes}"
            );
            let maximum_surfaces = definitions
                .iter()
                .filter_map(|d| d.structure("collision info"))
                .filter_map(|s| s.block("surfaces"))
                .map(|s| s.len())
                .max()
                .unwrap_or(0);
            let mut def_triangles = Vec::new();
            let mut errors = Vec::new();
            for (i, def) in definitions.iter().enumerate() {
                match def
                    .structure("collision info")
                    .ok_or_else(|| "missing collision info".to_string())
                    .and_then(|b| campaign_evolved_convert::source::collision_faces(b, 0x7fff))
                {
                    Ok(faces) => def_triangles.push(
                        faces
                            .iter()
                            .map(|f| f.points.len().saturating_sub(2))
                            .sum::<usize>(),
                    ),
                    Err(e) => {
                        if errors.len() < 5 {
                            errors.push((i, e));
                        }
                        def_triangles.push(0);
                    }
                }
            }
            let mut counts = [0usize; 3];
            let mut unresolved = 0;
            let mut triangles = 0usize;
            for p in &placements {
                let info = usize::try_from(p.definition)
                    .ok()
                    .and_then(|i| definitions.get(i))
                    .and_then(|d| d.structure("collision info"));
                if let Some(info) = info {
                    triangles += usize::try_from(p.definition)
                        .ok()
                        .and_then(|i| def_triangles.get(i))
                        .copied()
                        .unwrap_or(0);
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
            println!(" maximum_definition_surfaces={maximum_surfaces}");
            println!(
                " flattened_triangles={triangles} indices={} errors={errors:?}",
                triangles.saturating_mul(3)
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
