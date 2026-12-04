//! `vr.grip`, `vr.grip.set` and `vr.grip.reset`: the live edit of the grip
//! contact the right hand holds the equipped weapon by
//! (docs/extensions/agent/agent-api-input.md, "vr.grip").
//!
//! The table lives in `native_render::hand_pose` (its `edit` module): the map
//! loader publishes the weapons a load names, the first-person extract pins
//! the grip it draws with, and a call here changes the pin only when the
//! session is a solo game that takes edits and the call names the map, the
//! weapon, its datum and the generation in force. The grip is presentation:
//! the shot's ray reads the stock grip's muzzle (`input::gun_aim`), not the pin,
//! so an edit moves the drawn fist only.

use agent_proto::sim::{REFUSED, SessionKind, SessionView};
use agent_proto::vr_grip::reason;
use agent_proto::{
    RpcError, VrGripReply, VrGripResetParams, VrGripSetParams, VrGripState, code, method,
};
use native_render::hand_pose as pose;
use serde_json::{Value, json};

fn refused(reason: &'static str, message: impl Into<String>, extra: Value) -> RpcError {
    let mut data = json!({ "reason": reason });
    if let (Some(into), Some(from)) = (data.as_object_mut(), extra.as_object()) {
        into.extend(from.clone());
    }
    RpcError {
        code: REFUSED,
        message: message.into(),
        data: Some(data),
    }
}

/// Whether this session takes a grip edit: a solo game (`Local`) that no Live
/// rule refuses. A session of peers shares one simulation, and the edit would
/// differ on one of them.
pub fn lease(view: SessionView, live_refusal: Option<&str>) -> Result<(), RpcError> {
    if let Some(why) = live_refusal {
        return Err(refused(
            reason::LEASE,
            format!("grip edits are refused in {why}"),
            json!({}),
        ));
    }
    let view = view.settle();
    if view.kind != SessionKind::Local {
        let why = view
            .why
            .unwrap_or_else(|| "grip edits are for a solo game".into());
        return Err(refused(
            reason::LEASE,
            format!("grip edits need a solo game: {why}"),
            json!({}),
        ));
    }
    Ok(())
}

fn refusal(r: pose::Refusal) -> RpcError {
    match r {
        pose::Refusal::Map => refused(
            reason::MAP,
            "the loaded map is not the one the call names",
            json!({}),
        ),
        pose::Refusal::Weapon => refused(
            reason::WEAPON,
            "the map has no such weapon",
            json!({}),
        ),
        pose::Refusal::Datum { resolved } => refused(
            reason::DATUM,
            "the datum is not the one the map resolves the weapon to",
            json!({ "datum": resolved }),
        ),
        pose::Refusal::NotEquipped => refused(
            reason::NOT_EQUIPPED,
            "the weapon is not in the right hand; the call never equips",
            json!({}),
        ),
        pose::Refusal::Stale { current } => refused(
            reason::STALE,
            "the grip changed since `base`; the last good grip stands",
            json!({ "generation": current }),
        ),
        pose::Refusal::Value => {
            RpcError::new(code::INVALID_PARAMS, "contact must be three finite numbers")
        }
    }
}

fn reply(a: pose::Applied) -> VrGripReply {
    VrGripReply {
        generation: a.generation,
        map: a.map,
        weapon: a.weapon,
        datum: a.datum,
        contact: a.contact,
        stock: a.stock,
    }
}

/// `vr.grip.set`, after the lease.
pub fn set(p: &VrGripSetParams) -> Result<VrGripReply, RpcError> {
    let request = pose::Request {
        map: &p.map,
        weapon: &p.weapon,
        datum: p.datum,
        base: p.base,
    };
    pose::set_grip(&request, p.contact)
        .map(reply)
        .map_err(refusal)
}

/// `vr.grip.reset`, after the lease.
pub fn reset(p: &VrGripResetParams) -> Result<VrGripReply, RpcError> {
    let request = pose::Request {
        map: &p.map,
        weapon: &p.weapon,
        datum: p.datum,
        base: p.base,
    };
    pose::reset_grip(&request).map(reply).map_err(refusal)
}

/// `vr.grip`.
pub fn state() -> VrGripState {
    let s = pose::grip_status();
    VrGripState {
        generation: s.generation,
        applied: s.applied,
        map: s.map,
        equipped: s.equipped,
        equipped_weapon: s.equipped_weapon,
        edit: s.edit.map(reply),
    }
}

fn answer(reply: impl serde::Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(reply).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}

fn params<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, RpcError> {
    serde_json::from_value(value).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
}

/// Registers the three methods on `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_game_method(method::VR_GRIP, agent::Access::Read, |_, _| answer(state()));
    agent.add_game_method(method::VR_GRIP_SET, agent::Access::Act, |value, ctx| {
        let p: VrGripSetParams = params(value)?;
        let (view, live) = ctx.read_guest(|m| {
            (
                crate::agent_glue::session_view(m),
                crate::agent_glue::live_edit_refusal(m),
            )
        })?;
        lease(view, live)?;
        answer(set(&p)?)
    });
    agent.add_game_method(method::VR_GRIP_RESET, agent::Access::Act, |value, ctx| {
        let p: VrGripResetParams = params(value)?;
        let (view, live) = ctx.read_guest(|m| {
            (
                crate::agent_glue::session_view(m),
                crate::agent_glue::live_edit_refusal(m),
            )
        })?;
        lease(view, live)?;
        answer(reset(&p)?)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::VrGripDoc;
    use std::sync::Mutex;

    /// The tests share `hand_pose`'s table.
    static SERIAL: Mutex<()> = Mutex::new(());

    const SHOTGUN: &str = r"objects\weapons\rifle\shotgun\shotgun";
    const SMG: &str = r"objects\weapons\rifle\smg\smg";
    const DATUM: u16 = 0x1a2;
    const ITEM: &str = include_str!("../../../../content/vr/grips/shotgun.grip.yaml");

    fn view(kind: SessionKind) -> SessionView {
        SessionView {
            kind,
            ..Default::default()
        }
    }

    /// Each test publishes its own load, so no two share an edit.
    static LOADS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(100);

    /// A map load with the shotgun in the right hand: its number and the
    /// grip the first extract draws.
    fn load() -> (u64, pose::Grip) {
        let load = LOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        pose::publish_weapons(
            "a30",
            load,
            [(SHOTGUN.to_owned(), DATUM), (SMG.to_owned(), 0x1b0)],
        );
        (load, draw(load))
    }

    fn draw(load: u64) -> pose::Grip {
        pose::pin_grip(
            "a30",
            load,
            Some(DATUM),
            pose::measured_grip(SHOTGUN).as_ref(),
        )
    }

    fn set_params(contact: [f32; 3], base: Option<u64>) -> VrGripSetParams {
        VrGripSetParams {
            map: "a30".into(),
            weapon: SHOTGUN.into(),
            datum: Some(u32::from(DATUM)),
            base,
            contact,
        }
    }

    fn reason_of(e: &RpcError) -> &str {
        e.data
            .as_ref()
            .and_then(|d| d["reason"].as_str())
            .unwrap_or_default()
    }

    #[test]
    fn the_item_converts_to_the_measured_stock_bit_for_bit() {
        let doc: VrGripDoc = serde_yaml_ng::from_str(ITEM).unwrap();
        doc.check().unwrap();
        let stock =
            pose::measured_grip(&doc.weapon).expect("the item names a weapon with a measured grip");
        let bits = |v: [f32; 3]| v.map(f32::to_bits);
        assert_eq!(bits(doc.grip.p), bits(stock.point), "contact");
        assert_eq!(doc.barrel.tip.map(bits), stock.tip.map(bits), "muzzle");
        assert_eq!(bits(doc.barrel.axis), bits(stock.axis), "axis");
        assert_eq!(
            doc.barrel.roll_deg.to_bits(),
            stock.roll_deg.to_bits(),
            "roll"
        );
        let rigid = agent_proto::vr_grip::VrGripArm::Rigid;
        assert_eq!((doc.arms.left, doc.arms.right), (rigid, rigid));
        assert_eq!(
            (stock.left_arm, stock.right_arm),
            (pose::ArmPolicy::Rigid, pose::ArmPolicy::Rigid)
        );
        // The item is the L1 float conversion of the measured centimetres.
        let world = |cm: [i16; 3]| cm.map(|c| f32::from(c) / 304.8);
        assert_eq!(bits(doc.grip.p), bits(world([-33, -4, -11])));
        assert_eq!(doc.barrel.tip.map(bits), Some(bits(world([52, 0, -1]))));
    }

    #[test]
    fn a_session_that_is_not_solo_or_is_refused_by_live_has_no_lease() {
        lease(view(SessionKind::Local), None).unwrap();
        for kind in [
            SessionKind::CoopHost,
            SessionKind::CoopGuest,
            SessionKind::MpHost,
            SessionKind::MpClient,
            SessionKind::Unknown,
            SessionKind::None,
        ] {
            let e = lease(view(kind), None).unwrap_err();
            assert_eq!(
                (e.code, reason_of(&e)),
                (REFUSED, reason::LEASE),
                "{kind:?}"
            );
        }
        let e = lease(view(SessionKind::Local), Some("a matchmaking game")).unwrap_err();
        assert_eq!(reason_of(&e), reason::LEASE);
    }

    #[test]
    fn set_applies_to_the_matching_load_only_and_reset_restores_the_stock_grip() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (load, stock) = load();
        let g0 = state().generation;
        assert_eq!(state().applied, g0);
        let moved = [-0.2, -0.01, -0.05];
        let first = set(&set_params(moved, Some(g0))).unwrap();
        assert_eq!(
            (first.generation, first.stock, first.contact),
            (g0 + 1, false, moved)
        );
        assert_eq!(draw(load).point, moved);
        assert_eq!(
            state().applied,
            g0 + 1,
            "the extract drew the new generation"
        );
        // Another load draws the stock grip: the edit was made for this one.
        let other = pose::pin_grip(
            "a30",
            load + 1000,
            Some(DATUM),
            pose::measured_grip(SHOTGUN).as_ref(),
        );
        assert_eq!(other, stock);
        let back = reset(&VrGripResetParams {
            map: "a30".into(),
            weapon: SHOTGUN.into(),
            datum: None,
            base: Some(g0 + 1),
        })
        .unwrap();
        assert_eq!(
            (back.generation, back.stock, back.contact),
            (g0 + 2, true, stock.point)
        );
        assert_eq!(
            draw(load),
            stock,
            "reset restores the stock grip bit for bit"
        );
        assert_eq!(state().applied, g0 + 2);
    }

    #[test]
    fn a_call_for_the_wrong_map_weapon_datum_or_generation_is_refused_and_names_why() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (load, _) = load();
        let at = [-0.1, 0.0, 0.0];
        let reasons = [
            (
                VrGripSetParams {
                    map: "b30".into(),
                    ..set_params(at, None)
                },
                reason::MAP,
            ),
            (
                VrGripSetParams {
                    weapon: r"objects\weapons\rifle\nope\nope".into(),
                    ..set_params(at, None)
                },
                reason::WEAPON,
            ),
            (
                VrGripSetParams {
                    datum: Some(1),
                    ..set_params(at, None)
                },
                reason::DATUM,
            ),
            (
                VrGripSetParams {
                    weapon: SMG.into(),
                    datum: None,
                    ..set_params(at, None)
                },
                reason::NOT_EQUIPPED,
            ),
            (set_params(at, Some(99)), reason::STALE),
        ];
        for (p, want) in reasons {
            let e = set(&p).unwrap_err();
            assert_eq!((e.code, reason_of(&e)), (REFUSED, want));
        }
        assert_eq!(
            set(&set_params([f32::NAN, 0., 0.], None)).unwrap_err().code,
            code::INVALID_PARAMS
        );
        assert_eq!(state().edit, None, "nothing was pinned");
        assert_eq!(draw(load), pose::measured_grip(SHOTGUN).unwrap());
    }

    /// The shot's ray comes from the controller's aim, which the grip edit
    /// never reaches: the hand the draw and the shot read is the same
    /// before and after the edit, and only the gun's placement moves.
    #[test]
    fn the_shot_ray_is_the_same_before_and_after_a_grip_edit() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        use pose::{Anchors, GunHand, place};
        let (_, stock) = load();
        let camera = frame_scene::Camera {
            position: [5.0, -3.0, 2.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 640, 480],
            near: 0.015625,
            far: 1024.0,
        };
        let root = pose::camera_frame(&camera).unwrap();
        let hand = GunHand {
            offset: [0.2, -0.1, -0.1],
            forward: [1.0, 0.1, 0.2],
            up: [0.0, 0.0, 1.0],
        };
        let before = place(
            &camera,
            Anchors::root(Some(&root)),
            Some(&hand),
            false,
            &stock,
        )
        .unwrap();
        let edited = pose::Grip {
            point: [-0.2, -0.01, -0.05],
            ..stock
        };
        let after = place(
            &camera,
            Anchors::root(Some(&root)),
            Some(&hand),
            false,
            &edited,
        )
        .unwrap();
        // The controller's frame (what the ray is made from) is `hand`; it is
        // an input of `place`, never an output. The barrel stays along the
        // controller's aim and the rig translates by the contact change alone.
        let bits = |v: [f32; 3]| v.map(f32::to_bits);
        assert_eq!(
            bits(before.barrel_direction),
            bits(after.barrel_direction),
            "barrel direction is stable"
        );
        assert_eq!(
            before.x.forward.map(f32::to_bits),
            after.x.forward.map(f32::to_bits)
        );
        assert_ne!(before.x.position, after.x.position, "the placed rig moved");
        assert_eq!(hand.forward, [1.0, 0.1, 0.2], "the hand is untouched");
    }
}
