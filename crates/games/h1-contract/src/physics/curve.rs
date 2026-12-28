//! Shared by the disc rig, h2 parity and Studio. All samples use the object
//! origin, world units per second and radians. No best-fit time shift.
use serde_json::{Value, json};

pub const VEHICLES: [&str; 6] = [
    "warthog",
    "rocket-warthog",
    "ghost",
    "banshee",
    "scorpion",
    "wraith",
];
pub const DRIVES: [&str; 10] = [
    "rest", "throttle", "turn25", "turn50", "turn100", "ramp", "coast", "slope", "landing", "flip",
];
pub const MOVES: [&str; 6] = ["rest", "walk", "run", "crouch", "jump", "fall-damage"];

/// Parameters of probe.move. Start seated, except for flip (pass a vehicle
/// handle and stand within reach). Place the body on the indicated fixture.
pub fn plan(subject: &str, case: &str) -> Result<Value, String> {
    let player = subject == "player";
    if !(if player {
        MOVES.contains(&case)
    } else {
        VEHICLES.contains(&subject) && DRIVES.contains(&case)
    }) {
        return Err(format!("unknown movement case {subject}/{case}"));
    }
    let steps = match case {
        "rest" | "landing" | "fall-damage" => json!([{"ticks":120}]),
        "flip" => json!([{"ticks":4,"buttons":["x"]},{"ticks":146}]),
        "walk" => json!([{"ticks":150,"left":[0,0.5]}]),
        "crouch" => json!([{"ticks":90,"left":[0,1],"buttons":["b"]},{"ticks":60}]),
        "jump" => json!([{"ticks":10},{"ticks":1,"buttons":["a"]},{"ticks":109}]),
        "coast" => json!([{"ticks":120,"left":[0,1]},{"ticks":170}]),
        "turn25" | "turn50" | "turn100" => {
            let speed = match case {
                "turn25" => 0.25,
                "turn50" => 0.5,
                _ => 1.0,
            };
            json!([{"ticks":60,"left":[0,speed]},{"ticks":220,"left":[0,speed],"right":[0.65,0]}])
        }
        _ => json!([{"ticks":150,"left":[0,1]}]),
    };
    let ticks: u64 = steps
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["ticks"].as_u64().unwrap())
        .sum();
    Ok(json!({"player":0,"steps":steps,"ticks":ticks}))
}

fn vector(row: &Value, key: &str) -> Result<[f64; 3], String> {
    serde_json::from_value(row[key].clone()).map_err(|_| format!("missing or invalid {key}"))
}
fn norm(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>() / (norm(a) * norm(b)))
        .clamp(-1., 1.)
        .acos()
}
fn sample(row: &Value, player: bool) -> Result<Value, String> {
    let pos = vector(row, "position")?;
    let f = vector(row, "forward")?;
    let up = vector(row, "up")?;
    let speed = norm(vector(row, "velocity")?);
    if !(0.99..=1.01).contains(&norm(f)) || !(0.99..=1.01).contains(&norm(up)) || !speed.is_finite()
    {
        return Err("invalid pose".into());
    }
    let mut v = json!({"position":pos,"forward":f,"turn":f[1].atan2(f[0]),"up":up,"speed":speed});
    if player {
        v["crouch"] = row["crouch"].clone();
        v["damage"] = row["store"]["h1"]["landing_damage"].clone();
    }
    Ok(v)
}

/// Compare all ticks, including roll on the flip and pitch on the ramp.
/// Expected rows have the same pose fields as the measured body.
pub fn compare(reference: &Value, probe: &Value) -> Result<Value, String> {
    let subject = reference["subject"].as_str().ok_or("missing subject")?;
    let case = reference["case"].as_str().ok_or("missing case")?;
    let n = plan(subject, case)?["ticks"].as_u64().unwrap() as usize;
    let player = subject == "player";
    let rows = probe["ticks"].as_array().ok_or("missing probe ticks")?;
    let expected = reference["ticks"]
        .as_array()
        .ok_or("missing oracle ticks")?;
    if probe["model"] != "halo1"
        || probe["subject"] != subject
        || probe["case"] != case
        || rows.len() != n
        || expected.len() != n
    {
        return Err("model, case or length mismatch".into());
    }
    let initial = if player {
        &probe["initial"]
    } else {
        &probe["initial"]["vehicle"]
    };
    let handle = initial["handle"].as_str().ok_or("missing initial handle")?;
    let def = initial["definition"]
        .as_str()
        .ok_or("missing initial definition")?;
    if probe["gaps"]["unported"] != json!([])
        || probe["gaps"]["definition"]
            .as_array()
            .ok_or("no gap report")?
            .iter()
            .any(|g| g["definition"] == def.trim_start_matches("0x"))
    {
        return Err("movement gap during run".into());
    }
    let start = rows[0]["tick"].as_u64().ok_or("missing tick")?;
    let mut out = Vec::with_capacity(n);
    let limits = [1. / 64., 1f64.to_radians(), 0.05, 0.02, 0.01];
    let mut worst = [0f64; 5];
    let mut first = None;
    for (i, (row, e)) in rows.iter().zip(expected).enumerate() {
        let a = if player { row } else { &row["vehicle"] };
        if start.checked_add(i as u64) != row["tick"].as_u64()
            || e["tick"] != row["tick"]
            || a["handle"] != handle
            || a["definition"] != def
            || !a["store"]["h1"].is_object()
            || (!player && case != "flip" && a["occupied_by_player"] != true)
        {
            return Err(format!("lost tick, driver or Halo 1 body at sample {i}"));
        }
        let x = sample(e, player)?;
        let y = sample(a, player)?;
        let p = vector(&x, "position")?;
        let q = vector(&y, "position")?;
        let diff = |k: &str| -> Result<f64, String> {
            Ok((x[k].as_f64().ok_or_else(|| format!("missing oracle {k}"))?
                - y[k]
                    .as_f64()
                    .ok_or_else(|| format!("missing observed {k}"))?)
            .abs())
        };
        let axis = |k| -> Result<f64, String> { Ok(angle(vector(&x, k)?, vector(&y, k)?)) };
        let error = [
            norm(std::array::from_fn(|j| p[j] - q[j])),
            axis("forward")?.max(axis("up")?),
            diff("speed")?,
            if player { diff("crouch")? } else { 0. },
            if player { diff("damage")? } else { 0. },
        ];
        for j in 0..5 {
            worst[j] = worst[j].max(error[j]);
            if error[j] > limits[j] {
                first.get_or_insert(start + i as u64);
            }
        }
        out.push(json!({"tick":row["tick"],"expected":x,"observed":y}));
    }
    Ok(
        json!({"method":"parity.curve","subject":subject,"case":case,"pass":first.is_none(),"first_difference":first,"metrics":["position","orientation","speed","crouch","damage"],"limits":limits,"max_error":worst,"ticks":out}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_script_fits_one_probe() {
        for s in VEHICLES.into_iter().chain(["player"]) {
            let cases: &[&str] = if s == "player" { &MOVES } else { &DRIVES };
            for c in cases {
                assert!((1..=290).contains(&plan(s, c).unwrap()["ticks"].as_u64().unwrap()));
            }
        }
    }
    #[test]
    fn interior_excursion_and_lost_ticks_fail() {
        let body = json!({"position":[0,0,0],"velocity":[0,0,0],"forward":[1,0,0],"up":[0,0,1],"occupied_by_player":true,"handle":"ff000001","definition":"0x10","store":{"h1":{}}});
        let mut r = json!({"subject":"ghost","case":"rest","ticks":[]});
        let mut a = json!({"subject":"ghost","case":"rest","model":"halo1","initial":{"vehicle":body},"ticks":[],"gaps":{"definition":[],"unported":[]}});
        for tick in 1..=120 {
            let mut e = body.clone();
            e["tick"] = json!(tick);
            r["ticks"].as_array_mut().unwrap().push(e);
            a["ticks"]
                .as_array_mut()
                .unwrap()
                .push(json!({"tick":tick,"vehicle":body}));
        }
        assert_eq!(compare(&r, &a).unwrap()["pass"], true);
        a["ticks"][61]["vehicle"]["position"][0] = json!(0.02);
        assert_eq!(compare(&r, &a).unwrap()["first_difference"], 62);
        a["ticks"][61]["tick"] = json!(63);
        assert!(compare(&r, &a).is_err());
    }
}
