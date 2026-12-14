//! Per-group overlay table for docs/engine/overlay.md.
//!
//! Reads the call graph database (read-only, `h2 graph build` writes it) and
//! groups every function by `owner_map::owner`. Prints the markdown table, the
//! bars and the owner counts the page quotes.
//!
//!     cargo xtask probe overlay-table [h2.db]

use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::{Result, bail};

use super::engine_map::{int, text};
use super::owner_map::owner;
use super::sqlite;

const USAGE: &str = "\
cargo xtask probe overlay-table [h2.db]

Prints the per-group function and byte table, the bars and the owner counts
that docs/engine/overlay.md quotes. The database defaults to
~/Library/Caches/h2recomp/graph/h2.db.
";

const ORDER: [&str; 15] = [
    "AI",
    "HaloScript",
    "Physics/Havok",
    "Animation",
    "Objects/units/weapons/vehicles",
    "Collision",
    "Effects",
    "Players/input/camera/FP",
    "Game engine",
    "Network",
    "UI/HUD",
    "Render front-end",
    "Sound",
    "Cache/tags/IO/pools/shell",
    "Maths/CRT/XDK",
];
const COLS: [&str; 5] = ["rust", "hooked", "lifted", "dropped", "host"];
const GLYPH: [&str; 5] = ["█", "▓", "░", "·", "▒"];

/// The group name of an owner-map family (the part before the first dot).
fn group_name(family: &str) -> Option<&'static str> {
    if family == "ai.hs" {
        return Some("HaloScript");
    }
    let head = family.split('.').next().unwrap_or("");
    let name = match head {
        "ai" => "AI",
        "hs" => "HaloScript",
        "havok" | "havok_glue" => "Physics/Havok",
        "anim" => "Animation",
        "coll" => "Collision",
        "fx" | "func" => "Effects",
        "players" | "input" | "camera" | "fp" => "Players/input/camera/FP",
        "gameeng" => "Game engine",
        "net" => "Network",
        "ui" => "UI/HUD",
        "render" => "Render front-end",
        "sound" => "Sound",
        "cache" | "data" | "main" => "Cache/tags/IO/pools/shell",
        "math" | "crt" => "Maths/CRT/XDK",
        "obj" | "unit" | "dmg" | "biped" | "veh" | "weap" | "dev" | "light" | "model" => {
            "Objects/units/weapons/vehicles"
        }
        _ => return None,
    };
    Some(name)
}

/// `12345` as `12,345`.
fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A float with a thousands separator in its integer part.
fn commas_f(text: &str) -> String {
    match text.split_once('.') {
        Some((int_part, frac)) => format!("{}.{}", commas(int_part.parse::<u64>().unwrap_or(0)), frac),
        None => commas(text.parse::<u64>().unwrap_or(0)),
    }
}

/// Kilobytes: no decimals from 10 KB up, one below.
fn kb(n: u64) -> String {
    let v = n as f64 / 1024.0;
    if n >= 10240 { commas_f(&format!("{v:.0}")) } else { commas_f(&format!("{v:.1}")) }
}

/// Python's `round`: halves go to the even neighbour.
fn round_even(x: f64) -> i64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as i64) % 2 != 0 {
        return (r - x.signum()) as i64;
    }
    r as i64
}

fn cell(v: (u64, u64)) -> String {
    if v.0 > 0 { format!("{} / {}", commas(v.0), kb(v.1)) } else { "0".to_string() }
}

pub fn run(args: &[String]) -> Result<bool> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return Ok(true);
    }
    if args.len() > 1 {
        print!("{USAGE}");
        return Ok(false);
    }
    let db: PathBuf = match args.first() {
        Some(p) => PathBuf::from(p),
        None => sqlite::default_db(),
    };
    let mut host: HashSet<u32> = HashSet::new();
    for r in sqlite::query(&db, "select addr from owners where side = 'host'")? {
        host.insert(int(&r, "addr") as u32);
    }
    let mut hook: HashSet<u32> = HashSet::new();
    for r in sqlite::query(&db, "select addr from owners where side = 'hook'")? {
        hook.insert(int(&r, "addr") as u32);
    }
    // rows[group][column] = (functions, bytes)
    let mut rows: [[(u64, u64); 5]; 15] = [[(0, 0); 5]; 15];
    for r in sqlite::query(&db, "select addr, bytes, side from functions order by addr")? {
        let addr = int(&r, "addr") as u32;
        let size = int(&r, "bytes");
        let side = text(&r, "side");
        let mut state = if host.contains(&addr) { "host".to_string() } else { side };
        if state == "lifted" && hook.contains(&addr) {
            state = "hooked".to_string();
        }
        let Some(col) = COLS.iter().position(|c| *c == state) else {
            bail!("function 0x{addr:x} has side {state}, not one of {COLS:?}");
        };
        let family = owner(addr).0;
        let Some(name) = group_name(family) else {
            bail!("function 0x{addr:x} has owner family {family}, which has no group");
        };
        let Some(gi) = ORDER.iter().position(|g| *g == name) else {
            bail!("no group {name}");
        };
        rows[gi][col].0 += 1;
        rows[gi][col].1 += size;
    }
    let mut total: [(u64, u64); 5] = [(0, 0); 5];
    for g in 0..ORDER.len() {
        for c in 0..COLS.len() {
            total[c].0 += rows[g][c].0;
            total[c].1 += rows[g][c].1;
        }
    }
    println!("| Group | Rust | Hooked | Lifted | Pruned | Host | Total |");
    println!("|---|---:|---:|---:|---:|---:|---:|");
    for g in 0..ORDER.len() {
        let n: u64 = rows[g].iter().map(|v| v.0).sum();
        let b: u64 = rows[g].iter().map(|v| v.1).sum();
        let cells: Vec<String> = rows[g].iter().map(|v| cell(*v)).collect();
        println!("| {} | {} | {} / {} |", ORDER[g], cells.join(" | "), commas(n), kb(b));
    }
    let n: u64 = total.iter().map(|v| v.0).sum();
    let b: u64 = total.iter().map(|v| v.1).sum();
    let cells: Vec<String> = total.iter().map(|v| format!("**{}**", cell(*v))).collect();
    println!("| **All** | {} | **{} / {}** |", cells.join(" | "), commas(n), kb(b));
    let width: usize = 40;
    println!();
    for g in 0..=ORDER.len() {
        let (label, d): (&str, [(u64, u64); 5]) = if g == ORDER.len() { ("All", total) } else { (ORDER[g], rows[g]) };
        let t: u64 = d.iter().map(|v| v.1).sum();
        let mut bar = String::new();
        let mut pct_rust = 0.0f64;
        let mut pct_dropped = 0.0f64;
        if t > 0 {
            for c in 0..COLS.len() {
                let k = round_even(width as f64 * d[c].1 as f64 / t as f64);
                for _ in 0..k.max(0) {
                    bar.push_str(GLYPH[c]);
                }
            }
            pct_rust = 100.0 * (d[0].1 + d[1].1) as f64 / t as f64;
            pct_dropped = 100.0 * d[3].1 as f64 / t as f64;
        }
        let mut chars: Vec<char> = bar.chars().take(width).collect();
        while chars.len() < width {
            chars.push('░');
        }
        let bar: String = chars.into_iter().collect();
        println!("{:<31} {} {:>6} KB  Rust+hook {:4.1}%  pruned {:4.1}%", label, bar, kb(t), pct_rust, pct_dropped);
    }
    println!();
    println!("owners by side and kind:");
    for r in sqlite::query(&db, "select side, kind, count(*) as n from owners group by 1, 2 order by 1, 2")? {
        println!("  {}:{} {}", text(&r, "side"), text(&r, "kind"), int(&r, "n"));
    }
    Ok(true)
}
