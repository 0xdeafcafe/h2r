//! What is said of how a real weapon's pictures lie on it
//! (`model.wrap.read`), by its counts.

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::tagdata_1::{disc_map, find_tag};

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn what_is_wrong_with_the_hammers_wrap_is_found() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "08b_deltacontrol");
    let tag = find_tag(&app, *b"weap", "gravity_hammer").ok_or_else(|| anyhow!("the level has no hammer"))?;
    let all = crate::api::Api::new().call(&mut app, "model.wrap.read", json!({ "tag": tag.0 })).map_err(|e| anyhow!("{e}"))?;
    let lies = &all["lies"];
    eprintln!("the hammer's wrap: {lies}");
    assert_eq!((&lies["faces"], &lies["size"]), (&json!(1169), &json!([256, 256])));
    let check = &lies["check"];
    let count = |of: &str| check[of].as_array().map(Vec::len);
    assert_eq!((count("far"), count("nowhere"), count("over")), (Some(163), Some(13), Some(1)), "{check}");
    let dots = check["over"][0]["pixels"].as_f64().unwrap_or(0.0);
    assert!((dots - 1.5).abs() < 0.1, "{dots}");
    assert_eq!(check["around"], Value::Array(Vec::new()), "nothing goes round");
    assert_eq!(lies["pieces"], json!(21));
    assert!(check["places"].as_u64().is_some_and(|n| n < 21), "{check}");
    Ok(())
}
