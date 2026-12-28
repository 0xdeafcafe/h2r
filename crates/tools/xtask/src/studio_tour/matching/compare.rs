use std::collections::{BTreeMap, BTreeSet};

use super::{BoxPaint, Colour, Difference, Frame, Page, Rect, Structure, Text};

pub(super) const MISSING: f64 = 1_000_000.0;
const COLOUR_TOLERANCE: f64 = 4.0;

#[derive(Clone, Copy)]
struct Subject<'a> {
    role: &'a str,
    name: &'a str,
    drawn: Option<Rect>,
    built: Option<Rect>,
}

impl<'a> Subject<'a> {
    fn pair(role: &'a str, name: &'a str, drawn: Rect, built: Rect) -> Self {
        Self {
            role,
            name,
            drawn: Some(drawn),
            built: Some(built),
        }
    }

    fn result(
        self,
        key: &str,
        drawn: String,
        built: String,
        delta: String,
        severity: f64,
    ) -> Difference {
        Difference {
            key: key.into(),
            role: self.role.into(),
            what: format!("{} · {}", self.name, key.replace('-', " ")),
            drawn,
            built,
            delta,
            severity,
            drawn_rect: self.drawn,
            built_rect: self.built,
            accepted: None,
        }
    }

    fn number(self, key: &str, a: f64, b: f64, tolerance: f64, unit: &str) -> Difference {
        let delta = b - a;
        self.result(
            key,
            format!("{a:.2}{unit}"),
            format!("{b:.2}{unit}"),
            format!("{delta:+.2}{unit}"),
            delta.abs() / tolerance,
        )
    }

    fn colour(self, key: &str, a: Colour, b: Colour) -> Difference {
        let [r, g, blue, alpha] = std::array::from_fn(|i| i16::from(b[i]) - i16::from(a[i]));
        let max = [r, g, blue, alpha]
            .into_iter()
            .map(i16::abs)
            .max()
            .unwrap_or_default();
        let show = |[r, g, b, a]: Colour| format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
        self.result(
            key,
            show(a),
            show(b),
            format!("RGBA {r:+}, {g:+}, {blue:+}, {alpha:+}"),
            f64::from(max) / COLOUR_TOLERANCE,
        )
    }

    fn unavailable(self, key: &str, a: &str, b: &str, required: bool) -> Difference {
        self.result(
            key,
            a.into(),
            b.into(),
            "unmatched".into(),
            if required { MISSING } else { 0.0 },
        )
    }

    fn geometry(self, out: &mut Vec<Difference>, position: bool, width: bool) {
        let (Some(a), Some(b)) = (self.drawn, self.built) else {
            return;
        };
        if position {
            out.push(self.number("left", a[0], b[0], 1.0, " pt"));
            out.push(self.number("top", a[1], b[1], 1.0, " pt"));
        }
        if width {
            out.push(self.number("width", a[2] - a[0], b[2] - b[0], 1.0, " pt"));
        }
        out.push(self.number("height", a[3] - a[1], b[3] - b[1], 1.0, " pt"));
    }
}

/// A painted thing can only satisfy one drawing item. Process exact anchors
/// first and allocate the rest in order of geometric fit.
struct Pairs {
    links: Vec<Option<usize>>,
    used: Vec<bool>,
}

impl Pairs {
    fn new(a: usize, b: usize) -> Self {
        Self {
            links: vec![None; a],
            used: vec![false; b],
        }
    }

    fn assign(&mut self, score: impl Fn(usize, usize) -> Option<f64>) {
        let mut candidates = Vec::new();
        for (i, &linked) in self.links.iter().enumerate() {
            if linked.is_some() {
                continue;
            }
            for (j, &used) in self.used.iter().enumerate() {
                if !used && let Some(score) = score(i, j) {
                    candidates.push((score, i, j));
                }
            }
        }
        candidates.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        for (_, i, j) in candidates {
            if self.links[i].is_none() && !self.used[j] {
                self.links[i] = Some(j);
                self.used[j] = true;
            }
        }
    }
}

fn centre(rect: Rect) -> [f64; 2] {
    [(rect[0] + rect[2]) * 0.5, (rect[1] + rect[3]) * 0.5]
}

fn area(r: Rect) -> f64 {
    (r[2] - r[0]) * (r[3] - r[1])
}

fn contains(r: Rect, p: [f64; 2]) -> bool {
    p[0] >= r[0] && p[0] < r[2] && p[1] >= r[1] && p[1] < r[3]
}

fn distance(a: Rect, b: Rect) -> f64 {
    let point = (a[0] - b[0]).abs() + (a[1] - b[1]).abs();
    let span = ((a[2] - a[0]) - (b[2] - b[0])).abs() + ((a[3] - a[1]) - (b[3] - b[1])).abs();
    point + 0.25 * span
}

fn within(a: Rect, b: Rect, horizontal: f64, vertical: f64) -> bool {
    (a[0] - b[0]).abs() <= horizontal && (a[1] - b[1]).abs() <= vertical
}

fn words(text: &str) -> String {
    text.trim()
        .trim_end_matches(['▾', '▼', '…'])
        .trim_end_matches("...")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn meaningful(text: &str) -> bool {
    text.chars().any(|c| c.is_alphanumeric())
}

fn family(words: &str) -> String {
    let family = words
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches(['"', '\'']);
    match family.to_ascii_lowercase().as_str() {
        "sel" => "selawik".into(),
        "mono" => "jetbrains mono".into(),
        name => name.into(),
    }
}

fn style_role<'a>(text: &'a Text, frame: &'a Frame) -> &'a str {
    if !matches!(text.role.as_str(), "text" | "list-row" | "field") {
        return text.role.as_str();
    }
    let at = centre(text.rect);
    let structure = frame
        .structures
        .iter()
        .filter(|s| contains(s.rect, at))
        .min_by(|a, b| area(a.rect).total_cmp(&area(b.rect)));
    if let Some(s) = structure {
        match s.role.as_str() {
            "list-row" => {
                return if s
                    .label
                    .as_ref()
                    .is_some_and(|label| words(label) == words(&text.text))
                    || text.rect[0]
                        < s.rect[0] + s.metrics.get("name_inset").copied().unwrap_or(0.0) + 2.0
                {
                    "list-name"
                } else {
                    "list-note"
                };
            }
            "form-row" => {
                return if s
                    .label
                    .as_ref()
                    .is_some_and(|label| words(label) == words(&text.text))
                    || s.metrics
                        .get("label_width")
                        .is_some_and(|width| at[0] < s.rect[0] + width)
                {
                    "form-label"
                } else {
                    "form-value"
                };
            }
            _ => {}
        }
    }
    if text.role != "text" {
        return if text.role == "list-row" {
            "list-name"
        } else {
            text.role.as_str()
        };
    }
    frame
        .boxes
        .iter()
        .filter(|b| {
            matches!(
                b.role.as_str(),
                "field" | "band" | "heading" | "title" | "menu" | "button" | "status"
            ) && contains(b.rect, at)
        })
        .min_by(|a, b| area(a.rect).total_cmp(&area(b.rect)))
        .map_or("text", |b| b.role.as_str())
}

fn styled_role(role: &str) -> bool {
    matches!(
        role,
        "menu"
            | "menu-item"
            | "tab"
            | "title"
            | "heading"
            | "band"
            | "form-label"
            | "button"
            | "list-name"
            | "list-note"
            | "form-value"
            | "field"
            | "status"
    )
}

fn background(text: &Text, frame: &Frame) -> Option<Colour> {
    if let Some(background) = text.background.filter(|c| c[3] == 255) {
        return Some(background);
    }
    let at = centre(text.rect);
    // Compare measurable paint: a photograph or complex CSS background
    // can have different contrast behind each glyph.
    let b = frame
        .boxes
        .iter()
        .filter(|b| b.fill.is_some() && contains(b.rect, at))
        .min_by(|a, b| area(a.rect).total_cmp(&area(b.rect)))?;
    let start = b.fill?;
    let Some(end) = b.fill_end else {
        return (start[3] == 255 && b.gradient.is_none()).then_some(start);
    };
    if start[3] != 255 || end[3] != 255 {
        return None;
    }
    let axis = usize::from(b.gradient.as_deref() != Some("across"));
    let t = (at[axis] - b.rect[axis]) / (b.rect[axis + 2] - b.rect[axis]);
    Some(std::array::from_fn(|i| {
        (f64::from(start[i]) * (1.0 - t) + f64::from(end[i]) * t).round() as u8
    }))
}

fn contrast(ink: Colour, background: Colour) -> Option<f64> {
    if background[3] != 255 {
        return None;
    }
    let light = |colour: Colour| {
        let convert = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * convert(colour[0]) + 0.7152 * convert(colour[1]) + 0.0722 * convert(colour[2])
    };
    let alpha = f64::from(ink[3]) / 255.0;
    let visible = std::array::from_fn(|i| {
        (f64::from(ink[i]) * alpha + f64::from(background[i]) * (1.0 - alpha)).round() as u8
    });
    let (a, b) = (light(visible), light(background));
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

fn text_differences(out: &mut Vec<Difference>, drawn: &Frame, built: &Frame, colours: bool) {
    let roles = |frame: &Frame| {
        frame
            .text
            .iter()
            .map(|t| style_role(t, frame).to_owned())
            .collect::<Vec<_>>()
    };
    let (ar, br) = (roles(drawn), roles(built));
    let (a, b) = (&drawn.text, &built.text);
    let (aw, bw) = (
        a.iter().map(|t| words(&t.text)).collect::<Vec<_>>(),
        b.iter().map(|t| words(&t.text)).collect::<Vec<_>>(),
    );
    let mut pairs = Pairs::new(a.len(), b.len());
    pairs.assign(|i, j| {
        (meaningful(&aw[i]) && aw[i] == bw[j])
            .then(|| distance(a[i].rect, b[j].rect) + if ar[i] == br[j] { 0.0 } else { 80.0 })
    });
    pairs.assign(|i, j| {
        (ar[i] == br[j]
            && styled_role(&ar[i])
            && meaningful(&aw[i])
            && meaningful(&bw[j])
            && within(a[i].rect, b[j].rect, 180.0, 100.0))
        .then(|| distance(a[i].rect, b[j].rect))
    });

    for (i, left) in a.iter().enumerate() {
        let role = &ar[i];
        let name = format!("“{}”", left.text);
        let Some(j) = pairs.links[i] else {
            let subject = Subject {
                role,
                name: &name,
                drawn: Some(left.rect),
                built: None,
            };
            out.push(subject.unavailable("text-match", &left.text, "No match", false));
            continue;
        };
        let right = &b[j];
        let same_words = aw[i] == bw[j];
        let name = if same_words {
            name
        } else {
            format!("{name} / “{}”", right.text)
        };
        let subject = Subject::pair(role, &name, left.rect, right.rect);
        if same_words {
            subject.geometry(out, true, true);
        }
        out.push(subject.number("font-size", left.size, right.size, 1.0, " pt"));
        match (left.weight, right.weight) {
            (Some(a), Some(b)) => out.push(subject.number("font-weight", a, b, 1.0, "")),
            (a, b) => {
                let weight =
                    |w: Option<f64>| w.map_or_else(|| "Unavailable".into(), |w| format!("{w:.0}"));
                out.push(subject.unavailable("font-weight", &weight(a), &weight(b), false));
            }
        }
        let (left_family, right_family) = (family(&left.family), family(&right.family));
        if left_family.is_empty() || right_family.is_empty() {
            out.push(subject.unavailable("font-family", &left.family, &right.family, false));
        } else {
            let same_family = left_family == right_family;
            out.push(
                subject.result(
                    "font-family",
                    left.family.clone(),
                    right.family.clone(),
                    if same_family {
                        "same face"
                    } else {
                        "different face"
                    }
                    .into(),
                    if same_family { 0.0 } else { 2.0 },
                ),
            );
        }
        if colours {
            out.push(subject.colour("ink", left.ink, right.ink));
            let (left_bg, right_bg) = (background(left, drawn), background(right, built));
            if let (Some(a), Some(b)) = (left_bg, right_bg) {
                out.push(subject.colour("background", a, b));
                if let (Some(a), Some(b)) = (contrast(left.ink, a), contrast(right.ink, b)) {
                    // Ink and fill channels enforce the palette threshold.
                    // WCAG contrast is an extra diagnostic with no second gate.
                    let mut diff = subject.number("contrast", a, b, 0.1, ":1");
                    diff.severity = 0.0;
                    out.push(diff);
                }
            } else {
                out.push(subject.unavailable(
                    "background",
                    if left_bg.is_some() {
                        "Measured"
                    } else {
                        "Unavailable"
                    },
                    if right_bg.is_some() {
                        "Measured"
                    } else {
                        "Unavailable"
                    },
                    false,
                ));
            }
        }
    }
    for (j, right) in b.iter().enumerate().filter(|(j, _)| !pairs.used[*j]) {
        let subject = Subject {
            role: &br[j],
            name: &right.text,
            drawn: None,
            built: Some(right.rect),
        };
        out.push(subject.unavailable("text-match", "No match", &right.text, false));
    }
}

fn structure_differences(out: &mut Vec<Difference>, a: &[Structure], b: &[Structure]) {
    let mut pairs = Pairs::new(a.len(), b.len());
    pairs.assign(|i, j| {
        (a[i].role == b[j].role
            && a[i]
                .label
                .as_ref()
                .zip(b[j].label.as_ref())
                .is_some_and(|(a, b)| meaningful(a) && words(a) == words(b)))
        .then(|| distance(a[i].rect, b[j].rect))
    });
    pairs.assign(|i, j| {
        let (a, b) = (&a[i], &b[j]);
        (a.role == b.role && within(a.rect, b.rect, 200.0, 140.0)).then(|| {
            let bonus = if a
                .group
                .as_deref()
                .zip(b.group.as_deref())
                .is_some_and(|(a, b)| words(a) == words(b))
            {
                24.0
            } else {
                0.0
            };
            distance(a.rect, b.rect) - bonus
        })
    });
    let mut occurrences: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, left) in a.iter().enumerate() {
        let role = left.role.as_str();
        let occurrence = occurrences.entry(role).or_default();
        *occurrence += 1;
        let name = if let Some(label) = &left.label {
            format!("{role} #{} “{label}”", *occurrence)
        } else {
            format!("{role} #{}", *occurrence)
        };
        let Some(j) = pairs.links[i] else {
            let subject = Subject {
                role,
                name: &name,
                drawn: Some(left.rect),
                built: None,
            };
            let required = !b.iter().any(|right| right.role == role) || role == "band";
            out.push(subject.unavailable("structure-match", "Measured", "No match", required));
            continue;
        };
        let right = &b[j];
        let subject = Subject::pair(role, &name, left.rect, right.rect);
        let fixed = !matches!(role, "list-row" | "form-row");
        subject.geometry(out, fixed, fixed);
        let keys: BTreeSet<_> = left.metrics.keys().chain(right.metrics.keys()).collect();
        for key in keys {
            let key_name = key.replace('_', "-");
            match (left.metrics.get(key), right.metrics.get(key)) {
                (Some(&a), Some(&b)) => out.push(subject.number(&key_name, a, b, 1.0, " pt")),
                (Some(a), None) => out.push(subject.unavailable(
                    &key_name,
                    &format!("{a:.2} pt"),
                    "Unavailable",
                    false,
                )),
                (None, Some(b)) => out.push(subject.unavailable(
                    &key_name,
                    "Unavailable",
                    &format!("{b:.2} pt"),
                    false,
                )),
                (None, None) => unreachable!(),
            }
        }
    }
    for (j, right) in b.iter().enumerate().filter(|(j, _)| !pairs.used[*j]) {
        let subject = Subject {
            role: &right.role,
            name: right.label.as_deref().unwrap_or(&right.role),
            drawn: None,
            built: Some(right.rect),
        };
        out.push(subject.unavailable("structure-match", "No match", "Measured", false));
    }
}

fn box_differences(out: &mut Vec<Difference>, a: &[BoxPaint], b: &[BoxPaint], colours: bool) {
    let generic = |role: &str| matches!(role, "box" | "line");
    let mut pairs = Pairs::new(a.len(), b.len());
    pairs.assign(|i, j| {
        let (a, b) = (&a[i], &b[j]);
        (a.role == b.role && !generic(&a.role) && within(a.rect, b.rect, 200.0, 140.0))
            .then(|| distance(a.rect, b.rect))
    });
    pairs.assign(|i, j| {
        let (a, b) = (&a[i], &b[j]);
        let gap = distance(a.rect, b.rect);
        // Anonymous paint only has geometry to match on. Require a
        // close footprint, including the opposite corner, before pairing.
        ((generic(&a.role) || generic(&b.role))
            && gap <= 60.0
            && (a.rect[2] - b.rect[2]).abs() <= 48.0
            && (a.rect[3] - b.rect[3]).abs() <= 36.0)
            .then_some(gap)
    });
    let mut occurrences: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, left) in a.iter().enumerate() {
        let role = left.role.as_str();
        let count = occurrences.entry(role).or_default();
        *count += 1;
        let name = format!("{role} box #{}", *count);
        let Some(j) = pairs.links[i] else {
            let subject = Subject {
                role,
                name: &name,
                drawn: Some(left.rect),
                built: None,
            };
            out.push(subject.unavailable("box-match", "Measured CSS box", "No match", false));
            continue;
        };
        let right = &b[j];
        let subject = Subject::pair(role, &name, left.rect, right.rect);
        subject.geometry(out, true, true);
        if colours {
            let mut components = vec![
                ("fill", left.fill, right.fill),
                ("line", left.line, right.line),
            ];
            if left.fill_end.is_some() || right.fill_end.is_some() {
                components.push((
                    "fill-end",
                    left.fill_end.or(left.fill),
                    right.fill_end.or(right.fill),
                ));
            }
            for (key, a, b) in components {
                match (a, b) {
                    (Some(a), Some(b)) => out.push(subject.colour(key, a, b)),
                    (Some(a), None) => out.push(subject.colour(key, a, [0; 4])),
                    (None, Some(b)) => out.push(subject.colour(key, [0; 4], b)),
                    (None, None) => {}
                }
            }
            if left.gradient.is_some() && left.fill_end.is_none() {
                out.push(subject.unavailable(
                    "gradient",
                    left.gradient.as_deref().unwrap_or_default(),
                    right.gradient.as_deref().unwrap_or("Unavailable"),
                    false,
                ));
            }
        }
    }
    for (j, right) in b.iter().enumerate().filter(|(j, _)| !pairs.used[*j]) {
        let subject = Subject {
            role: &right.role,
            name: &format!("{} box #{}", right.role, j + 1),
            drawn: None,
            built: Some(right.rect),
        };
        out.push(subject.unavailable("box-match", "No match", "Measured Studio box", false));
    }
}

pub(super) fn compare(page: &mut Page, drawn: &Frame, built: &Frame, colours: bool) {
    text_differences(&mut page.differences, drawn, built, colours);
    structure_differences(&mut page.differences, &drawn.structures, &built.structures);
    box_differences(&mut page.differences, &drawn.boxes, &built.boxes, colours);
}

#[cfg(test)]
mod studio_match_compare {
    use serde_json::json;

    use super::*;

    fn frame(
        text: serde_json::Value,
        boxes: serde_json::Value,
        structures: serde_json::Value,
    ) -> Frame {
        serde_json::from_value(
            json!({"size":[640,480], "text":text, "boxes":boxes, "structures":structures}),
        )
        .unwrap()
    }

    #[test]
    fn studio_match_uses_words_before_position_and_checks_point_and_colour_boundaries() {
        let menu = |text, x, r| {
            json!({"text":text,"rect":[x,0,x+28,12],"family":"Sel","size":12,
                                      "weight":400,"ink":[r,20,20,255],"role":"menu"})
        };
        let drawn = frame(
            json!([menu("FILE", 0, 20), menu("EDIT", 36, 20)]),
            json!([]),
            json!([]),
        );
        let built = frame(
            json!([menu("edit", 37, 24), menu("file", 2, 25)]),
            json!([]),
            json!([]),
        );
        let mut diffs = Vec::new();
        text_differences(&mut diffs, &drawn, &built, true);
        let over: Vec<_> = diffs
            .iter()
            .filter(|d| d.fails())
            .map(|d| d.key.as_str())
            .collect();
        assert_eq!(over, ["left", "ink"]);
        assert!(
            diffs
                .iter()
                .any(|d| d.key == "left" && d.delta == "+1.00 pt" && !d.fails())
        );
        assert!(
            diffs
                .iter()
                .any(|d| d.key == "ink" && d.delta == "RGBA +4, +0, +0, +0" && !d.fails())
        );
    }

    #[test]
    fn studio_match_uses_typography_for_roles_with_different_words() {
        let run = |words, right| {
            json!({
                "role":"band","text":words,"rect":[4,4,right,16],
                "family":"Sel","size":12,"weight":400,"ink":[20,20,20,255]
            })
        };
        let a = frame(json!([run("Lake Temple", 110)]), json!([]), json!([]));
        let b = frame(json!([run("Regret", 55)]), json!([]), json!([]));
        let mut diffs = Vec::new();
        text_differences(&mut diffs, &a, &b, true);
        assert!(diffs.iter().any(|d| d.key == "font-size"));
        assert!(diffs.iter().all(|d| !d.fails()));
    }

    #[test]
    fn studio_match_compares_grid_measurements_when_row_contents_differ() {
        let row = |label, inset, y| {
            json!({"role":"list-row","label":label,"rect":[4,y,232,y+20],
                                          "metrics":{"arrow_inset":inset,"row_pitch":20}})
        };
        let a = frame(
            json!([]),
            json!([]),
            json!([row("Map A", 5, 120), row("Map B", 5, 140)]),
        );
        let b = frame(
            json!([]),
            json!([]),
            json!([row("Map C", 8, 120), row("Map D", 8, 140)]),
        );
        let mut diffs = Vec::new();
        structure_differences(&mut diffs, &a.structures, &b.structures);
        assert_eq!(diffs.iter().filter(|d| d.fails()).count(), 2);
        assert!(
            diffs
                .iter()
                .filter(|d| d.fails())
                .all(|d| d.key == "arrow-inset" && d.delta == "+3.00 pt")
        );
    }

    #[test]
    fn studio_match_reports_unpaired_controls_and_suppresses_colour_without_a_palette() {
        let b = |role, x, r| json!({"role":role,"rect":[x,10,x+60,30],"fill":[r,0,0,255]});
        let a = frame(
            json!([]),
            json!([b("field", 6, 40), b("button", 200, 30)]),
            json!([]),
        );
        let b = frame(json!([]), json!([b("field", 8, 80)]), json!([]));
        let mut diffs = Vec::new();
        box_differences(&mut diffs, &a.boxes, &b.boxes, false);
        assert!(
            diffs
                .iter()
                .any(|d| d.key == "box-match" && d.built == "No match")
        );
        assert!(!diffs.iter().any(|d| d.key == "fill"));
        assert!(diffs.iter().any(|d| d.key == "left" && d.fails()));
    }
}
