use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{Difference, Page, Rect};

const STYLE: &str = r#"
:root { color-scheme: light dark; font: 15px/1.45 system-ui, sans-serif; }
body { margin: 1.5rem auto; padding: 0 1rem; max-width: 120rem; }
h1, h2 { line-height: 1.15; }
table { border-collapse: collapse; width: 100%; }
td, th { text-align: left; vertical-align: top; padding: .3rem .6rem; }
tr { border-bottom: 1px solid GrayText; }
td { overflow-wrap: anywhere; }
thead th { background: Canvas; position: sticky; top: 0; z-index: 1; }
code { font-size: .9em; }
small { display: block; }
tr:target { outline: 2px solid Highlight; outline-offset: -2px; scroll-margin-top: 3rem; }
.pair { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: .75rem; }
.comparison { position: relative; }
.frame { display: block; width: 100%; aspect-ratio: var(--aspect); }
p.frame { box-sizing: border-box; margin: 0; padding: 1rem; border: 1px solid GrayText; }
.marks { position: absolute; inset: 0; pointer-events: none; }
.slot { position: relative; }
.mark { position: absolute; box-sizing: border-box; min-width: 2px; min-height: 2px;
        border: 1px solid #ff665b; box-shadow: 0 0 0 1px #111; }
.accepted .mark { border-color: #ffcd52; }
.in-range { visibility: hidden; }
.comparison:has(.marks:target) .marks:not(:target) { visibility: hidden; }
.marks:target { visibility: visible; }
.marks:target .mark { border: 3px solid #6afff2; }
.worst { font-variant-numeric: tabular-nums; }
"#;

pub(super) fn write(out: &Path, pages: &[Page]) -> Result<()> {
    for page in pages {
        let path = out.join(page_file(page));
        let mut file = output(&path)?;
        page_html(&mut file, page).with_context(|| format!("writing {}", path.display()))?;
        file.flush()?;
    }
    let path = out.join("index.html");
    let mut file = output(&path)?;
    summary_html(&mut file, pages).with_context(|| format!("writing {}", path.display()))?;
    file.flush()?;
    Ok(())
}

fn output(path: &Path) -> Result<BufWriter<File>> {
    Ok(BufWriter::new(
        File::create(path).with_context(|| format!("creating {}", path.display()))?,
    ))
}

fn start(out: &mut impl Write, title: &str) -> io::Result<()> {
    writeln!(
        out,
        "<!doctype html><html lang='en'><meta charset='utf-8'>\
         <meta name='viewport' content='width=device-width, initial-scale=1'>\
         <title>{}</title><style>{STYLE}</style><body><main>",
        escape(title),
    )?;
    writeln!(out, "<h1>{}</h1>", escape(title))
}

fn end(out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "</main></body></html>")
}

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn url(path: &Path) -> String {
    use std::fmt::Write as _;
    let mut escaped = String::new();
    for byte in path.to_string_lossy().bytes() {
        if std::path::is_separator(char::from(byte)) {
            escaped.push('/');
        } else if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            write!(escaped, "%{byte:02X}").expect("writing to a String");
        }
    }
    escaped
}

fn page_file(page: &Page) -> PathBuf {
    PathBuf::from(format!("{}-{}.html", page.id, page.theme))
}

fn sorted(page: &Page) -> Vec<&Difference> {
    let mut differences: Vec<_> = page.differences.iter().collect();
    differences.sort_by(|a, b| b.severity.total_cmp(&a.severity));
    differences
}

fn page_html(out: &mut impl Write, page: &Page) -> io::Result<()> {
    start(out, &format!("{} · {}", page.id, page.theme))?;
    let [width, height] = page.size;
    writeln!(
        out,
        "<p><a href='index.html'>All pages</a> · {width} × {height} pt</p>",
    )?;
    if !page.notes.is_empty() {
        writeln!(out, "<ul>")?;
        for note in &page.notes {
            writeln!(out, "<li>{}</li>", escape(note))?;
        }
        writeln!(out, "</ul>")?;
    }
    let differences = sorted(page);
    writeln!(
        out,
        "<div class='pair'><h2>Drawing</h2><h2>Studio</h2></div>\
         <div class='pair comparison' style='--aspect:{width}/{height}'>",
    )?;
    picture(out, "Drawing", page.drawing.as_deref())?;
    picture(out, "Studio capture", page.built.as_deref())?;
    for (index, diff) in differences.iter().enumerate() {
        let marks = rectangles(page, diff);
        if marks.iter().all(Option::is_none) {
            continue;
        }
        let class = if diff.severity <= 1.0 {
            "in-range"
        } else if diff.accepted.is_some() {
            "accepted"
        } else {
            ""
        };
        writeln!(
            out,
            "<div id='mark-{index}' class='pair marks {class}' aria-hidden='true'>",
        )?;
        for rect in marks {
            write!(out, "<div class='slot'>")?;
            if let Some([x, y, w, h]) = rect {
                write!(
                    out,
                    "<span class='mark' style='left:{x:.5}%;top:{y:.5}%;width:{w:.5}%;height:{h:.5}%'></span>",
                )?;
            }
            writeln!(out, "</div>")?;
        }
        writeln!(out, "</div>")?;
    }
    writeln!(out, "</div>")?;

    writeln!(out, "<h2>Measurements</h2>")?;
    if differences.is_empty() {
        writeln!(out, "<p>No measurements to show.</p>")?;
        return end(out);
    }
    if page.drawing.is_some() || page.built.is_some() {
        writeln!(
            out,
            "<p>Select a linked measurement to highlight its location. Red boxes exceed tolerance. Gold boxes have an accepted difference.</p>",
        )?;
    }
    writeln!(
        out,
        "<table><thead><tr><th>What</th><th>Drawn</th><th>Built</th><th>Difference</th>\
         </tr></thead><tbody>",
    )?;
    for (index, diff) in differences.iter().enumerate() {
        let what = escape(&diff.what);
        write!(out, "<tr id='difference-{index}'><th scope='row'>")?;
        if rectangles(page, diff).iter().any(Option::is_some) {
            write!(out, "<a href='#mark-{index}'>{what}</a>")?;
        } else {
            write!(out, "{what}")?;
        }
        write!(
            out,
            "</th><td>{}</td><td>{}</td><td>",
            escape(&diff.drawn),
            escape(&diff.built),
        )?;
        let delta = escape(&diff.delta);
        if diff.fails() {
            write!(out, "<strong>{delta}</strong>")?;
        } else {
            write!(out, "{delta}")?;
        }
        if let Some(reason) = &diff.accepted {
            write!(out, "<small>Accepted · {}</small>", escape(reason))?;
        }
        writeln!(out, "</td></tr>")?;
    }
    writeln!(out, "</tbody></table>")?;
    end(out)
}

fn picture(out: &mut impl Write, name: &str, path: Option<&Path>) -> io::Result<()> {
    match path {
        Some(path) => {
            let path = url(path);
            let name = escape(name);
            writeln!(
                out,
                "<a href='{path}'><img class='frame' src='{path}' alt='{name}'></a>",
            )
        }
        None => writeln!(out, "<p class='frame'>{name} unavailable.</p>"),
    }
}

fn rectangles(page: &Page, diff: &Difference) -> [Option<Rect>; 2] {
    [
        page.drawing.as_ref().and(diff.drawn_rect),
        page.built.as_ref().and(diff.built_rect),
    ]
    .map(|rect| rect.and_then(|rect| percentages(rect, page.size)))
}

/// Clip the box to the viewport before turning its bounds into CSS offsets.
fn percentages(rect: Rect, size: [u32; 2]) -> Option<Rect> {
    let [w, h] = size.map(f64::from);
    if w == 0.0 || h == 0.0 || !rect.iter().all(|v| v.is_finite()) {
        return None;
    }
    let [x, y, right, bottom] = rect;
    let (x, right) = (x.clamp(0.0, w), right.clamp(0.0, w));
    let (y, bottom) = (y.clamp(0.0, h), bottom.clamp(0.0, h));
    (right > x && bottom > y).then(|| {
        [
            100.0 * x / w,
            100.0 * y / h,
            100.0 * (right - x) / w,
            100.0 * (bottom - y) / h,
        ]
    })
}

struct Fault<'a> {
    page: &'a Page,
    difference: &'a Difference,
    index: usize,
}

type FaultKey<'a> = (&'a str, &'a str, &'a str, &'a str);

/// Each page contributes its worst instance of a metric. A list of 200 rows
/// has the same influence on the affected-page count as a list of 2 rows.
fn grouped_faults(pages: &[Page]) -> BTreeMap<FaultKey<'_>, BTreeMap<&str, Fault<'_>>> {
    let mut groups = BTreeMap::new();
    for page in pages {
        for (index, difference) in sorted(page).into_iter().enumerate() {
            if difference.fails() {
                let key = (
                    page.theme.as_str(),
                    difference.role.as_str(),
                    difference.key.as_str(),
                    difference.delta.as_str(),
                );
                groups
                    .entry(key)
                    .or_insert_with(BTreeMap::new)
                    .entry(page.id.as_str())
                    .or_insert(Fault {
                        page,
                        difference,
                        index,
                    });
            }
        }
    }
    groups
}

fn summary_html(out: &mut impl Write, pages: &[Page]) -> io::Result<()> {
    start(out, "Studio drawing match")?;
    let failures = |page: &Page| page.differences.iter().filter(|diff| diff.fails()).count();
    let accepted = |page: &Page| {
        page.differences
            .iter()
            .filter(|diff| diff.accepted.is_some())
            .count()
    };
    let failed_pages = pages.iter().filter(|page| failures(page) > 0).count();
    let geometry_only = pages.iter().filter(|page| page.geometry_only).count();
    let fault_count: usize = pages.iter().map(failures).sum();
    writeln!(
        out,
        "<p>{} page captures · {failed_pages} with differences over tolerance · {fault_count} open differences</p>",
        pages.len(),
    )?;
    if geometry_only > 0 {
        writeln!(
            out,
            "<p>{geometry_only} light captures had only a dark drawing for geometry and type.</p>"
        )?;
    }
    writeln!(
        out,
        "<p><a href='results.json'>Measurements as JSON</a></p><h2>Differences by role</h2>"
    )?;
    let mut groups: Vec<_> = grouped_faults(pages)
        .into_iter()
        .filter_map(|(key, group)| {
            let worst = group
                .values()
                .map(|fault| fault.difference.severity)
                .reduce(f64::max)?;
            Some((key, group, worst))
        })
        .collect();
    groups.sort_by(|a, b| {
        b.1.len()
            .cmp(&a.1.len())
            .then_with(|| b.2.total_cmp(&a.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    if groups.is_empty() {
        writeln!(out, "<p>No open differences.</p>")?;
    } else {
        writeln!(
            out,
            "<table><thead><tr><th>What</th><th>Theme</th><th>Affected pages</th>\
             <th>Worst difference</th></tr></thead><tbody>",
        )?;
        for ((theme, role, key, _), group, _) in groups {
            let worst = group
                .values()
                .max_by(|a, b| a.difference.severity.total_cmp(&b.difference.severity))
                .expect("a fault group contains at least one page");
            write!(
                out,
                "<tr><td>{} · <code>{}</code></td><td>{}</td><td>",
                escape(role),
                escape(key),
                escape(theme),
            )?;
            for (index, fault) in group.values().enumerate() {
                if index > 0 {
                    write!(out, ", ")?;
                }
                fault_link(out, fault, &fault.page.id)?;
            }
            write!(out, "</td><td class='worst'>")?;
            fault_link(out, worst, &worst.difference.delta)?;
            writeln!(out, "</td></tr>")?;
        }
        writeln!(out, "</tbody></table>")?;
    }

    writeln!(
        out,
        "<h2>Pages</h2><table><thead><tr><th>Page</th><th>Theme</th><th>Over tolerance</th>\
         <th>Accepted</th><th>Palette reference</th></tr></thead><tbody>",
    )?;
    for page in pages {
        let count = if page.differences.is_empty() {
            "No measurements".to_string()
        } else {
            failures(page).to_string()
        };
        writeln!(
            out,
            "<tr><td><a href='{}'>{}</a></td><td>{}</td><td>{count}</td><td>{}</td><td>{}</td></tr>",
            url(&page_file(page)),
            escape(&page.id),
            escape(&page.theme),
            accepted(page),
            if page.drawing.is_none() {
                "Unavailable"
            } else if page.geometry_only {
                "Dark drawing only"
            } else {
                "Same theme"
            },
        )?;
    }
    writeln!(out, "</tbody></table>")?;
    end(out)
}

fn fault_link(out: &mut impl Write, fault: &Fault<'_>, label: &str) -> io::Result<()> {
    write!(
        out,
        "<a href='{}#difference-{}' title='{}'>{}</a>",
        url(&page_file(fault.page)),
        fault.index,
        escape(&fault.difference.what),
        escape(label),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn difference(severity: f64, accepted: Option<&str>) -> Difference {
        Difference {
            key: "left inset".into(),
            role: "list row".into(),
            what: "Name <header>".into(),
            drawn: "8 pt".into(),
            built: "10 pt".into(),
            delta: "+2 pt".into(),
            severity,
            drawn_rect: Some([10.0, 10.0, 20.0, 20.0]),
            built_rect: Some([12.0, 10.0, 22.0, 20.0]),
            accepted: accepted.map(str::to_owned),
        }
    }

    fn page(id: &str, theme: &str, differences: Vec<Difference>) -> Page {
        Page {
            id: id.into(),
            theme: theme.into(),
            size: [100, 50],
            drawing: Some("two words/drawing #1.png".into()),
            built: Some("studio.png".into()),
            geometry_only: false,
            differences,
            notes: vec!["Read <details> & check".into()],
        }
    }

    #[test]
    fn studio_match_report_groups_once_per_page_and_keeps_the_worst_measurement() {
        let pages = [
            page(
                "home",
                "dark",
                vec![difference(2.0, None), difference(7.0, None)],
            ),
            page("tag", "dark", vec![difference(3.0, None)]),
            page("settings", "dark", vec![difference(9.0, Some("fixture"))]),
            page("tag", "light", vec![difference(4.0, None)]),
        ];
        let groups = grouped_faults(&pages);
        let dark = &groups[&("dark", "list row", "left inset", "+2 pt")];
        assert_eq!(dark.len(), 2);
        assert_eq!(dark["home"].difference.severity, 7.0);
        assert_eq!(dark["home"].index, 0);
        assert_eq!(
            groups[&("light", "list row", "left inset", "+2 pt")].len(),
            1
        );
    }

    #[test]
    fn studio_match_report_escapes_text_and_links_to_paired_boxes() {
        let page = page(
            "home",
            "dark",
            vec![
                difference(0.5, None),
                difference(3.0, Some("user's <reason>")),
            ],
        );
        let mut bytes = Vec::new();
        page_html(&mut bytes, &page).unwrap();
        let html = String::from_utf8(bytes).unwrap();
        assert!(html.contains("Read &lt;details&gt; &amp; check"));
        assert!(html.contains("two%20words/drawing%20%231.png"));
        assert!(html.contains("href='#mark-0'>Name &lt;header&gt;"));
        assert!(html.contains("id='mark-0' class='pair marks accepted'"));
        assert!(html.contains("user&#39;s &lt;reason&gt;"));
        assert!(html.contains("left:12.00000%;top:20.00000%"));
        assert_eq!(
            percentages([-5.0, 25.0, 25.0, 55.0], page.size),
            Some([0.0, 50.0, 25.0, 50.0])
        );
        assert_eq!(percentages([110.0, 25.0, 125.0, 55.0], page.size), None);
    }
}
