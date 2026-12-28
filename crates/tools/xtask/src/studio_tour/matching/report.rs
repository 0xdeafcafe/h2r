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
.comparison { max-width: 90rem; }
.comparison.unpaired { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 1rem; }
@media (max-width: 48rem) { .comparison.unpaired { grid-template-columns: 1fr; } }
.geometry { position: relative; }
.geometry .frame { filter: grayscale(1) brightness(.65); }
.frame { display: block; width: 100%; aspect-ratio: var(--aspect); object-fit: contain; object-position: top left; }
p.frame { box-sizing: border-box; margin: 0; padding: 1rem; border: 1px solid GrayText; }
.outlines, .measurement { position: absolute; inset: 0; pointer-events: none; }
.outline { position: absolute; box-sizing: border-box; min-width: 1px; min-height: 1px;
           border: 1px solid; }
.drawn { color: #6afff2; }
.built { color: #ffcd52; }
.outlines { opacity: .6; }
.measurement { visibility: hidden; }
.measurement:target { visibility: visible; }
.measurement:target .outline { border-width: 2px; box-shadow: 0 0 0 1px #111; }
.geometry:has(.measurement:target) .outlines { opacity: .25; }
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
    write!(
        out,
        "<p><a href='index.html'>All pages</a> · {width} × {height} pt",
    )?;
    if let Some(ms) = page.took_ms {
        write!(out, " · {:.1} s", ms as f64 / 1000.0)?;
    }
    writeln!(out, "</p>")?;
    if !page.not_comparable.is_empty() {
        writeln!(out, "<h2>NOT COMPARABLE</h2><ul>")?;
        for reason in &page.not_comparable {
            writeln!(out, "<li>{}</li>", escape(reason))?;
        }
        writeln!(out, "</ul>")?;
    }
    if !page.notes.is_empty() {
        writeln!(out, "<ul>")?;
        for note in &page.notes {
            writeln!(out, "<li>{}</li>", escape(note))?;
        }
        writeln!(out, "</ul>")?;
    }
    let differences = sorted(page);
    comparison(out, page, &differences)?;
    if !page.not_comparable.is_empty() {
        return end(out);
    }

    writeln!(out, "<h2>Measurements</h2>")?;
    if differences.is_empty() {
        writeln!(out, "<p>No measurements to show.</p>")?;
        return end(out);
    }
    if page.built.is_some() {
        writeln!(
            out,
            "<p>Select a measurement to highlight its drawing and Studio bounds on the overlay.</p>",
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
        if page.built.is_some() && rectangles(page, diff).iter().any(Option::is_some) {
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

fn comparison(out: &mut impl Write, page: &Page, differences: &[&Difference]) -> io::Result<()> {
    let [width, height] = page.size;
    let unpaired = !page.not_comparable.is_empty();
    let class = if unpaired {
        "comparison unpaired"
    } else {
        "comparison"
    };
    writeln!(
        out,
        "<div class='{class}' style='--aspect:{width}/{height}'>"
    )?;
    writeln!(out, "<div><h2>Drawing</h2>")?;
    picture(out, "Drawing", page.drawing.as_deref())?;
    writeln!(out, "</div><div><h2>Studio</h2>")?;
    picture(out, "Studio capture", page.built.as_deref())?;
    writeln!(out, "</div>")?;

    if !unpaired && page.built.is_some() {
        writeln!(
            out,
            "<h2>Geometry overlay</h2><p>Cyan outlines show the drawing's text and boxes. Gold outlines show shifted Studio bounds.</p>\
             <div class='geometry'>",
        )?;
        picture(
            out,
            "Studio capture with geometry outlines",
            page.built.as_deref(),
        )?;
        writeln!(out, "<div class='outlines' aria-hidden='true'>")?;
        for rect in page
            .drawing_outline
            .iter()
            .filter_map(|&rect| percentages(rect, page.size))
        {
            outline(out, "drawn", rect)?;
        }
        let mut shifted: Vec<_> = differences
            .iter()
            .filter_map(|diff| {
                let [drawn, built] = rectangles(page, diff);
                (diff.severity > 1.0 && drawn != built)
                    .then_some(built)
                    .flatten()
            })
            .collect();
        shifted.sort_unstable_by(|a, b| {
            a.iter()
                .zip(b)
                .map(|(a, b)| a.total_cmp(b))
                .find(|ordering| ordering.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        shifted.dedup();
        for rect in shifted {
            outline(out, "built", rect)?;
        }
        writeln!(out, "</div>")?;
        for (index, diff) in differences.iter().enumerate() {
            let marks = rectangles(page, diff);
            if marks.iter().all(Option::is_none) {
                continue;
            }
            writeln!(
                out,
                "<div id='mark-{index}' class='measurement' aria-hidden='true'>"
            )?;
            for (class, rect) in ["drawn", "built"].into_iter().zip(marks) {
                if let Some(rect) = rect {
                    outline(out, class, rect)?;
                }
            }
            writeln!(out, "</div>")?;
        }
        writeln!(out, "</div>")?;
    }
    writeln!(out, "</div>")
}

fn outline(out: &mut impl Write, class: &str, [x, y, w, h]: Rect) -> io::Result<()> {
    writeln!(
        out,
        "<span class='outline {class}' style='left:{x:.5}%;top:{y:.5}%;width:{w:.5}%;height:{h:.5}%'></span>",
    )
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
    for page in pages.iter().filter(|page| page.not_comparable.is_empty()) {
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
    let comparable = pages.iter().filter(|page| page.not_comparable.is_empty());
    let not_comparable = pages.len() - comparable.clone().count();
    let failed_pages = comparable.clone().filter(|page| failures(page) > 0).count();
    let fault_count: usize = comparable.map(failures).sum();
    writeln!(
        out,
        "<p>{} drawings · {not_comparable} not comparable · {failed_pages} with differences over tolerance · {fault_count} open differences</p>",
        pages.len(),
    )?;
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
         <th>Accepted</th></tr></thead><tbody>",
    )?;
    for page in pages {
        if !page.not_comparable.is_empty() {
            writeln!(
                out,
                "<tr><td><a href='{}'>{}</a></td><td>{}</td><td colspan='2'><strong>NOT COMPARABLE</strong></td></tr>",
                url(&page_file(page)),
                escape(&page.id),
                escape(&page.theme),
            )?;
            continue;
        }
        let count = if page.differences.is_empty() {
            "No measurements".to_string()
        } else {
            failures(page).to_string()
        };
        writeln!(
            out,
            "<tr><td><a href='{}'>{}</a></td><td>{}</td><td>{count}</td><td>{}</td></tr>",
            url(&page_file(page)),
            escape(&page.id),
            escape(&page.theme),
            accepted(page),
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
            took_ms: Some(1423),
            differences,
            notes: vec!["Read <details> & check".into()],
            not_comparable: Vec::new(),
            drawing_outline: vec![[10.0, 10.0, 20.0, 20.0]],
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
    fn studio_match_report_stacks_pictures_and_links_to_geometry() {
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
        assert!(html.contains("id='mark-0' class='measurement'"));
        assert!(html.contains("user&#39;s &lt;reason&gt;"));
        assert!(html.contains("class='outline drawn' style='left:10.00000%;top:20.00000%"));
        assert!(html.contains("class='outline built' style='left:12.00000%;top:20.00000%"));
        let drawing = html.find("<h2>Drawing</h2>").unwrap();
        let studio = html.find("<h2>Studio</h2>").unwrap();
        let overlay = html.find("<h2>Geometry overlay</h2>").unwrap();
        assert!(drawing < studio && studio < overlay);
        assert_eq!(
            percentages([-5.0, 25.0, 25.0, 55.0], page.size),
            Some([0.0, 50.0, 25.0, 50.0])
        );
        assert_eq!(percentages([110.0, 25.0, 125.0, 55.0], page.size), None);
    }

    #[test]
    fn studio_match_report_shows_incomparable_pictures_without_measurements() {
        let mut page = page("world-select", "dark", vec![difference(9.0, None)]);
        page.not_comparable.push("Missing band <Properties>".into());
        let mut bytes = Vec::new();
        page_html(&mut bytes, &page).unwrap();
        let html = String::from_utf8(bytes).unwrap();
        assert!(html.contains("NOT COMPARABLE"));
        assert!(html.contains("Missing band &lt;Properties&gt;"));
        assert!(html.contains("1.4 s"));
        assert!(html.contains("class='comparison unpaired'"));
        assert!(html.find("Missing band").unwrap() < html.find("<img").unwrap());
        assert!(html.contains("src='two%20words/drawing%20%231.png'"));
        assert!(html.contains("src='studio.png'"));
        assert!(!html.contains("Geometry overlay"));
        assert!(!html.contains("<h2>Measurements</h2>"));
        assert!(!html.contains("<table"));
        assert!(grouped_faults(&[page]).is_empty());
    }

    #[test]
    fn studio_match_report_shows_the_available_picture_when_replay_fails() {
        let mut page = page("world-select", "dark", Vec::new());
        page.not_comparable.push("Studio call timed out".into());
        page.built = None;
        let mut bytes = Vec::new();
        page_html(&mut bytes, &page).unwrap();
        let html = String::from_utf8(bytes).unwrap();
        assert!(html.contains("src='two%20words/drawing%20%231.png'"));
        assert!(html.contains("Studio capture unavailable."));
        assert_eq!(html.matches("<img").count(), 1);
    }
}
