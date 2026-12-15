//! `probe fp-sprint-pose MAP 'weapon substring' ANIM_NAME [FRAME ...]`:
//! per-frame rotations of one first-person jmad animation (codec 4 to 7
//! keyed streams), for the middle-finger gesture's pose
//! (docs/extensions/game/vr-head-look.md, "The middle finger").
//!
//! Prints, per left-hand finger bone, the rotation angle (degrees) at each
//! asked frame (all frames when none are given), and with FRAME the
//! quaternion x y z w. Layout: docs/formats/tags/animation.md. Read-only;
//! reads `disc/halo2.iso` or `H2_ISO`.

use anyhow::{Context, Result, anyhow, bail};

use super::h2map::{Iso, Map, h2_iso_path, u16_at, u32_at};

const USAGE: &str = "\
cargo xtask probe fp-sprint-pose MAP 'weapon substring' ANIM_NAME [FRAME ...]
  e.g. cargo xtask probe fp-sprint-pose ascension 'smg\\smg' first_person:dual:sprint:var0 0 10 20

Prints, per left-hand finger bone, the rotation angle (degrees) at each asked
frame (all frames when none are given), and with FRAME the quaternion x y z w.
Reads disc/halo2.iso or H2_ISO.
";

type Quat = [f64; 4];

fn normalized(q: Quat) -> Quat {
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    let n = if n == 0.0 { 1.0 } else { n };
    q.map(|x| x / n)
}

fn q_of(b: &[u8], o: usize) -> Result<Quat> {
    let mut q = [0.0f64; 4];
    for (k, slot) in q.iter_mut().enumerate() {
        *slot = u16_at(b, o + k * 2)? as i16 as f64;
    }
    Ok(normalized(q))
}

/// Indices below `n` whose bit is set in `flags`.
fn bits(flags: &[u8], n: usize) -> Vec<usize> {
    (0..n).filter(|i| flags.get(i / 8).is_some_and(|f| (f >> (i % 8)) & 1 == 1)).collect()
}

/// `b[a..e]` clamped to the slice.
fn clamp(b: &[u8], a: usize, e: usize) -> &[u8] {
    let e = e.min(b.len());
    let a = a.min(e);
    &b[a..e]
}

/// Rotation of the `rank`-th rotation channel of a keyed stream at `frame`.
fn keyed_rot(s: &[u8], rank: usize, frame: i64) -> Result<Quat> {
    let codec = *s.first().ok_or_else(|| anyhow!("empty animation stream"))?;
    let tw = if codec == 4 || codec == 6 { 1 } else { 2 };
    let times_at = u32_at(s, 0x14)? as usize;
    let vals_at = u32_at(s, 0x20)? as usize;
    let w = u32_at(s, 0x30 + rank * 4)?;
    let count = (w & 0xfff) as usize;
    let first = (w >> 12) as usize;

    let time = |k: usize| -> Result<i64> {
        let o = times_at + (first + k) * tw;
        if tw == 1 {
            s.get(o).map(|&x| x as i64).ok_or_else(|| anyhow!("key time at {o:#x} runs past the stream"))
        } else {
            Ok(u16_at(s, o)? as i64)
        }
    };

    let mut lo = 0;
    for k in 0..count {
        if time(k)? <= frame {
            lo = k;
        }
    }
    let a = q_of(s, vals_at + (first + lo) * 8)?;
    if lo + 1 >= count || time(lo)? >= frame {
        return Ok(a);
    }
    let mut b = q_of(s, vals_at + (first + lo + 1) * 8)?;
    let (t0, t1) = (time(lo)?, time(lo + 1)?);
    let f = (frame - t0) as f64 / (t1 - t0) as f64;
    let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    if dot < 0.0 {
        b = b.map(|x| -x);
    }
    let mut q = [0.0f64; 4];
    for k in 0..4 {
        q[k] = a[k] + (b[k] - a[k]) * f;
    }
    Ok(normalized(q))
}

fn angle(q: Quat) -> f64 {
    (2.0 * q[3].abs().min(1.0).acos()).to_degrees()
}

pub fn run(args: &[String]) -> Result<bool> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return Ok(true);
    }
    if args.len() < 3 {
        eprint!("{USAGE}");
        return Ok(false);
    }
    let (mp, filt, anim) = (args[0].as_str(), args[1].as_str(), args[2].as_str());
    let frames: Vec<i64> = args[3..]
        .iter()
        .map(|a| a.parse::<i64>().with_context(|| format!("frame {a} is not an integer")))
        .collect::<Result<_>>()?;

    let iso = Iso::open(&h2_iso_path())?;
    let m = Map::open(&iso, mp)?;
    let weap = m
        .find("weap", None)
        .into_iter()
        .find(|(n, _)| n.is_some_and(|n| n.contains(filt)))
        .map(|(_, t)| t.addr)
        .ok_or_else(|| anyhow!("no weapon tag of {mp} contains {filt:?}"))?;
    let first_graph = *m
        .block(weap, 0x2a8, 0x10)?
        .first()
        .ok_or_else(|| anyhow!("the weapon has no first-person block"))?;
    let jm = m
        .tag(m.u32(first_graph, 0xc)?)
        .ok_or_else(|| anyhow!("the weapon's first-person block names no animation graph"))?
        .addr;
    let mut names: Vec<Option<String>> = Vec::new();
    for n in m.block(jm, 0xc, 0x20)? {
        names.push(m.sid(m.u32(n, 0)?)?);
    }
    let res = m.block(jm, 0xac, 0x14)?;
    for a in m.block(jm, 0x2c, 0x6c)? {
        if m.sid(m.u32(a, 0)?)?.as_deref() != Some(anim) {
            continue;
        }
        let nc = m.v(a + 0x13, 1)?[0] as usize;
        let nframes = m.i16(a + 0x14)?;
        let ri = m.u32(a, 0x24)? as usize;
        let off = m.u32(a, 0x28)? as usize;
        let sf = m.v(a + 0x3c, 2)?;
        let (sfs, afs) = (sf[0] as usize, sf[1] as usize);
        let ssz = u16_at(&m.v(a + 0x42, 2)?, 0)? as usize;
        let asz = m.u32(a, 0x48)? as usize;
        let rec = *res.get(ri).ok_or_else(|| anyhow!("animation resource {ri} is out of range"))?;
        let rsz = m.u32(rec, 4)? as usize;
        let rptr = m.u32(rec, 8)?;
        let data = m.raw(rptr, rsz)?;
        let blob = clamp(&data, off, usize::MAX);
        let st = clamp(blob, ssz, ssz + asz);
        let fl = clamp(blob, ssz + asz, usize::MAX);
        let w2 = afs / 3;
        let rot_flags = clamp(fl, sfs, sfs + w2);
        let rot_nodes = bits(rot_flags, nc);
        let codec = st.first().copied().unwrap_or(0);
        if !(4..=7).contains(&codec) {
            bail!("codec {codec}");
        }
        let fingers: Vec<usize> = names
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                n.as_deref().is_some_and(|n| {
                    n.starts_with("l_") && (n.ends_with("_low") || n.ends_with("_mid") || n.ends_with("_tip"))
                })
            })
            .map(|(i, _)| i)
            .collect();
        let name_of = |i: usize| names[i].as_deref().unwrap_or("");
        println!("{anim}: {nframes} frames, {} rotation channels, codec {codec}", rot_nodes.len());
        let with_channel: Vec<String> =
            fingers.iter().filter(|i| rot_nodes.contains(i)).map(|&i| format!("'{}'", name_of(i))).collect();
        println!("l_ finger nodes with a channel: [{}]", with_channel.join(", "));
        let all: Vec<i64> = (0..nframes as i64).collect();
        let shown = if frames.is_empty() { &all } else { &frames };
        for &f in shown {
            let mut row: Vec<String> = Vec::new();
            for &i in &fingers {
                if let Some(rank) = rot_nodes.iter().position(|&n| n == i) {
                    let q = keyed_rot(st, rank, f)?;
                    row.push(format!("{} {:5.1}", &name_of(i)[2..], angle(q)));
                    if !frames.is_empty() {
                        let qs: Vec<String> = q.iter().map(|x| format!("{x:+.4}")).collect();
                        println!("  frame {f:2} {:<14} q {}", name_of(i), qs.join(" "));
                    }
                }
            }
            println!("frame {f:2}: {}", row.join(" | "));
        }
        return Ok(true);
    }
    eprintln!("no animation {anim}");
    Ok(false)
}
