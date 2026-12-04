//! The `vr-grip` item as a [`Grip`] and back (docs/extensions/game/vr-head-look.md,
//! "Editing the grip live"). The game reads `content/vr` at each map load
//! (`game::vr_grip_package`); the measured table is where the items were
//! generated from.
use agent_proto::VrGripDoc;
use agent_proto::vr_grip::{
    VR_GRIP_FORMAT, VrGripAnimation, VrGripArm, VrGripArms, VrGripBarrel, VrGripContact,
    VrGripFrame,
};

use super::{ArmPolicy, Grip};

fn policy(arm: VrGripArm) -> ArmPolicy {
    match arm {
        VrGripArm::Rigid => ArmPolicy::Rigid,
        VrGripArm::Hide => ArmPolicy::Hide,
        VrGripArm::HideUntracked => ArmPolicy::HideUntracked,
    }
}

fn arm(policy: ArmPolicy) -> VrGripArm {
    match policy {
        ArmPolicy::Rigid => VrGripArm::Rigid,
        ArmPolicy::Hide => VrGripArm::Hide,
        ArmPolicy::HideUntracked => VrGripArm::HideUntracked,
    }
}

/// The grip an item holds. `left_gun` is not an item field: it keeps the default.
pub fn doc_grip(doc: &VrGripDoc) -> Grip {
    Grip {
        point: doc.grip.p,
        support: doc.grip.support,
        tip: doc.barrel.tip,
        axis: doc.barrel.axis,
        roll_deg: doc.barrel.roll_deg,
        left_arm: policy(doc.arms.left),
        right_arm: policy(doc.arms.right),
        ..Grip::default()
    }
}

/// The item of `weapon` holding `grip`.
pub fn grip_doc(weapon: &str, grip: &Grip) -> VrGripDoc {
    VrGripDoc {
        format: VR_GRIP_FORMAT,
        weapon: weapon.to_owned(),
        character: "all".into(),
        grip: VrGripContact {
            from: VrGripFrame::Root,
            p: grip.point,
            support: grip.support,
        },
        barrel: VrGripBarrel {
            from: VrGripFrame::Root,
            axis: grip.axis,
            roll_deg: grip.roll_deg,
            tip: grip.tip,
        },
        arms: VrGripArms {
            right: arm(grip.right_arm),
            left: arm(grip.left_arm),
        },
        animation: VrGripAnimation::Locked,
    }
}

/// One item's text: the weapon path and its grip, or why it is not a grip.
pub fn parse_item(text: &str) -> Result<(String, Grip), String> {
    let doc: VrGripDoc = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    doc.check()?;
    Ok((doc.weapon.clone(), doc_grip(&doc)))
}

#[cfg(test)]
mod tests {
    use super::super::{MEASURED_WEAPONS, measured_grip};
    use super::*;
    use std::path::{Path, PathBuf};

    fn package() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr")
    }

    fn base(weapon: &str) -> &str {
        weapon.rsplit('\\').next().unwrap()
    }

    type Bits = ([u32; 3], Option<[u32; 3]>, [u32; 3], u32);

    fn bits(g: &Grip) -> Bits {
        (
            g.point.map(f32::to_bits),
            g.tip.map(|t| t.map(f32::to_bits)),
            g.axis.map(f32::to_bits),
            g.roll_deg.to_bits(),
        )
    }

    fn cm(v: [f32; 3]) -> String {
        let [x, y, z] = v.map(|c| (c * 304.8).round() as i32);
        format!("({x}, {y}, {z})")
    }

    /// The item's text: the comment, then the doc as Studio's Save writes it.
    fn text(weapon: &str, grip: &Grip) -> String {
        let muzzle = grip.tip.map_or(" and no muzzle".to_owned(), |t| {
            format!(" and muzzle {}", cm(t))
        });
        format!(
            "# The {}'s grip, measured in the first-person rig (crates/rewrites/native-render/src/hand_pose/defaults.rs).\n\
             # Root-local, world units: the stock centimetres {}{muzzle} divided by 304.8.\n{}",
            base(weapon),
            cm(grip.point),
            serde_yaml_ng::to_string(&grip_doc(weapon, grip)).unwrap()
        )
    }

    fn manifest_text(old: &str) -> String {
        let mut out: String = old.split("[[item]]").next().unwrap().to_owned();
        // The package's tuning item comes first; the grips follow, one per
        // measured weapon.
        out.push_str("[[item]]\nkind = \"vr-tuning\"\nsource = \"tuning.vr.yaml\"\nmaps = \"all\"\n\n");
        for w in MEASURED_WEAPONS {
            out.push_str(&format!(
                "[[item]]\nkind = \"vr-grip\"\nsource = \"grips/{}.grip.yaml\"\nmaps = \"all\"\n\n",
                base(w)
            ));
        }
        out.truncate(out.trim_end().len());
        out.push('\n');
        out
    }

    /// Writes the items and the manifest from the measured table:
    /// `cargo xtask test -p native-render --disc -E 'test(regenerate_the_measured_items)'`.
    #[test]
    #[ignore = "writes content/vr from the measured table"]
    fn regenerate_the_measured_items() {
        let dir = package();
        for w in MEASURED_WEAPONS {
            let grip = measured_grip(w).unwrap();
            std::fs::write(
                dir.join(format!("grips/{}.grip.yaml", base(w))),
                text(w, &grip),
            )
            .unwrap();
        }
        let old = std::fs::read_to_string(dir.join("package.toml")).unwrap();
        std::fs::write(dir.join("package.toml"), manifest_text(&old)).unwrap();
    }

    #[test]
    fn support_contacts_select_the_hold_per_weapon() {
        for weapon in MEASURED_WEAPONS {
            let path = package().join(format!("grips/{}.grip.yaml", base(weapon)));
            let (_, grip) = parse_item(&std::fs::read_to_string(path).unwrap()).unwrap();
            let heavy = matches!(base(weapon), "rocket_launcher" | "flak_cannon");
            let supported = heavy || matches!(base(weapon), "battle_rifle" | "covenant_carbine"
                | "shotgun" | "brute_shot" | "sniper_rifle" | "beam_rifle" | "sentinel_aggressor_beam");
            assert_eq!(grip.support.is_some(), supported, "{weapon}");
            if let Some(s) = grip.support {
                assert_eq!(s.shoulder.is_some(), heavy, "{weapon}");
                assert!(s.palm()[0] > grip.point[0], "{weapon} foregrip ahead of the fist");
                assert!(s.settle_s > 0.0, "{weapon}");
                if heavy {
                    let rifle = measured_grip(MEASURED_WEAPONS[0]).unwrap().support.unwrap();
                    assert!(s.settle_s > rifle.settle_s);
                }
            }
        }
    }

    #[test]
    fn the_packaged_items_are_the_measured_table_bit_for_bit() {
        let dir = package();
        for w in MEASURED_WEAPONS {
            let measured = measured_grip(w).unwrap();
            let file =
                std::fs::read_to_string(dir.join(format!("grips/{}.grip.yaml", base(w)))).unwrap();
            let (weapon, packaged) = parse_item(&file).unwrap_or_else(|e| panic!("{w}: {e}"));
            assert_eq!(weapon, w);
            assert_eq!(bits(&packaged), bits(&measured), "{w}");
            assert_eq!(packaged, measured, "{w}: arms and left gun too");
            assert_eq!(
                file,
                text(w, &measured),
                "{w}: the file is what the generator writes"
            );
        }
        let manifest = std::fs::read_to_string(dir.join("package.toml")).unwrap();
        assert_eq!(
            manifest,
            manifest_text(&manifest),
            "package.toml lists one item per measured weapon, in table order"
        );
    }
}
