//! `bench.compare` (docs/apps/studio/benches.md, slice B1): the Diff of a
//! bench's stage. Two pictures of one size, Studio's Draft and the Game's
//! capture, compared pixel by pixel as a whole and in each part the bench
//! names (a HUD widget's rectangle, a screen pane's), with a difference
//! picture written when `out` is given.
//!
//! A pixel differs when any colour channel is off by more than `noise`
//! (8 by default, the parity bar of `render.compare`); alpha is not read.
//! Where Draft and Game differ the game is right: the answer says where,
//! and does not say which is better.
use std::path::Path;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::stage_checks::Picture;
use super::{MethodDef, P, Reply, RpcError, def, err};

pub const COMPARE: MethodDef = def(
    m::BENCH_COMPARE,
    "The Diff of a bench's stage (docs/apps/studio/benches.md, B1): the Draft picture and the Game's capture, two PNGs of one size, compared pixel by pixel. A pixel differs when a colour channel is off by more than `noise` (default 8); alpha is not read. Answers the whole picture and each of `parts` (an `id` and a `rect` [x, y, width, height] in pixels, clipped to the picture): `differing` pixels, their `share`, the `max_channel` and `mean` difference, and `differs`. With `out`, writes the difference picture (red where the pictures differ, the Draft dimmed elsewhere) and answers its path. A size mismatch is INVALID_PARAMS naming both sizes",
    r#"{"draft":"string (PNG path)","game":"string (PNG path)","out?":"string (PNG path)","noise?":"integer (0 to 255)","parts?":"[{id:string, rect:[x,y,width,height]}]"}"#,
    r#"{"size":"[width,height]","noise":"integer","differing":"integer","share":"number","max_channel":"integer","mean":"number","differs":"boolean","parts":"[{id,rect,differing,share,max_channel,mean,differs}]","out":"string|null"}"#,
    r#"{"draft":"$OUT/draft.png","game":"$OUT/game.png","out":"$OUT/diff.png","parts":[{"id":"left","rect":[0,0,4,4]},{"id":"right","rect":[4,0,4,4]}]}"#,
);

/// The default `noise`.
pub const NOISE: u8 = 8;

/// A part of the picture the bench names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    /// `[x, y, width, height]`.
    pub rect: [u32; 4],
}

/// The counts over some pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Tally {
    pixels: u64,
    differing: u64,
    max_channel: u8,
    sum: u64,
}

impl Tally {
    fn add(&mut self, d: [u8; 3], noise: u8) {
        let worst = d.into_iter().max().unwrap_or(0);
        self.pixels += 1;
        self.differing += u64::from(worst > noise);
        self.max_channel = self.max_channel.max(worst);
        self.sum += d.into_iter().map(u64::from).sum::<u64>();
    }

    fn json(self) -> Value {
        let share = if self.pixels == 0 { 0.0 } else { self.differing as f64 / self.pixels as f64 };
        let mean = if self.pixels == 0 { 0.0 } else { self.sum as f64 / (3 * self.pixels) as f64 };
        json!({
            "differing": self.differing,
            "share": share,
            "max_channel": self.max_channel,
            "mean": mean,
            "differs": self.differing > 0,
        })
    }
}

/// The channel differences of pixel `(x, y)`.
fn delta(a: &Picture, b: &Picture, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * a.w + x) * 4) as usize;
    [0, 1, 2].map(|c| a.rgba[i + c].abs_diff(b.rgba[i + c]))
}

/// Compares `draft` with `game`: the answer and the difference picture.
pub fn compare(
    draft: &Picture,
    game: &Picture,
    parts: &[Part],
    noise: u8,
) -> Result<(Value, Picture), String> {
    if (draft.w, draft.h) != (game.w, game.h) {
        return Err(format!(
            "the pictures are not one size: draft {}x{}, game {}x{}",
            draft.w, draft.h, game.w, game.h
        ));
    }
    let (w, h) = (draft.w, draft.h);
    let mut whole = Tally::default();
    let mut diff = Picture::filled(w, h, [0, 0, 0, 255]);
    for y in 0..h {
        for x in 0..w {
            let d = delta(draft, game, x, y);
            whole.add(d, noise);
            let i = ((y * w + x) * 4) as usize;
            let worst = d.into_iter().max().unwrap_or(0);
            let px = if worst > noise {
                [128 + worst / 2, 0, 0, 255]
            } else {
                [draft.rgba[i] / 4, draft.rgba[i + 1] / 4, draft.rgba[i + 2] / 4, 255]
            };
            diff.rgba[i..i + 4].copy_from_slice(&px);
        }
    }
    let mut out_parts = Vec::new();
    for part in parts {
        let [px, py, pw, ph] = part.rect;
        let (x1, y1) = (px.saturating_add(pw).min(w), py.saturating_add(ph).min(h));
        if px >= x1 || py >= y1 {
            return Err(format!(
                "part {:?}: the rectangle {:?} has no pixel inside the {w}x{h} picture",
                part.id, part.rect
            ));
        }
        let mut t = Tally::default();
        for y in py..y1 {
            for x in px..x1 {
                t.add(delta(draft, game, x, y), noise);
            }
        }
        let mut row = t.json();
        row["id"] = json!(part.id);
        row["rect"] = json!([px, py, x1 - px, y1 - py]);
        out_parts.push(row);
    }
    let mut answer = whole.json();
    answer["size"] = json!([w, h]);
    answer["noise"] = json!(noise);
    answer["parts"] = json!(out_parts);
    answer["out"] = Value::Null;
    Ok((answer, diff))
}

/// The parts a call names.
fn parts_of(p: &P) -> Result<Vec<Part>, RpcError> {
    let Some(list) = p.get("parts").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let bad = |why: String| err(code::INVALID_PARAMS, format!("parts: {why}"));
    let list = list.as_array().ok_or_else(|| bad("expected a list of {id, rect}".into()))?;
    let mut out = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let id = v["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| bad(format!("[{i}] has no id")))?;
        let rect = v["rect"]
            .as_array()
            .filter(|r| r.len() == 4)
            .and_then(|r| {
                let n: Vec<u32> = r.iter().filter_map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok())).collect();
                <[u32; 4]>::try_from(n).ok()
            })
            .ok_or_else(|| bad(format!("{id:?}: rect is [x, y, width, height], whole pixels")))?;
        out.push(Part { id: id.to_owned(), rect });
    }
    Ok(out)
}

/// `bench.compare`.
pub fn call(p: &P) -> Reply {
    let read = |key: &str| -> Result<Picture, RpcError> {
        let path = p.str(key)?;
        Picture::read(Path::new(path)).map_err(|e| err(code::INVALID_PARAMS, format!("{key}: {e}")))
    };
    let (draft, game) = (read("draft")?, read("game")?);
    let noise = match p.opt_u64("noise")? {
        None => NOISE,
        Some(n) => u8::try_from(n).map_err(|_| err(code::INVALID_PARAMS, "noise: 0 to 255"))?,
    };
    let parts = parts_of(p)?;
    let (mut answer, diff) = compare(&draft, &game, &parts, noise).map_err(|e| err(code::INVALID_PARAMS, e))?;
    if let Some(out) = p.opt_str("out")? {
        diff.write(Path::new(out)).map_err(|e| err(code::FAILED, format!("out: {e}")))?;
        answer["out"] = json!(out);
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8x4: the left half grey 100 in both, the right half 100 in the draft
    /// and 150 in the game, but for one right-hand pixel 4 off (inside the
    /// noise).
    fn pair() -> (Picture, Picture) {
        let draft = Picture::filled(8, 4, [100, 100, 100, 255]);
        let mut game = draft.clone();
        game.paint(4, 0, 8, 4, [150, 100, 100, 255]);
        game.paint(7, 3, 8, 4, [104, 100, 100, 255]);
        (draft, game)
    }

    fn parts() -> Vec<Part> {
        vec![
            Part { id: "left".into(), rect: [0, 0, 4, 4] },
            Part { id: "right".into(), rect: [4, 0, 4, 4] },
            Part { id: "corner".into(), rect: [7, 3, 40, 40] },
        ]
    }

    #[test]
    fn two_known_pictures_give_the_known_diff_by_part() {
        let (draft, game) = pair();
        let (a, diff) = compare(&draft, &game, &parts(), NOISE).unwrap();
        assert_eq!(a["size"], json!([8, 4]));
        // 15 of the right half's 16 pixels are 50 off in red; one is 4 off.
        assert_eq!((a["differing"].clone(), a["max_channel"].clone(), a["differs"].clone()), (json!(15), json!(50), json!(true)));
        assert_eq!(a["share"], json!(15.0 / 32.0));
        let by = |id: &str| a["parts"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
        assert_eq!((by("left")["differing"].clone(), by("left")["differs"].clone()), (json!(0), json!(false)));
        assert_eq!((by("right")["differing"].clone(), by("right")["max_channel"].clone()), (json!(15), json!(50)));
        assert_eq!(by("right")["share"], json!(15.0 / 16.0));
        // A rectangle past the edge is clipped; the pixel in it is inside the noise.
        assert_eq!((by("corner")["rect"].clone(), by("corner")["differing"].clone()), (json!([7, 3, 1, 1]), json!(0)));
        assert_eq!(by("corner")["max_channel"], json!(4));
        // The mean of the right half: 15 pixels off by 50 in one channel, one by 4.
        let mean = by("right")["mean"].as_f64().unwrap();
        assert!((mean - (15.0 * 50.0 + 4.0) / (3.0 * 16.0)).abs() < 1e-9, "{mean}");

        // The difference picture: red where they differ, the draft dimmed elsewhere.
        assert_eq!(&diff.rgba[0..4], &[25, 25, 25, 255]);
        let at = 4 * 4;
        assert_eq!(&diff.rgba[at..at + 4], &[128 + 25, 0, 0, 255]);
    }

    #[test]
    fn noise_moves_what_counts_and_a_size_or_a_rectangle_is_refused() {
        let (draft, game) = pair();
        let (a, _) = compare(&draft, &game, &[], 60).unwrap();
        assert_eq!((a["differing"].clone(), a["differs"].clone(), a["parts"].clone()), (json!(0), json!(false), json!([])));
        let (a, _) = compare(&draft, &game, &[], 3).unwrap();
        assert_eq!(a["differing"], json!(16));

        let small = Picture::filled(4, 4, [0; 4]);
        assert!(compare(&draft, &small, &[], NOISE).unwrap_err().contains("draft 8x4, game 4x4"));
        let off = [Part { id: "off".into(), rect: [8, 0, 2, 2] }];
        assert!(compare(&draft, &game, &off, NOISE).unwrap_err().contains("\"off\""));
    }

    #[test]
    fn the_method_reads_two_files_names_its_params_and_writes_the_picture() {
        let dir = std::env::temp_dir().join(format!("h2e-bench-compare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (draft, game) = pair();
        draft.write(&dir.join("draft.png")).unwrap();
        game.write(&dir.join("game.png")).unwrap();
        let s = |f: &str| dir.join(f).display().to_string();
        let params = json!({
            "draft": s("draft.png"), "game": s("game.png"), "out": s("diff.png"),
            "parts": [{"id": "left", "rect": [0, 0, 4, 4]}, {"id": "right", "rect": [4, 0, 4, 4]}],
        });
        let a = call(&P(&params)).unwrap();
        assert_eq!(a["differing"], json!(15));
        assert_eq!(a["out"], json!(s("diff.png")));
        assert_eq!(Picture::read(&dir.join("diff.png")).unwrap().w, 8);

        for bad in [
            json!({"draft": s("draft.png")}),
            json!({"draft": s("draft.png"), "game": s("none.png")}),
            json!({"draft": s("draft.png"), "game": s("game.png"), "noise": 300}),
            json!({"draft": s("draft.png"), "game": s("game.png"), "parts": [{"id": "x", "rect": [0, 0, 4]}]}),
            json!({"draft": s("draft.png"), "game": s("game.png"), "parts": [{"rect": [0, 0, 4, 4]}]}),
        ] {
            assert_eq!(call(&P(&bad)).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
