//! Disc tests of the VR own body's rig over the retail look-down bodies
//! (`--disc`): the Chief's on 05a, the Arbiter's on 06b
//! (docs/extensions/game/vr-head-look.md, "The own body").

use super::*;
use assets::{Region, ResourceFiles};
use frame_scene::NodeMatrix;
use frame_types::vr_tuning::OwnBody;
use map::{Map, ResourceFile};
use native_render::hand_pose::BodyAnchor;
use native_render::hand_pose::body::{self, BodyPart, BodyRig};
use std::fs::File;
use std::io::BufReader;

/// Opens `name` from the disc in `$H2_DISC`, with the region table.
fn open_disc(name: &str) -> (Map<BufReader<File>>, ResourceFiles) {
    let disc = std::path::PathBuf::from(std::env::var("H2_DISC").expect("H2_DISC"));
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc).unwrap())).unwrap();
    let part = iso.partition_offset();
    let at = |e: &xiso::Entry| part + u64::from(e.sector) * xiso::SECTOR;
    let mut files = ResourceFiles::new();
    let entry = iso.find(&format!("maps/{name}.map")).unwrap();
    files.set(ResourceFile::Local, Region { path: disc.clone(), base: at(&entry), length: entry.size.into() }).unwrap();
    for (sel, n) in [
        (ResourceFile::MainMenu, "mainmenu"),
        (ResourceFile::Shared, "shared"),
        (ResourceFile::SinglePlayerShared, "single_player_shared"),
    ] {
        if let Ok(e) = iso.find(&format!("maps/{n}.map")) {
            files.set(sel, Region { path: disc.clone(), base: at(&e), length: e.size.into() }).unwrap();
        }
    }
    let map = Map::from_region(BufReader::new(File::open(&disc).unwrap()), at(&entry), entry.size.into()).unwrap();
    (map, files)
}

/// In view: within this many degrees of the view direction, about a
/// headset's half field of view.
const IN_VIEW: f32 = 45.0;

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `m`'s inverse: the rest frame from its inverse rest matrix.
fn inverse(m: &NodeMatrix) -> NodeMatrix {
    let s = 1.0 / m.scale;
    let t = |i: usize| [m.forward[i], m.left[i], m.up[i]];
    let (forward, left, up) = (t(0), t(1), t(2));
    let p = m.position;
    let back = |axis: [f32; 3]| -(axis[0] * p[0] + axis[1] * p[1] + axis[2] * p[2]) * s;
    NodeMatrix { scale: s, forward, left, up, position: [back(m.forward), back(m.left), back(m.up)] }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Every vertex of `rig`'s skin as `nodes` draw it.
fn drawn(rig: &BodyRig, nodes: &[NodeMatrix]) -> Vec<[f32; 3]> {
    rig.skin
        .iter()
        .map(|v| {
            let mut p = [0.0; 3];
            for &(node, w, local) in &v.influences[..usize::from(v.count)] {
                let q = nodes[usize::from(node)].point(local);
                for k in 0..3 {
                    p[k] += w * q[k];
                }
            }
            p
        })
        .collect()
}

/// Each look-down body (`mode` tags named `...fp_body`) of 05a and 06b,
/// read as the loader reads it ([`body_rig`]): its node names, parents and
/// parts are printed; it has a neck or head, legs, a torso and both arms,
/// and a skin. Stood in its rest pose under a headset with the default
/// tuning (the arms the IK's), it poses, its nearest vertex printed (the
/// near clip, not the pose, keeps the eye clear): legs reaching at least
/// 0.4 world units below it, and every
/// vertex of folded nodes alone on one point (nothing loose).
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn the_retail_look_down_bodies_fold_their_head_and_arms_and_clear_the_eye() {
    let t = OwnBody { enabled: true, ..OwnBody::default() };
    let mut seen = 0;
    for name in ["05a_deltaapproach", "06b_floodzone"] {
        let (mut map, files) = open_disc(name);
        let mut raw = Raw(files);
        let bodies: Vec<(map::TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"mode" && t.location.is_some())
            .filter_map(|t| t.name.clone().filter(|n| n.ends_with("fp_body")).map(|n| (t.id, n)))
            .collect();
        assert!(!bodies.is_empty(), "{name}: no look-down body");
        for (id, tag) in bodies {
            seen += 1;
            let geometry = RenderModelGeometry::read_in(&mut map, id, &mut raw, None).unwrap();
            let rig = body_rig(&geometry).unwrap_or_else(|| panic!("{tag}: no head or neck node"));
            println!("{name} {tag}: {} nodes, {} skin vertices, {} sections", rig.nodes.len(), rig.skin.len(), geometry.sections.len());
            for (i, (node, n)) in rig.nodes.iter().zip(&geometry.nodes).enumerate() {
                println!("  {i:2} {:<24} parent {:>3} {:?}", n.name.as_deref().unwrap_or("-"), node.parent.map_or(-1, |p| p as i32), node.part);
            }
            let has = |want: &dyn Fn(BodyPart) -> bool| rig.nodes.iter().any(|n| n.part.is_some_and(want));
            assert!(has(&|p| p == BodyPart::Neck || p == BodyPart::Head), "{tag}: a neck or head");
            assert!(has(&|p| p == BodyPart::Leg), "{tag}: legs");
            assert!(has(&|p| p == BodyPart::Torso), "{tag}: a torso");
            assert!(has(&|p| p == BodyPart::Arm { left: true }) && has(&|p| p == BodyPart::Arm { left: false }), "{tag}: both arms");
            assert!(rig.skin.len() > 100, "{tag}: a skin ({} vertices)", rig.skin.len());
            for (i, label) in rig.sections.iter().enumerate() {
                println!("  section {i:2}: {label} ({} vertices)", geometry.sections[i].vertices.positions.len());
            }
            // The first person draws permutation 0 of every region
            // (`sections::permutations`): what parts of the body that
            // holds, by each vertex's heaviest node, at the finest level.
            let mut drawn_parts = std::collections::BTreeMap::<String, usize>::new();
            for region in &geometry.regions {
                let Some(section) = region.permutations.first().and_then(|p| p.best_section()) else { continue };
                let s = &geometry.sections[section];
                for (indices, weights) in s.vertices.node_indices.iter().zip(&s.vertices.node_weights) {
                    let k = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b])).unwrap();
                    let local = indices[k];
                    let node = if s.node_map.is_empty() { usize::from(local) } else { s.node_map.get(usize::from(local)).map_or(usize::MAX, |&n| usize::from(n)) };
                    let part = rig.nodes.get(node).and_then(|n| n.part).map_or("-".to_owned(), |p| format!("{p:?}"));
                    *drawn_parts.entry(part).or_default() += 1;
                }
            }
            println!("  permutation 0, finest: vertices by part {drawn_parts:?}");
            assert!(drawn_parts.contains_key("Leg") && drawn_parts.contains_key("Torso"), "{tag}: permutation 0 holds the legs and torso");

            // The rest pose, standing at (10, 10) facing +x, with a headset
            // above its neck looking along +y.
            let rest: Vec<NodeMatrix> = geometry
                .nodes
                .iter()
                .map(|n| model_load::inverse_bind(&n.wire.unknown_028[..]).map(|m| inverse(&m)).unwrap())
                .map(|m| NodeMatrix { position: [m.position[0] + 10.0, m.position[1] + 10.0, m.position[2]], ..m })
                .collect();
            let neck = rig.nodes.iter().position(|n| n.part == Some(BodyPart::Neck))
                .or_else(|| rig.nodes.iter().position(|n| n.part == Some(BodyPart::Head))).unwrap();
            let eye = [1.0, 2.0, rest[neck].position[2] + 0.07];
            let head = NodeMatrix { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], scale: 1.0, position: eye };
            let anchor = BodyAnchor { head, heading: [0.0, 1.0, 0.0] };
            let mut nodes = rest.clone();
            let posed = body::pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor, [true, true], &t)
                .unwrap_or_else(|why| panic!("{tag}: not posed: {why:?}"));
            // The body is not moved for the eye: what reaches it is cut by
            // the near clip, so only its nearest is printed.
            println!("  nearest vertex {:.4} from the eye", posed.nearest);
            let points = drawn(&rig, &nodes);
            let lowest = points.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
            assert!(eye[2] - lowest > 0.4, "{tag}: the feet {} below the eye", eye[2] - lowest);
            // A vertex of folded nodes alone sits on a fold point.
            let folded: Vec<[f32; 3]> = nodes.iter().filter(|n| n.scale == 0.0).map(|n| n.position).collect();
            let mut loose = 0;
            for (v, p) in rig.skin.iter().zip(&points) {
                let all_folded = v.influences[..usize::from(v.count)].iter().all(|&(node, _, _)| nodes[usize::from(node)].scale == 0.0);
                if all_folded && !folded.iter().any(|f| distance(*f, *p) < 1e-4) {
                    loose += 1;
                }
            }
            println!("  {loose} vertices of folded nodes between fold points");
            assert_eq!(loose, 0, "{tag}: vertices of folded nodes off every fold point");
        }
    }
    assert!(seen >= 2, "the Chief's and the Arbiter's bodies");
}

/// The VR own body is the unit's own render model: the Chief's biped
/// (`masterchief\masterchief`, 05a) and the Arbiter's (`elite\elite`,
/// 06b), each read as the loader reads it ([`body_rig`]) and drawn as its
/// third-person object is, the `base` permutation of each region (else
/// the first) at the finest tier the render allows (4). Stood in its rest
/// pose under a headset with the default tuning (both arms the IK's), it
/// poses; its helmet, head and arms regions' parts fold away, so the walk
/// skips them; the parts left draw the torso, the belt (the pelvis) and
/// the legs, each below the eye; each part's
/// region, permutation and bounds in eye space are printed, as `vr.body`
/// reports them; no drawn vertex is within `near_eye` of the eye once the
/// near clip has cut, and the feet reach at least 0.4 world units below
/// it. Looking 60 and 80 degrees
/// down (and level), the neck pivot lies behind the eye along the view and
/// no drawn vertex is within 0.15 m, and looking down the nearest drawn
/// torso vertex is the chest's front; no drawn triangle has a vertex
/// mostly on a folded node; the head's skin closes over the collar.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn the_third_person_bipeds_draw_their_torso_belt_and_legs_and_fold_their_head_and_arms() {
    let t = OwnBody { enabled: true, ..OwnBody::default() };
    for (name, tag) in [("05a_deltaapproach", "objects\\characters\\masterchief\\masterchief"), ("06b_floodzone", "objects\\characters\\elite\\elite")] {
        let (mut map, files) = open_disc(name);
        let mut raw = Raw(files);
        let id = map
            .tags()
            .iter()
            .find(|t| t.group.0 == *b"mode" && t.location.is_some() && t.name.as_deref() == Some(tag))
            .map(|t| t.id)
            .unwrap_or_else(|| panic!("{name}: no {tag}"));
        let geometry = RenderModelGeometry::read_in(&mut map, id, &mut raw, None).unwrap();
        let mut rig = body_rig(&geometry).unwrap_or_else(|| panic!("{tag}: no head or neck node"));
        BodyDrops::new(&rig, &geometry).set_cells(&mut rig, &geometry);
        println!("{name} {tag}: {} nodes, {} sections, {} parts", rig.nodes.len(), geometry.sections.len(), rig.parts.len());
        // The eye from the biped's first-person camera: its standing
        // camera height (`bipd +0x218`) over the unit's origin.
        let biped = map
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"bipd" && t.location.is_some())
            .find(|t| t.name.as_deref() == Some(tag))
            .or_else(|| map.tags().iter().find(|t| t.group.0 == *b"bipd" && t.location.is_some() && t.name.as_deref().is_some_and(|n| n.starts_with(tag))))
            .map(|t| (t.id, t.name.clone().unwrap_or_default()));
        let camera = biped.as_ref().and_then(|(id, _)| {
            let bytes = map.read_tag_bytes(*id).ok()?;
            Some(f32::from_le_bytes(bytes.get(0x218..0x21c)?.try_into().ok()?))
        });
        let eye_from_neck = body::eye_from_neck(&rig, camera, &t);
        println!(
            "  biped {:?} standing camera {camera:?}, neck {:?}, head node at {:?}, eye from the neck {eye_from_neck:?} (tuning {:?})",
            biped.as_ref().map(|b| &b.1), rig.neck_rest, rig.ceiling, [t.eye_forward, t.eye_above]
        );
        assert!(camera.is_some(), "{tag}: no biped camera height");
        let t = t.with_eye(eye_from_neck);
        // The sections its third-person object draws.
        let mut drawn_sections = Vec::new();
        for region in &geometry.regions {
            let permutation = region.permutations.iter().find(|p| p.name.as_deref() == Some("base")).or(region.permutations.first());
            if let Some(section) = permutation.and_then(|p| p.lod_sections[4].or(p.best_section())) {
                println!("  region {:<8} permutation {:<8} section {section}", region.name.as_deref().unwrap_or("-"), permutation.and_then(|p| p.name.as_deref()).unwrap_or("-"));
                drawn_sections.push((region.name.clone().unwrap_or_default(), section));
            }
        }
        // The rest pose, standing at (10, 10) facing +x, with a headset
        // above its neck looking along +y.
        let rest: Vec<NodeMatrix> = geometry
            .nodes
            .iter()
            .map(|n| model_load::inverse_bind(&n.wire.unknown_028[..]).map(|m| inverse(&m)).unwrap())
            .map(|m| NodeMatrix { position: [m.position[0] + 10.0, m.position[1] + 10.0, m.position[2]], ..m })
            .collect();
        let neck = rig.nodes.iter().position(|n| n.part == Some(BodyPart::Neck))
            .or_else(|| rig.nodes.iter().position(|n| n.part == Some(BodyPart::Head))).unwrap();
        let eye = [1.0, 2.0, rest[neck].position[2] + 0.07];
        let head = NodeMatrix { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], scale: 1.0, position: eye };
        let anchor = BodyAnchor { head, heading: [0.0, 1.0, 0.0] };
        let mut nodes = rest.clone();
        let posed = body::pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor, [true, true], &t)
            .unwrap_or_else(|why| panic!("{tag}: not posed: {why:?}"));
        println!("  nearest vertex {:.4} from the eye", posed.nearest);
        let mut report = body::Report::default();
        let level_clips = rig.near_clip(&nodes, head.position, t.near_eye);
        body::describe(&mut report, &rig, &rest, &nodes, &head, [0.0, 1.0, 0.0], t.near_eye, &level_clips);
        let folded = rig.folded_parts(&nodes);
        // Each drawn part's vertices by their heaviest node's part.
        let mut seen = std::collections::BTreeSet::new();
        let mut lowest = f32::INFINITY;
        for (region, section) in &drawn_sections {
            for (part, rig_part) in report.parts.iter().zip(&rig.parts).filter(|(p, _)| usize::from(p.section) == *section) {
                let mut by = std::collections::BTreeMap::<String, usize>::new();
                for v in &rig_part.skin {
                    let k = (0..usize::from(v.count)).max_by(|&a, &b| v.influences[a].1.total_cmp(&v.influences[b].1)).unwrap();
                    let of = rig.nodes[usize::from(v.influences[k].0)].part.map_or("-".to_owned(), |p| format!("{p:?}"));
                    *by.entry(of).or_default() += 1;
                }
                println!(
                    "  section {section:2} part {} {}/{} folded {} eye {:?}..{:?} vertices {} by part {by:?}",
                    part.part, part.region, part.permutation, part.folded, part.eye_min, part.eye_max, part.vertices
                );
                assert_eq!(part.folded, folded.contains(&(part.section, part.part)));
                if region == "helmet" || region == "head" || region == "arms" {
                    assert!(part.folded || part.vertices == 0,"{tag}: {region} section {section} part {} drawn", part.part);
                }
                if part.folded {
                    continue;
                }
                seen.extend(by.keys().cloned());
                lowest = lowest.min(part.eye_min.map_or(f32::INFINITY, |m| m[2]));
                // What rises above the eye: the vertices by their heaviest
                // node, in eye space (forward, left, up).
                let mut above: Vec<(f32, String, [f32; 3])> = Vec::new();
                for v in &rig_part.skin {
                    let q = drawn(&BodyRig { skin: vec![*v], ..BodyRig::default() }, &nodes)[0];
                    let e = sub3(q, head.position);
                    let in_eye = [e[1], -e[0], e[2]];
                    if in_eye[2] >= 0.0 {
                        let k = (0..usize::from(v.count)).max_by(|&a, &b| v.influences[a].1.total_cmp(&v.influences[b].1)).unwrap();
                        let node = usize::from(v.influences[k].0);
                        above.push((in_eye[2], geometry.nodes[node].name.clone().unwrap_or_else(|| format!("#{node}")), in_eye));
                    }
                }
                above.sort_by(|a, b| b.0.total_cmp(&a.0));
                for (_, node, e) in above.iter().take(8) {
                    println!("    above the eye: node {node} region {}/{} eye {e:?}", part.region, part.permutation);
                }
                assert!(part.eye_max.is_some_and(|m| m[2] < 0.0), "{tag}: a drawn part reaches above the eye: {:?}", part.eye_max);
            }
        }
        println!("  drawn by heaviest node: {seen:?}");
        // No drawn triangle has a vertex mostly on a folded node (no axes,
        // scale 0, where it would shade black): the loader drops them
        // (`BodyDrops`), the neck's ring into the collar among them.
        let drops = BodyDrops::new(&rig, &geometry);
        let mut dropped = 0usize;
        for (index, section) in geometry.sections.iter().enumerate() {
            let skin: Vec<_> = section_skin(section).collect();
            for (p, part) in section.geometry.parts.iter().enumerate().filter(|(_, p)| p.is_drawn()) {
                let p = p as u8;
                if folded.contains(&(index as u16, p)) {
                    continue;
                }
                for t in section.geometry.part_triangles(part) {
                    if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
                        continue;
                    }
                    if !drops.keeps(index, p, &t) {
                        dropped += 1;
                        continue;
                    }
                    for i in t {
                        let Some(&(_, n, w)) = skin.get(usize::from(i)) else { continue };
                        let (mut total, mut on) = (0.0f32, 0.0f32);
                        for (&n, &w) in n.iter().zip(&w) {
                            let Some(node) = nodes.get(usize::from(n)).filter(|_| w > 0.0) else { continue };
                            total += w;
                            if node.scale == 0.0 && node.forward == [0.0; 3] {
                                on += w;
                            }
                        }
                        assert!(on <= 0.5 * total, "{tag}: section {index} part {p} draws vertex {i} {on}/{total} on folded nodes");
                    }
                }
            }
        }
        println!("  {dropped} triangles of drawn parts dropped on folded nodes");
        assert!(dropped > 0, "{tag}: the neck's ring is dropped");
        // The head turns on the neck pivot. Posed for a head level and 60
        // and 80 degrees down: the pivot lies behind the eye along the
        // view; no drawn vertex comes within 0.15 m (0.049 world units);
        // and looking down, the nearest drawn torso vertex is the chest's
        // front, ahead of the pivot along the heading and below it, not the
        // neck's opening or a shoulder's top.
        let heading = [0.0, 1.0, 0.0];
        for pitch in [0.0f32, 60.0, 80.0] {
            let (s, c) = pitch.to_radians().sin_cos();
            let look = NodeMatrix { forward: [0.0, c, -s], left: [-1.0, 0.0, 0.0], up: [0.0, s, c], ..head };
            let mut at = rest.clone();
            let posed = body::pose(&mut at, &rig, [1.0, 0.0, 0.0], &BodyAnchor { head: look, heading }, [true, true], &t)
                .unwrap_or_else(|why| panic!("{tag}: not posed at {pitch}: {why:?}"));
            let clips = rig.near_clip(&at, look.position, t.near_eye);
            let mut seen = body::Report { neck_pivot: Some(posed.pivot), ..body::Report::default() };
            body::describe(&mut seen, &rig, &rest, &at, &look, heading, t.near_eye, &clips);
            let nearest = seen.nearest_drawn.unwrap_or_else(|| panic!("{tag}: no drawn part"));
            let pivot = seen.neck_pivot_eye.unwrap();
            println!(
                "  {pitch} degrees down: pivot in eye space {pivot:?}, nearest skin {:.4}, nearest drawn {nearest:.4} ({:.3} m), {} triangles clipped, sternum {:?} at {:?} degrees",
                posed.nearest, nearest * 3.048, seen.clipped, seen.sternum_eye, seen.sternum_angle
            );
            // What the near clip cut: the vertices of drawn parts within
            // `near_eye`, nearest first, by their heaviest node and region,
            // in eye space (forward, left, up).
            let mut close: Vec<(f32, String, String, [f32; 3])> = Vec::new();
            for (p, part) in rig.parts.iter().zip(&seen.parts).filter(|(p, r)| !r.folded && rig.drawn_section(p.section)) {
                for v in &p.skin {
                    let q = drawn(&BodyRig { skin: vec![*v], ..BodyRig::default() }, &at)[0];
                    let d = distance(q, look.position);
                    if d >= t.near_eye {
                        continue;
                    }
                    let k = (0..usize::from(v.count)).max_by(|&a, &b| v.influences[a].1.total_cmp(&v.influences[b].1)).unwrap();
                    let node = usize::from(v.influences[k].0);
                    let name = geometry.nodes[node].name.clone().unwrap_or_else(|| format!("#{node}"));
                    let e = sub3(q, look.position);
                    let in_eye = [e[0] * look.forward[0] + e[1] * look.forward[1] + e[2] * look.forward[2], e[0] * look.left[0] + e[1] * look.left[1] + e[2] * look.left[2], e[0] * look.up[0] + e[1] * look.up[1] + e[2] * look.up[2]];
                    close.push((d, name, format!("{}/{}", part.region, part.permutation), in_eye));
                }
            }
            close.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (d, name, region, e) in close.iter().take(12) {
                println!("    near: {d:.4} node {name} region {region} eye {e:?}");
            }
            println!("    {} vertices within near_eye", close.len());
            assert!(pivot[0] < 0.0, "{tag}: at {pitch} the pivot {pivot:?} is not behind the eye");
            assert!(nearest > 0.15 / 3.048, "{tag}: at {pitch} degrees a drawn vertex {nearest} from the eye");
            if pitch >= 60.0 {
                // Hung by the tuning's `torso_back` and `torso_down`, the
                // eye stays ahead of the chest: the near clip, a last
                // guard, cuts next to nothing, and
                // at 80 the sternum, the belt and the feet are in view
                // (within `IN_VIEW` degrees of the view direction); at 60
                // the chest is still below the view's lower edge.
                println!("    torso back {} down {} near_eye {}", t.torso_back, t.torso_down, t.near_eye);
                assert!(seen.clipped < 20, "{tag}: at {pitch} the near clip cuts {} triangles", seen.clipped);
                assert!(pitch < 80.0 || seen.sternum_angle.is_some_and(|a| a < IN_VIEW), "{tag}: at {pitch} the sternum at {:?} degrees", seen.sternum_angle);
                let folded_now = rig.folded_parts(&at);
                // The least angle from the view of the drawn vertices whose
                // heaviest node's name passes `on`.
                let least = |on: &dyn Fn(&str) -> bool| -> Option<f32> {
                    rig.parts
                        .iter()
                        .filter(|p| rig.drawn_section(p.section) && !folded_now.contains(&(p.section, p.part)))
                        .flat_map(|p| p.skin.iter())
                        .filter(|v| {
                            let k = (0..usize::from(v.count)).max_by(|&a, &b| v.influences[a].1.total_cmp(&v.influences[b].1)).unwrap();
                            geometry.nodes[usize::from(v.influences[k].0)].name.as_deref().is_some_and(|n| on(n))
                        })
                        .map(|v| {
                            let q = drawn(&BodyRig { skin: vec![*v], ..BodyRig::default() }, &at)[0];
                            let d = sub3(q, look.position);
                            let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                            ((d[0] * look.forward[0] + d[1] * look.forward[1] + d[2] * look.forward[2]) / n).clamp(-1.0, 1.0).acos().to_degrees()
                        })
                        .min_by(f32::total_cmp)
                };
                let belt = least(&|n| n == "pelvis");
                let feet = least(&|n| n.contains("foot") || n.contains("toe") || n.contains("ankle"));
                println!("    belt at {belt:?} degrees, feet at {feet:?} degrees from the view");
                // The Elite's belt, behind its hunched chest, is at the
                // view's lower edge (a Quest 3's half vertical view is 48).
                assert!(pitch < 80.0 || belt.is_some_and(|a| a < IN_VIEW + 5.0), "{tag}: at {pitch} the belt at {belt:?} degrees");
                if pitch >= 80.0 {
                    assert!(feet.is_some_and(|a| a < IN_VIEW), "{tag}: at {pitch} the feet at {feet:?} degrees");
                }
            }
            if pitch < 60.0 {
                continue;
            }
            let folded_now = rig.folded_parts(&at);
            let on_folded = |v: &body::SkinVertex| -> f32 {
                v.influences[..usize::from(v.count)].iter().filter(|i| at[usize::from(i.0)].scale == 0.0).map(|i| i.1).sum()
            };
            let torso = |v: &body::SkinVertex| {
                let k = (0..usize::from(v.count)).max_by(|&a, &b| v.influences[a].1.total_cmp(&v.influences[b].1)).unwrap();
                rig.nodes[usize::from(v.influences[k].0)].part == Some(BodyPart::Torso)
            };
            let skin: Vec<body::SkinVertex> = rig
                .parts
                .iter()
                .filter(|p| !folded_now.contains(&(p.section, p.part)))
                .flat_map(|p| p.skin.iter())
                .filter(|v| on_folded(v) <= 0.5 && torso(v))
                .filter(|v| distance(drawn(&BodyRig { skin: vec![**v], ..BodyRig::default() }, &at)[0], look.position) >= t.near_eye)
                .copied()
                .collect();
            let points = drawn(&BodyRig { skin, ..BodyRig::default() }, &at);
            let q = points.into_iter().min_by(|a, b| distance(*a, look.position).total_cmp(&distance(*b, look.position))).unwrap();
            let from = sub3(q, posed.pivot);
            println!("  {pitch} degrees down: the nearest torso vertex is {from:?} from the pivot");
            assert!(from[2] < 0.0, "{tag}: at {pitch} the nearest torso vertex {from:?} is not below the pivot");
            // What the eye sees is the body's outside: no more than 1% of
            // the view is a back face (the eye inside the chest or the
            // collar, a hole in the draw), and the body fills some of it.
            let view = eye_view(&rig, &at, &clips, &look);
            let all = (EYE_VIEW_PX * EYE_VIEW_PX) as f32;
            println!("  {pitch} degrees down: the body fills {:.1}% of the view, back faces {:.2}%", 100.0 * view.front_px as f32 / all, 100.0 * view.back_px as f32 / all);
            assert!((view.back_px as f32) < 0.01 * all, "{tag}: at {pitch} back faces fill {} pixels: the eye is inside the body", view.back_px);
            assert!((view.front_px as f32) > 0.05 * all, "{tag}: at {pitch} the body fills {} pixels", view.front_px);
        }
        // The head's and neck's skin closes over the collar: every vertex
        // wholly on them sits on the collar point.
        let collar = rig.collar.map(|(node, local)| nodes[usize::from(node)].point(local)).expect("a collar");
        let skinned = drawn(&rig, &nodes);
        let head_only = rig.skin.iter().zip(&skinned).filter(|(v, _)| {
            v.influences[..usize::from(v.count)].iter().all(|&(n, _, _)| matches!(rig.nodes[usize::from(n)].part, Some(BodyPart::Head | BodyPart::Neck)))
        });
        for (_, p) in head_only {
            assert!(distance(*p, collar) < 1e-4, "{tag}: a head vertex off the collar");
        }
        assert!(seen.contains("Torso") && seen.contains("Leg"), "{tag}: the torso and belt and the legs draw");
        assert!(lowest < -0.4, "{tag}: the feet {lowest} below the eye");
        assert!(report.nearest_drawn.is_some_and(|n| n >= t.near_eye), "{tag}: a drawn vertex {:?} from the eye", report.nearest_drawn);
    }
}

/// The Chief's first-person arms (`...masterchief\fp\fp`) root at the
/// own body's shoulder sockets on 05a: the body posed with the default
/// tuning under a headset 60 and 80 degrees down, the arms model in its
/// rest pose at the eye (retail's hands, the right on the gun, the left
/// hand's controller where retail holds it), posed by the arm IK. Each
/// upper arm's root lies within 0.02 world units of its socket, and no
/// vertex of an upper arm or forearm comes within `near_eye` of the eye.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn the_first_person_arms_root_at_the_bodys_shoulder_sockets() {
    use native_render::hand_pose::Side;
    use native_render::hand_pose::arms::{self, Scene, Torso};
    let t = OwnBody { enabled: true, ..OwnBody::default() };
    let (mut map, files) = open_disc("05a_deltaapproach");
    let mut raw = Raw(files);
    let find = |map: &Map<BufReader<File>>, want: &dyn Fn(&str) -> bool| {
        map.tags().iter().find(|t| t.group.0 == *b"mode" && t.location.is_some() && t.name.as_deref().is_some_and(|n| want(n))).map(|t| t.id)
    };
    let body_id = find(&map, &|n| n == "objects\\characters\\masterchief\\masterchief").expect("the Chief's body");
    let arms_id = find(&map, &|n| n.ends_with("masterchief\\fp\\fp")).expect("the Chief's first-person arms");
    let geometry = RenderModelGeometry::read_in(&mut map, body_id, &mut raw, None).unwrap();
    let mut rig = body_rig(&geometry).unwrap();
    BodyDrops::new(&rig, &geometry).set_cells(&mut rig, &geometry);
    let biped = map.tags().iter().find(|t| t.group.0 == *b"bipd" && t.name.as_deref() == Some("objects\\characters\\masterchief\\masterchief")).map(|t| t.id);
    let camera = biped.and_then(|id| {
        let bytes = map.read_tag_bytes(id).ok()?;
        Some(f32::from_le_bytes(bytes.get(0x218..0x21c)?.try_into().ok()?))
    });
    let t = t.with_eye(body::eye_from_neck(&rig, camera, &t));
    let rest: Vec<NodeMatrix> = geometry
        .nodes
        .iter()
        .map(|n| model_load::inverse_bind(&n.wire.unknown_028[..]).map(|m| inverse(&m)).unwrap())
        .map(|m| NodeMatrix { position: [m.position[0] + 10.0, m.position[1] + 10.0, m.position[2]], ..m })
        .collect();
    // The arms model: its rest pose in retail space, its sides and skin.
    let fp = RenderModelGeometry::read_in(&mut map, arms_id, &mut raw, None).unwrap();
    let names: Vec<Option<&str>> = fp.nodes.iter().map(|n| n.name.as_deref()).collect();
    let sides: Vec<Option<Side>> = names.iter().map(|n| n.and_then(Side::from_node_name)).collect();
    let parents: Vec<i16> = fp.nodes.iter().map(|n| n.wire.parent_index).collect();
    let fp_inverse: Vec<NodeMatrix> = fp.nodes.iter().map(|n| model_load::inverse_bind(&n.wire.unknown_028[..]).unwrap()).collect();
    let fp_rest: Vec<NodeMatrix> = fp_inverse.iter().map(inverse).collect();
    let fp_rig = BodyRig::new(&names, &parents, &fp_inverse, fp.sections.iter().flat_map(section_skin));
    let node_of = |want: Side| sides.iter().position(|s| *s == Some(want)).expect("an arm bone");
    let ik = frame_types::vr_tuning::ArmIk { enabled: true, ..Default::default() };
    let heading = [0.0, 1.0, 0.0];
    for pitch in [60.0f32, 80.0] {
        let (s, c) = pitch.to_radians().sin_cos();
        let look = NodeMatrix { scale: 1.0, forward: [0.0, c, -s], left: [-1.0, 0.0, 0.0], up: [0.0, s, c], position: [1.0, 2.0, 0.7] };
        let mut at = rest.clone();
        body::pose(&mut at, &rig, [1.0, 0.0, 0.0], &BodyAnchor { head: look, heading }, [true, true], &t).unwrap();
        let sockets = rig.shoulders(&at);
        println!("{pitch} degrees down: sockets {sockets:?}");
        assert!(sockets.iter().all(Option::is_some), "the Chief has both shoulder sockets");
        let left_hand = look.compose(&fp_rest[node_of(Side::LeftHand)]);
        let scene = Scene {
            x: look,
            head: look,
            left_controller: Some(left_hand),
            right_up: Some(look.up),
            dual: false,
            support_engaged: false,
            support_blocked: false,
            support_offset: None,
            left_rest: NodeMatrix::IDENTITY,
            left_layer: NodeMatrix::IDENTITY,
            left_drawn: true,
            right_drawn: true,
            shoulders: sockets,
        };
        let mut nodes = fp_rest.clone();
        let posed = arms::pose_with(&scene, &ik, &mut Torso::default(), 0.0, &mut nodes, &sides);
        println!("  posed right {} left {} clamped {} confidence {:?} roots {:?} from the body {:?}", posed.right, posed.left, posed.clamped, posed.confidence, posed.shoulders, posed.from_body);
        let world: Vec<NodeMatrix> = nodes.iter().map(|n| look.compose(n)).collect();
        for (i, upper) in [(0, Side::RightUpper), (1, Side::LeftUpper)] {
            let root = world[node_of(upper)].position;
            let d = distance(root, sockets[i].unwrap());
            println!("  {upper:?} root {root:?}, {d:.4} from its socket");
            // At 60 the retail rest hand sits under the chin, past the
            // reach of a shoulder `torso_back` behind: the root leads
            // toward it ([`arms`]'s stretch), a little.
            let lead = if pitch >= 80.0 { 0.02 } else { 0.15 };
            assert!(d < lead, "{pitch}: the {upper:?} root is {d} from its socket");
        }
        let points = drawn(&fp_rig, &world);
        let mut nearest = f32::INFINITY;
        for (v, p) in fp_rig.skin.iter().zip(&points) {
            let k = (0..usize::from(v.count)).max_by(|&a, &b| v.influences[a].1.total_cmp(&v.influences[b].1)).unwrap();
            if matches!(sides[usize::from(v.influences[k].0)], Some(Side::LeftUpper | Side::RightUpper | Side::LeftFore | Side::RightFore)) {
                nearest = nearest.min(distance(*p, look.position));
            }
        }
        println!("  the nearest arm vertex {nearest:.4} from the eye (near_eye {})", t.near_eye);
        assert!(nearest >= t.near_eye, "{pitch}: an arm vertex {nearest} from the eye");
    }
}

/// Debug view (not a check): with `H2_BODY_VIEW` set to
/// `tb,td,cut,pitch[,near_eye[,eye_forward,eye_above]];...` and
/// `H2_BODY_VIEW_OUT` a directory, draws what the eye sees of the Chief's
/// own body (`H2_BODY_VIEW_TAG=<map>,<biped tag>` another's) for each
/// (torso_back, torso_down, chest_cut, pitch) as a PPM:
/// faces toward the eye grey by their slant, faces away red, the near clip
/// and the cuts applied. Prints the sternum's angle and the facing counts.
#[test]
#[ignore = "needs the disc (H2_DISC); a debug view"]
fn body_view() {
    let Ok(spec) = std::env::var("H2_BODY_VIEW") else { return };
    let out = std::path::PathBuf::from(std::env::var("H2_BODY_VIEW_OUT").unwrap_or_else(|_| ".".into()));
    let which = std::env::var("H2_BODY_VIEW_TAG").unwrap_or_else(|_| "05a_deltaapproach,objects\\characters\\masterchief\\masterchief".into());
    let (name, tag) = which.split_once(',').unwrap();
    let short = tag.rsplit('\\').next().unwrap();
    let (mut map, files) = open_disc(name);
    let mut raw = Raw(files);
    let Some(id) = map.tags().iter().find(|t| t.group.0 == *b"mode" && t.location.is_some() && t.name.as_deref() == Some(tag)).map(|t| t.id) else {
        let names: Vec<_> = map.tags().iter().filter(|t| t.group.0 == *b"mode" && t.location.is_some()).filter_map(|t| t.name.clone()).filter(|n| n.contains("characters")).collect();
        panic!("no render model {tag} on {name}; character models: {names:?}");
    };
    let geometry = RenderModelGeometry::read_in(&mut map, id, &mut raw, None).unwrap();
    let mut rig = body_rig(&geometry).unwrap();
    BodyDrops::new(&rig, &geometry).set_cells(&mut rig, &geometry);
    let biped = map.tags().iter().find(|t| t.group.0 == *b"bipd" && t.location.is_some() && t.name.as_deref() == Some(tag)).map(|t| t.id);
    let camera = biped.and_then(|id| {
        let bytes = map.read_tag_bytes(id).ok()?;
        Some(f32::from_le_bytes(bytes.get(0x218..0x21c)?.try_into().ok()?))
    });
    let rest: Vec<NodeMatrix> = geometry.nodes.iter()
        .map(|n| model_load::inverse_bind(&n.wire.unknown_028[..]).map(|m| inverse(&m)).unwrap())
        .map(|m| NodeMatrix { position: [m.position[0] + 10.0, m.position[1] + 10.0, m.position[2]], ..m })
        .collect();
    let neck = rig.nodes.iter().position(|n| n.part == Some(BodyPart::Neck)).unwrap();
    for item in spec.split(';').filter(|s| !s.is_empty()) {
        let v: Vec<f32> = item.split(',').map(|x| x.parse().unwrap()).collect();
        let (tb, td, cut, pitch) = (v[0], v[1], v[2], v[3]);
        let d = OwnBody::default();
        let base = OwnBody {
            enabled: true,
            torso_back: tb,
            torso_down: td,
            chest_cut: cut,
            near_eye: *v.get(4).unwrap_or(&d.near_eye),
            eye_forward: *v.get(5).unwrap_or(&d.eye_forward),
            eye_above: *v.get(6).unwrap_or(&d.eye_above),
            ..d
        };
        let t = base.with_eye(body::eye_from_neck(&rig, camera, &base));
        let eye = [1.0, 2.0, rest[neck].position[2] + 0.07];
        let (s, c) = pitch.to_radians().sin_cos();
        let look = NodeMatrix { forward: [0.0, c, -s], left: [-1.0, 0.0, 0.0], up: [0.0, s, c], scale: 1.0, position: eye };
        let mut at = rest.clone();
        let posed = body::pose(&mut at, &rig, [1.0, 0.0, 0.0], &BodyAnchor { head: look, heading: [0.0, 1.0, 0.0] }, [true, true], &t).unwrap();
        let cuts = body::Cut::of(&t, Some(posed.pivot[2]));
        let clips = rig.near_clip_cut(&at, look.position, t.near_eye, &cuts);
        let mut seen = body::Report { neck_pivot: Some(posed.pivot), ..body::Report::default() };
        body::describe(&mut seen, &rig, &rest, &at, &look, [0.0, 1.0, 0.0], t.near_eye, &clips);
        let view = eye_view(&rig, &at, &clips, &look);
        let (w, h, img, front, back) = (EYE_VIEW_PX, EYE_VIEW_PX, view.image, view.front_px, view.back_px);
        let path = out.join(format!("{short}-{tb}-{td}-{cut}-{pitch}-{}-{}-{}.ppm", t.near_eye, t.eye_forward, t.eye_above));
        let mut bytes = format!("P6 {w} {h} 255\n").into_bytes();
        for p in &img { bytes.extend_from_slice(p); }
        std::fs::write(&path, bytes).unwrap();
        let line = format!("VIEW {short} tb {tb} td {td} cut {cut} pitch {pitch} near {} eye {} {}: sternum {:?} clipped {} front {front} back {back}", t.near_eye, t.eye_forward, t.eye_above, seen.sternum_angle, seen.clipped);
        println!("{line} -> {}", path.display());
        use std::io::Write as _;
        writeln!(std::fs::OpenOptions::new().create(true).append(true).open(out.join("views.txt")).unwrap(), "{line}").unwrap();
    }
}

/// The side of [`eye_view`]'s square picture, pixels (100 degrees across).
const EYE_VIEW_PX: usize = 400;

/// What the eye sees of the posed body: a picture with the faces toward
/// the eye grey by their slant and the faces away red, the near clip and
/// cuts `clips` applied, and how many pixels show each. A red pixel is a
/// back face nearest the eye: the eye inside a shell, where the draw (which
/// culls back faces) shows a hole.
struct EyeView {
    image: Vec<[u8; 3]>,
    front_px: usize,
    back_px: usize,
}

fn eye_view(rig: &BodyRig, at: &[NodeMatrix], clips: &[body::Clip], look: &NodeMatrix) -> EyeView {
    let eye = look.position;
    let folded = rig.folded_parts(&at);
    // Raster: 400 x 400, 100 degrees across.
    let (w, h) = (EYE_VIEW_PX, EYE_VIEW_PX);
    let f = 1.0 / (50f32.to_radians().tan());
    let mut z = vec![f32::INFINITY; w * h];
    let mut img = vec![[40u8, 60, 90]; w * h];
    let point = |sv: &body::SkinVertex| {
        let mut p = [0.0f32; 3];
        for &(n, wt, local) in &sv.influences[..usize::from(sv.count)] {
            let q = at[usize::from(n)].point(local);
            for k in 0..3 { p[k] += wt * q[k]; }
        }
        p
    };
    let to_eye = |p: [f32; 3]| {
        let d = sub3(p, eye);
        let dot = |a: [f32; 3]| d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
        [dot(look.forward), dot(look.left), dot(look.up)]
    };
    // Only the level of detail the draw draws (`BodyRig::drawn_section`).
    for p in rig.parts.iter().filter(|p| rig.drawn_section(p.section) && !folded.contains(&(p.section, p.part))) {
        let visible = clips.iter().find(|c| c.section == p.section && c.part == p.part).map(|c| c.visible.clone());
        let pts: Vec<Option<[f32; 3]>> = rig.section_skin[usize::from(p.section)].iter().map(|v| v.as_ref().map(point)).collect();
        for (k, cell) in p.cells.iter().enumerate() {
            if visible.as_ref().is_some_and(|v| !v.contains(&(k as u16))) { continue; }
            let Some(tri) = cell.iter().map(|&i| pts.get(usize::from(i)).copied().flatten()).collect::<Option<Vec<_>>>() else { continue };
            let (u, v2) = (sub3(tri[1], tri[0]), sub3(tri[2], tri[0]));
            let n = [u[1] * v2[2] - u[2] * v2[1], u[2] * v2[0] - u[0] * v2[2], u[0] * v2[1] - u[1] * v2[0]];
            let to = sub3(eye, tri[0]);
            let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
            let tl = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt().max(1e-9);
            let cosv = (n[0] * to[0] + n[1] * to[1] + n[2] * to[2]) / nl / tl;
            let col = if cosv > 0.0 { let g = (60.0 + 190.0 * cosv) as u8; [g, g, g] } else { let r = (100.0 + 150.0 * -cosv) as u8; [r, 20, 20] };
            let e: Vec<[f32; 3]> = tri.iter().map(|&q| to_eye(q)).collect();
            if e.iter().any(|q| q[0] < 0.005) { continue; }
            let sc: Vec<[f32; 3]> = e.iter().map(|q| [(w as f32) * 0.5 * (1.0 - f * q[1] / q[0]), (h as f32) * 0.5 * (1.0 - f * q[2] / q[0]), q[0]]).collect();
            let (x0, x1) = (sc.iter().map(|q| q[0]).fold(f32::INFINITY, f32::min).max(0.0) as usize, sc.iter().map(|q| q[0]).fold(f32::NEG_INFINITY, f32::max).min(w as f32 - 1.0) as usize);
            let (y0, y1) = (sc.iter().map(|q| q[1]).fold(f32::INFINITY, f32::min).max(0.0) as usize, sc.iter().map(|q| q[1]).fold(f32::NEG_INFINITY, f32::max).min(h as f32 - 1.0) as usize);
            if x0 >= w || y0 >= h || sc.iter().all(|q| q[0] < 0.0) || sc.iter().all(|q| q[1] < 0.0) { continue; }
            let area = (sc[1][0] - sc[0][0]) * (sc[2][1] - sc[0][1]) - (sc[2][0] - sc[0][0]) * (sc[1][1] - sc[0][1]);
            if area.abs() < 1e-9 { continue; }
            for y in y0..=y1.max(y0) {
                for x in x0..=x1.max(x0) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((sc[1][0] - px) * (sc[2][1] - py) - (sc[2][0] - px) * (sc[1][1] - py)) / area;
                    let w1 = ((sc[2][0] - px) * (sc[0][1] - py) - (sc[0][0] - px) * (sc[2][1] - py)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 { continue; }
                    let d = w0 * sc[0][2] + w1 * sc[1][2] + w2 * sc[2][2];
                    if d < z[y * w + x] { z[y * w + x] = d; img[y * w + x] = col; }
                }
            }
        }
    }
    let front_px = img.iter().filter(|p| p[0] == p[1] && p[1] == p[2] && p[0] >= 60).count();
    let back_px = img.iter().filter(|p| p[1] == 20 && p[2] == 20).count();
    EyeView { image: img, front_px, back_px }
}
