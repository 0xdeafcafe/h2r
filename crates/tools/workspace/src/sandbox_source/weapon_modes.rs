//! A unit accepts a weapon only when its graph resolves the idle for the
//! current mode, class and type (0xcd6a0, 0x10fcd0, 0x1db170). Reuse clips
//! on the same skeleton in the built image. Leave the weapon's labels intact.

use super::{Body, LooseTag, Record, Str, Val, decode, def_of, encode_as, facets};
use crate::sandbox::{Resolved, Row};

const BRUTE: &str = r"objects\characters\brute\brute";
const CYBORG: &str = r"halo1\characters\cyborg\cyborg";
const ELITE: &str = r"halo1\characters\elite\elite";
const CHIEF: &str = r"objects\characters\masterchief\masterchief";
const DERVISH: &str = r"objects\characters\dervish\dervish";
const H2_ELITE: &str = r"objects\characters\elite\elite";

pub(super) fn bind(set: &Resolved, target: &str, graph: &mut LooseTag) -> Result<(), String> {
    let path = graph.key.path.as_str();
    if !matches!(path, BRUTE | CYBORG | ELITE | CHIEF | DERVISH | H2_ELITE) {
        return Ok(());
    }
    let target = set.get(target).expect("checked in new");
    let weapons = facets::axis_sandbox(set, target, "weapons");
    if weapons.id != "halo1" {
        return Ok(());
    }
    let installed = |role: &str| matches!(weapons.roles.get(role), Some(Row::Tag(_)));
    let pistol = matches!(weapons.role_row("weapon.brute.plasma"), Some(Row::Tag(_)));
    let spiker = installed("weapon.spiker");
    let shot = installed("weapon.brute.shot");
    let hammer = installed("weapon.gravity.hammer");
    if !hammer && !shot && !(path == BRUTE && (pistol || spiker)) {
        return Ok(());
    }

    let def = def_of(graph.key.group)?;
    let mut record = decode(def, graph).map_err(|e| e.to_string())?;
    let mut changed = false;
    for mode in rows(&mut record, "modes")? {
        if !matches!(label(mode), "combat" | "crouch") {
            continue;
        }
        let classes = rows(mode, "classes")?;
        // The CE Brute retains the H2 Brute's graph. Its plasma rifle
        // stance supplies the two pistols. Keep support:bs where present.
        if path == BRUTE {
            if pistol {
                changed |= add(classes, "pistol", "pp", "rifle")?;
            }
            if spiker {
                changed |= add(classes, "pistol", "spr", "rifle")?;
            }
        }
        if shot {
            let source = match path {
                BRUTE => "rifle",
                ELITE => "pistol",
                _ => "missile",
            };
            changed |= add(classes, "support", "bs", source)?;
        }
        if hammer {
            // Only some H2 Brute graphs carry the melee class. Players
            // prefer a sword stance, then a two-handed stance on this rig.
            for source in ["melee", "sword", "rifle", "pistol"] {
                if add(classes, "hammer", "gh", source)? {
                    changed = true;
                    break;
                }
            }
        }
    }
    if changed {
        let base = graph.tree().ok_or("missing weapon animation graph")?;
        let mut merged = encode_as(def, graph.key.clone(), &record, base.region, base.format)
            .map_err(|e| e.to_string())?;
        if let Body::Tree(tree) = &mut merged.body {
            tree.losses = base.losses.clone();
        }
        *graph = merged;
    }
    Ok(())
}

fn label(row: &Record) -> &str {
    match row.get("name") {
        Some(Val::String(Str::Text(s))) => s,
        _ => "",
    }
}

fn rows<'a>(r: &'a mut Record, key: &str) -> Result<&'a mut Vec<Record>, String> {
    match r.get_mut(key) {
        Some(Val::Block(rows)) => Ok(rows),
        _ => Err(format!("missing graph block {key}")),
    }
}

fn idle(ty: &Record) -> bool {
    matches!(ty.get("actions"), Some(Val::Block(actions)) if actions.iter().any(|a|
        label(a) == "idle" && matches!(a.get("animation_index"), Some(Val::Int(i)) if *i >= 0)))
}

// A wildcard stance can lack the swings, which live on a specific
// weapon type. Preserve the original clip indices and action/overlay kind.
fn hammer_strikes(classes: &[Record], source: &str, ty: &mut Record) -> Result<(), String> {
    let clips = |class: &str, kind: &str, block: &str| {
        let class = classes.iter().find(|c| label(c) == class)?;
        let Val::Block(types) = class.get("types")? else {
            return None;
        };
        let donor = types.iter().find(|t| label(t) == kind)?;
        let Val::Block(clips) = donor.get(block)? else {
            return None;
        };
        Some(clips)
    };
    if source == "rifle" {
        // CE has AR overlays. Stripped H2 player graphs can have only
        // the battle or plasma rifle. Brutes keep their melee action.
        if rows(ty, "actions")?.iter().any(|a| label(a) == "melee") {
            return Ok(());
        }
        let overlays = rows(ty, "overlays")?;
        for kind in ["ar", "br", "pr"] {
            let Some(donor) = clips(source, kind, "overlays") else {
                continue;
            };
            let before = overlays.len();
            for clip in donor {
                if matches!(clip.get("label"), Some(Val::String(Str::Text(s)))
                    if matches!(s.as_str(), "melee" | "melee_strike_1" | "melee_strike_2"))
                    && !overlays.iter().any(|a| a.get("label") == clip.get("label"))
                {
                    overlays.push(clip.clone());
                }
            }
            if overlays.len() > before {
                break;
            }
        }
    } else if source == "sword"
        && let Some(donor) = clips("pistol", "any", "actions")
    {
        // The CE Elite's sword stance names only its idle. Both modes
        // keep the actual sword swings on the pistol wildcard.
        let actions = rows(ty, "actions")?;
        for (from, to) in [
            ("sword_melee:var0", "melee"),
            ("sword_melee_airborne", "melee_airborne"),
        ] {
            if !actions.iter().any(|a| label(a) == to)
                && let Some(clip) = donor.iter().find(|a| label(a) == from)
            {
                let mut swing = clip.clone();
                swing
                    .set("name", Val::text(to))
                    .map_err(|e| e.to_string())?;
                actions.push(swing);
            }
        }
    }
    Ok(())
}

// Only the specific requested type gains a binding. The class-wide
// wildcard and all other types keep their actions and overlays.
fn add(classes: &mut Vec<Record>, class: &str, kind: &str, source: &str) -> Result<bool, String> {
    let Some(donor) = classes.iter().find(|c| label(c) == source) else {
        return Ok(false);
    };
    let Some(Val::Block(types)) = donor.get("types") else {
        return Ok(false);
    };
    let Some(template) = types.iter().find(|t| label(t) == "any" && idle(t)) else {
        return Ok(false);
    };
    let mut ty = template.clone();
    if class == "hammer" {
        hammer_strikes(classes, source, &mut ty)?;
    }
    ty.set("name", Val::text(kind)).map_err(|e| e.to_string())?;
    if let Some(index) = classes.iter().position(|c| label(c) == class) {
        let types = rows(&mut classes[index], "types")?;
        if types
            .iter()
            .any(|t| label(t) == kind || (label(t) == "any" && idle(t)))
        {
            return Ok(false);
        }
        // E.g. the CE cyborg already has support:any landings and a
        // grenade throw. Those keep precedence over the borrowed stance.
        if let Some(any) = types.iter().find(|t| label(t) == "any") {
            for (block, key) in [("actions", "name"), ("overlays", "label")] {
                if let Some(Val::Block(existing)) = any.get(block) {
                    rows(&mut ty, block)?
                        .retain(|new| !existing.iter().any(|old| old.get(key) == new.get(key)));
                }
            }
        }
        types.push(ty);
    } else {
        let mut added = donor.clone();
        added
            .set("name", Val::text(class))
            .map_err(|e| e.to_string())?;
        *rows(&mut added, "types")? = vec![ty];
        classes.push(added);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::{Sandbox, resolve};
    use map::FourCC;
    use std::collections::BTreeSet;
    use tags::defs::{default_record, encode};
    use tags::repo::{Region, TagKey};
    use vfs::level_map::Mix;

    fn sandboxes(with_halo3: bool) -> Resolved {
        let mut files = vec![
            Sandbox::parse(
                "halo1",
                include_str!("../../../../../content/halo1/sandboxes/halo1.sandbox.yaml"),
            )
            .unwrap(),
            Sandbox::parse(
                "halo2",
                include_str!("../../../../../content/core/sandboxes/halo2.sandbox.yaml"),
            )
            .unwrap(),
        ];
        if with_halo3 {
            files.push(
                Sandbox::parse(
                    "halo3",
                    include_str!("../../../../../content/halo3/sandboxes/halo3.sandbox.yaml"),
                )
                .unwrap(),
            );
        }
        let store: BTreeSet<_> = files
            .iter()
            .flat_map(Sandbox::named)
            .map(|(_, k)| k)
            .collect();
        resolve(files, &store).unwrap()
    }

    fn fixture(path: &str, source: &str, native_idle: bool) -> LooseTag {
        let key = TagKey::new(FourCC(*b"jmad"), path);
        let def = def_of(key.group).unwrap();
        let named = |field: &str, name: &str| {
            let mut row = default_record(def.child(field).unwrap());
            row.set("name", Val::text(name)).unwrap();
            row
        };
        let mut graph = default_record(def);
        let mut mode = named("modes", "combat");
        for (name, include_idle) in [(source, true), ("support", native_idle)] {
            let mut class = named("modes.classes", name);
            let mut ty = named("modes.classes.types", "any");
            for action in ["throw_grenade", "idle"] {
                if action == "idle" && !include_idle {
                    continue;
                }
                let mut row = named("modes.classes.types.actions", action);
                row.set(
                    "animation_index",
                    Val::Int(if name == source { 9 } else { 3 }),
                )
                .unwrap();
                row.set("graph_index", Val::Int(-1)).unwrap();
                rows(&mut ty, "actions").unwrap().push(row);
            }
            rows(&mut class, "types").unwrap().push(ty);
            rows(&mut mode, "classes").unwrap().push(class);
        }
        rows(&mut graph, "modes").unwrap().push(mode);
        encode(def, key, &graph, Region::Metadata).unwrap()
    }

    #[test]
    fn brute_uses_installed_pistol_types_only_on_the_ce_weapons_axis() {
        let mut set = sandboxes(true);
        let mut graph = fixture(BRUTE, "rifle", true);
        let original = graph.clone();
        bind(&set, "halo2", &mut graph).unwrap();
        assert_eq!(graph, original);
        let mix = Mix {
            weapons: "halo1".into(),
            ..Mix::uniform("halo2")
        };
        set.add_mix(&mix).unwrap();
        bind(&set, &mix.id(), &mut graph).unwrap();
        let def = def_of(graph.key.group).unwrap();
        let r = decode(def, &graph).unwrap();
        assert_eq!(r.at("modes[0].classes[2].name"), Some(&Val::text("pistol")));
        for (i, kind) in ["pp", "spr"].iter().enumerate() {
            let prefix = format!("modes[0].classes[2].types[{i}]");
            assert_eq!(r.at(&format!("{prefix}.name")), Some(&Val::text(kind)));
            assert_eq!(
                r.at(&format!("{prefix}.actions[1].animation_index")),
                Some(&Val::Int(9))
            );
        }
        let once = graph.clone();
        bind(&set, &mix.id(), &mut graph).unwrap();
        assert_eq!(graph, once);
        let mut partial = original;
        bind(&sandboxes(false), "halo1", &mut partial).unwrap();
        let r = decode(def, &partial).unwrap();
        assert_eq!(
            r.at("modes[0].classes[2].types[0].name"),
            Some(&Val::text("pp"))
        );
        assert!(r.at("modes[0].classes[2].types[1].name").is_none());
    }

    #[test]
    fn hammer_binds_a_stance_on_the_current_rig_only_when_installed() {
        let full = sandboxes(true);
        let partial = sandboxes(false);
        for (path, source) in [
            (BRUTE, "melee"),
            (BRUTE, "rifle"),
            (CYBORG, "rifle"),
            (ELITE, "sword"),
            (CHIEF, "sword"),
            (DERVISH, "sword"),
            (H2_ELITE, "sword"),
        ] {
            let original = fixture(path, source, true);
            let def = def_of(original.key.group).unwrap();
            for (set, installed) in [(&partial, false), (&full, true)] {
                let mut graph = original.clone();
                bind(set, "halo1", &mut graph).unwrap();
                let mut r = decode(def, &graph).unwrap();
                let mode = &mut rows(&mut r, "modes").unwrap()[0];
                let class = rows(mode, "classes")
                    .unwrap()
                    .iter()
                    .find(|c| label(c) == "hammer");
                assert_eq!(class.is_some(), installed, "{path}: {source}");
                if let Some(class) = class {
                    assert_eq!(class.at("types[0].name"), Some(&Val::text("gh")));
                    assert_eq!(
                        class.at("types[0].actions[1].animation_index"),
                        Some(&Val::Int(9))
                    );
                }
            }
        }
    }

    #[test]
    fn hammer_keeps_rifle_strikes_and_elite_sword_swings_on_their_own_rigs() {
        for (path, kind) in [(CYBORG, "ar"), (CHIEF, "pr"), (ELITE, "any")] {
            let (source, class, block, key, label_in, label_out) = if path == ELITE {
                (
                    "sword",
                    "pistol",
                    "actions",
                    "name",
                    "sword_melee:var0",
                    "melee",
                )
            } else {
                (
                    "rifle",
                    "rifle",
                    "overlays",
                    "label",
                    "melee_strike_1",
                    "melee_strike_1",
                )
            };
            let fixture = fixture(path, source, true);
            let def = def_of(fixture.key.group).unwrap();
            let mut record = decode(def, &fixture).unwrap();
            let mode = &mut rows(&mut record, "modes").unwrap()[0];
            let classes = rows(mode, "classes").unwrap();
            let mut donor = default_record(def.child("modes.classes.types").unwrap());
            donor.set("name", Val::text(kind)).unwrap();
            let field = format!("modes.classes.types.{block}");
            let mut clip = default_record(def.child(&field).unwrap());
            clip.set(key, Val::text(label_in)).unwrap();
            clip.set("animation_index", Val::Int(17)).unwrap();
            rows(&mut donor, block).unwrap().push(clip);
            if class != source {
                let mut row = default_record(def.child("modes.classes").unwrap());
                row.set("name", Val::text(class)).unwrap();
                classes.push(row);
            }
            let row = classes.iter_mut().find(|c| label(c) == class).unwrap();
            rows(row, "types").unwrap().push(donor);
            add(classes, "hammer", "gh", source).unwrap();
            let ty = &mut rows(classes.last_mut().unwrap(), "types").unwrap()[0];
            let clips = rows(ty, block).unwrap();
            let swing = clips
                .iter()
                .find(|c| c.get(key) == Some(&Val::text(label_out)))
                .unwrap();
            assert_eq!(swing.get("animation_index"), Some(&Val::Int(17)));
        }
    }

    #[test]
    fn brute_shot_keeps_existing_class_throws_idles_and_other_graphs() {
        let set = sandboxes(true);
        for (path, source) in [(CYBORG, "missile"), (ELITE, "pistol"), (CHIEF, "missile")] {
            let mut graph = fixture(path, source, false);
            bind(&set, "halo1", &mut graph).unwrap();
            let r = decode(def_of(graph.key.group).unwrap(), &graph).unwrap();
            let types = "modes[0].classes[1].types";
            assert_eq!(
                r.at(&format!("{types}[0].actions[0].animation_index")),
                Some(&Val::Int(3))
            );
            assert_eq!(r.at(&format!("{types}[1].name")), Some(&Val::text("bs")));
            assert_eq!(
                r.at(&format!("{types}[1].actions[0].name")),
                Some(&Val::text("idle"))
            );
            assert!(r.at(&format!("{types}[1].actions[1].name")).is_none());
        }
        for mut graph in [
            fixture(CYBORG, "missile", true),
            fixture(r"halo3\objects\characters\brute\brute", "rifle", false),
        ] {
            let original = graph.clone();
            bind(&set, "halo1", &mut graph).unwrap();
            assert_eq!(graph, original);
        }
    }
}
