//! The map as a picture of its own: an SVG of what is unfolded, with every
//! name and line, and none of the game's pictures.

use std::fmt::Write as _;

use shader_edit::canvas;

use super::sheet::Sheet;
use crate::ui::kit::graph::rect;
use crate::ui::kit::tokens as t;

/// Round the whole.
const EDGE: f32 = 32.0;

fn hex(c: [f32; 4]) -> String {
    let [r, g, b, _] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn plain(words: &str) -> String {
    words.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(super) fn svg(sheet: &Sheet, fit: impl Fn(&str) -> String) -> String {
    let nodes: Vec<_> = sheet
        .nodes
        .iter()
        .map(|n| {
            (n, {
                let mut n = n.node(None, false);
                n.picture = None;
                n
            })
        })
        .collect();
    let rects: Vec<_> = nodes.iter().map(|(_, n)| rect(n)).collect();
    let least = |i: usize| rects.iter().map(|r| r.at[i]).fold(f32::MAX, f32::min).min(1e6) - EDGE;
    let most = |i: usize| rects.iter().map(|r| r.at[i] + r.size[i]).fold(f32::MIN, f32::max).max(-1e6) + EDGE;
    let [x, y] = [least(0), least(1)];
    let [w, h] = if rects.is_empty() { [2.0 * EDGE; 2] } else { [most(0) - x, most(1) - y] };
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x} {y} {w} {h}\" width=\"{w}\" height=\"{h}\" font-family=\"sans-serif\" font-size=\"12\">\n<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"{}\"/>\n",
        hex(t::DOCUMENT)
    );
    for (n, _) in &nodes {
        for (row, p) in n.ports.iter().enumerate() {
            let Some(to) = p.to.and_then(|to| sheet.node(to)) else { continue };
            let [a, b, c, d] = canvas::wire(canvas::output(n.at, row, false), canvas::input(to.at, 0, false));
            let dash = if p.broken { " stroke-dasharray=\"7 5\"" } else { "" };
            let _ = writeln!(out, "<path d=\"M{} {}C{} {} {} {} {} {}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"{dash}/>", a[0], a[1], b[0], b[1], c[0], c[1], d[0], d[1], hex(p.ink));
        }
    }
    for ((n, _), r) in nodes.iter().zip(&rects) {
        let [x, y] = r.at;
        let _ = writeln!(out, "<rect x=\"{x}\" y=\"{y}\" width=\"{}\" height=\"{}\" fill=\"{}\" stroke=\"{}\"/>", r.size[0], r.size[1], hex(t::PANE), hex(if n.wrong.is_some() { t::ERROR } else { t::BUTTON_LINE }));
        let _ = writeln!(out, "<text x=\"{}\" y=\"{}\" fill=\"{}\" font-weight=\"bold\">{}</text>", x + 8.0, y + 16.0, hex(t::TEXT), plain(&n.name));
        for (row, p) in n.ports.iter().enumerate() {
            let [px, py] = canvas::output(n.at, row, false);
            let _ = writeln!(out, "<circle cx=\"{px}\" cy=\"{py}\" r=\"4\" fill=\"{}\" stroke=\"{}\"/>", hex(if p.to.is_some() { p.ink } else { t::DOCUMENT }), hex(p.ink));
            let _ = writeln!(out, "<text x=\"{}\" y=\"{}\" fill=\"{}\" text-anchor=\"end\">{}</text>", px - 10.0, py + 4.0, hex(t::LABEL), plain(&fit(&p.words)));
        }
    }
    out.push_str("</svg>\n");
    out
}
