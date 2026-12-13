//! The reader of a custom map's lightmap bake output lines ([`parse_line`]),
//! which Studio's background bake reads (`studio::app::light_bake_auto`). A
//! retail map is never rebaked: the game draws the lightmaps it ships.

/// One line of a lightmap bake's output, read by [`parse_line`].
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// `lightmaps: booting the game to its files (...)`
    Booting,
    /// `lightmaps: <map> BSP N: baking at <tier>`
    Starting { bsp: u16 },
    /// `<map> BSP N: transport T s, fit F s, cached in ...`
    Transport { bsp: u16 },
    /// `<map> BSP N: preview T s, written; refining to standard`
    Preview { bsp: u16 },
    /// `lightmaps: <map> BSP N <tier>: <baked|kept> in S s, B bytes`
    Ended { bsp: u16, status: String },
    /// `lightmaps: <map> BSP N: no lightmap`
    NoLightmap { bsp: u16 },
    /// `lightmaps: progress P%[, about S s left]`, a paced bake's
    /// (`light_bake::pace::progress_line`).
    Progress { percent: u8, left_s: Option<u64> },
    /// `lightmaps: <map> BSP N: failed in S s: why`, or the verb's
    /// `error: why` (no BSP).
    Failed { bsp: Option<u16>, why: String },
    Other,
}

/// `" BSP N<rest>"` in `s`: N and the rest after it.
fn bsp_of(s: &str) -> Option<(u16, &str)> {
    let at = s.find(" BSP ")? + " BSP ".len();
    let tail = &s[at..];
    let digits = tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len());
    Some((tail[..digits].parse().ok()?, &tail[digits..]))
}

/// Reads one line of the bake's stdout or stderr.
pub fn parse_line(line: &str) -> Line {
    let line = line.trim_end();
    if let Some(why) = line.strip_prefix("error: ") {
        return Line::Failed { bsp: None, why: why.to_owned() };
    }
    if let Some(rest) = line.strip_prefix("lightmaps: ") {
        if rest.starts_with("booting the game") {
            return Line::Booting;
        }
        if let Some(p) = rest.strip_prefix("progress ") {
            let (pct, tail) = p.split_once('%').unwrap_or((p, ""));
            let Some(percent) = pct.parse::<u8>().ok().filter(|p| *p <= 100) else { return Line::Other };
            let left_s = tail
                .strip_prefix(", about ")
                .and_then(|t| t.strip_suffix(" s left"))
                .and_then(|t| t.parse().ok());
            return Line::Progress { percent, left_s };
        }
        let Some((bsp, r)) = bsp_of(rest) else { return Line::Other };
        if r.starts_with(": baking at ") {
            return Line::Starting { bsp };
        }
        if r == ": no lightmap" {
            return Line::NoLightmap { bsp };
        }
        if let Some(failed) = r.strip_prefix(": failed in ") {
            let why = failed.split_once(" s: ").map_or(failed, |(_, w)| w);
            return Line::Failed { bsp: Some(bsp), why: why.to_owned() };
        }
        // ` <tier>: <status> in <s> s, <bytes> bytes`
        if let Some((_, said)) = r.strip_prefix(' ').and_then(|e| e.split_once(": ")) {
            if let Some((status, _)) = said.split_once(" in ") {
                return Line::Ended { bsp, status: status.to_owned() };
            }
        }
        return Line::Other;
    }
    match bsp_of(line) {
        Some((bsp, r)) if r.starts_with(": transport ") && !r.starts_with(": transport phases") => Line::Transport { bsp },
        Some((bsp, r)) if r.starts_with(": preview ") => Line::Preview { bsp },
        _ => Line::Other,
    }
}
