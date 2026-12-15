//! `cargo xtask probe h3-gametype-settings`: Halo 3's game variant settings
//! from the retail disc (docs/formats/rules/halo3-game-types.md).

use std::path::Path;

use anyhow::Result;

use super::h3map::{H3Disc, be32, bei32};

const USAGE: &str = "\
cargo xtask probe h3-gametype-settings <halo3.iso> [filter] > settings.txt

Reads maps/mainmenu.map on the Xbox 360 disc and prints every `sily` setting
tag under multiplayer\\game_variant_settings\\: the setting's number, its
path, the option the tag marks as its default and every option's value with
its string id name, tab separated. A `sily` is `+0 setting number, +4 title,
+8 help string id, +0xc option count, +0x10 option block`; an option is 0x14
bytes: `+0 flags (bit 0 default)`, `+4 value (i32)`, `+0xc name string id`,
`+0x10 help string id`. `filter` keeps the paths containing it (`vip`,
`koth_`). Read only. Layouts: Assembly's retail Halo 3 plugins and the bytes
(no tag definition of `sily` is in crates/games/h3-map yet).
";

pub fn run(args: &[String]) -> Result<bool> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return Ok(true);
    }
    let Some(iso) = args.first() else {
        print!("{USAGE}");
        return Ok(false);
    };
    let flt = args.get(1).map(String::as_str).unwrap_or("");
    let disc = H3Disc::open(Path::new(iso))?;
    let mut m = disc.open_map("maps/mainmenu.map")?;
    m.load_strings()?;

    let mut rows: Vec<(u32, String, Option<i32>, Vec<String>)> = Vec::new();
    for i in 0..m.tags.len() {
        if !m.is(i, "sily") || !m.name(i).contains(flt) {
            continue;
        }
        let b = m.root(i, 0x14)?;
        let idx = be32(&b, 0);
        let n = be32(&b, 0xC) as usize;
        let a = be32(&b, 0x10);
        let raw = if n != 0 { m.tag(a, n * 0x14)? } else { Vec::new() };
        let mut opts = Vec::new();
        let mut default = None;
        for k in 0..n {
            let e = &raw[k * 0x14..(k + 1) * 0x14];
            let v = bei32(e, 4);
            opts.push(format!("{}={}", v, m.sid_blank(be32(e, 0xC))));
            if e[0] & 1 != 0 {
                default = Some(v);
            }
        }
        let name = m.name(i);
        let path = name.split("game_variant_settings\\").last().unwrap_or(name).to_string();
        rows.push((idx, path, default, opts));
    }
    rows.sort_by(|x, y| (x.0, &x.1).cmp(&(y.0, &y.1)));
    for (idx, path, default, opts) in rows {
        let d = default.map(|v| v.to_string()).unwrap_or_else(|| "None".to_string());
        println!("{}\t{}\tdefault={}\t{}", idx, path, d, opts.join(" "));
    }
    Ok(true)
}
