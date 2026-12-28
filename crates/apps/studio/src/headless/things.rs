//! Exercise the real layouts and the same arrangement the socket asks for.
use super::{
    Headless, ONE_CONTEXT,
    tagdata_1::{disc_map, find_tag},
};
use anyhow::{Result, anyhow, ensure};
use serde_json::json;

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn library_by_thing_on_the_disc() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let disc = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = super::frame_shots::out_dir().join("by-thing");
    std::fs::create_dir_all(&out)?;
    for (level, group, leaf) in
        [("lockout", *b"weap", "sniper_rifle"), ("coagulation", *b"vehi", "warthog"), ("05a_deltaapproach", *b"bipd", "elite")]
    {
        let (_temp, mut app) = disc_map(&disc, level);
        app.wait_loads();
        app.sync_tags();
        let id = find_tag(&app, group, leaf).ok_or_else(|| anyhow!("missing {leaf} on {level}"))?;
        let address = app.tag_address(id).unwrap();
        let mut h = Headless::new([1440.0, 900.0], 1.0)?;
        h.frames(&mut app, 1)?;
        super::tagdata_1::open_data(&mut h, &mut app, id, false)?;
        let mut api = crate::api::Api::new();
        api.call(
            &mut app,
            "chain.layout",
            json!({
                "library":{"open":true, "scope":"scenario", "width":360},
                "tags":{"group_by":"thing"}
            }),
        )
        .map_err(|e| anyhow!("{e}"))?;
        let thing = api
            .call(
                &mut app,
                "library.thing",
                json!({
                    "scope":"scenario", "address":address.to_string()
                }),
            )
            .map_err(|e| anyhow!("{e}"))?;
        eprintln!("{level}: {address} (incomplete: {})", thing["incomplete"]);
        let parts = thing["parts"].as_array().unwrap();
        for part in parts {
            eprintln!("  {}: {}", part["name"], part["count"]);
        }
        ensure!(!parts.is_empty(), "no parts for {address}");
        h.frames(&mut app, 2)?;
        h.studio.library.select(&address);
        let path = out.join(format!("{leaf}.png"));
        h.screenshot(&mut app, 5, &path)?;
        eprintln!("{}", path.display());
        ensure!(h.studio.library.is_open(&format!("thing:{address}")), "owner is closed");
        ensure!(h.scene.items.iter().any(|i| i.label.contains("###library-thing-")), "no Library rows");
    }
    Ok(())
}
