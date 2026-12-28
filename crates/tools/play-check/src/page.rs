//! The plain page of a run: how far each level got, what went wrong with
//! its place and picture, and each cutscene with its pictures.

use crate::{ChangeStatus, CheckResult, Group, LevelReport, RunReport, Status};

const STYLE: &str = "body{font:16px/1.5 system-ui,sans-serif;max-width:60rem;margin:2rem auto;padding:0 1rem;\
color:#1b1f23;background:#fff}h1{font-size:1.6rem}h2{margin-top:2.5rem;border-top:1px solid #d0d7de;padding-top:1rem}\
h3{margin-bottom:.3rem}img{width:19rem;max-width:100%;margin:.3rem .3rem 0 0}.failed{color:#b3261e}.passed{color:#1a7f37}\
.new{background:#fff1c2;padding:0 .4rem}small{color:#59636e}\
@media(prefers-color-scheme:dark){body{color:#e6edf3;background:#0d1117}.failed{color:#ff7b72}.passed{color:#56d364}\
.new{background:#5a4300}small{color:#9198a1}h2{border-color:#30363d}}";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The page, for a browser. Its pictures are beside it, by path.
pub fn page(report: &RunReport) -> String {
    let mut out = format!(
        "<!doctype html><html lang=\"en-GB\"><meta charset=\"utf-8\"><meta name=\"viewport\" \
         content=\"width=device-width\"><title>Play check</title><style>{STYLE}</style><h1>Play check</h1>"
    );
    if let Some(error) = &report.error {
        out.push_str(&format!("<p class=\"failed\">{}</p>", escape(error)));
    }
    for level in &report.levels {
        write_level(&mut out, level);
    }
    out.push_str("</html>\n");
    out
}

fn write_level(out: &mut String, level: &LevelReport) {
    out.push_str(&format!(
        "<h2>{} <small>{}</small></h2>",
        escape(&level.level.name),
        level.level.game.name()
    ));
    let ends = level.checks.iter().filter(|c| c.id == "campaign.end");
    for end in ends {
        let number = |key: &str| end.numbers.get(key).copied().unwrap_or(0.0);
        out.push_str(&format!(
            "<p class=\"{}\">{}</p><p>It reached {} of {} script triggers and the game saved {} times. \
             {} steps it found itself and {} came from where a script waits.</p>",
            class(end),
            escape(&end.message),
            number("triggers_reached"),
            number("triggers"),
            number("saves"),
            number("steps_by_itself"),
            number("steps_by_hint"),
        ));
    }
    let mended: Vec<_> =
        level.changes.iter().filter(|c| c.status == ChangeStatus::NewlyMended).map(|c| escape(&c.id)).collect();
    if !mended.is_empty() {
        out.push_str(&format!("<p class=\"passed\">Mended since the last run: {}.</p>", mended.join(", ")));
    }
    let scene = |c: &&CheckResult| c.id.starts_with("campaign.scene.");
    let wrong: Vec<_> = level
        .checks
        .iter()
        .filter(|c| c.status == Status::Failed && c.id != "campaign.end" && !scene(c))
        .collect();
    if !wrong.is_empty() {
        out.push_str("<h3>What went wrong</h3>");
        wrong.iter().for_each(|c| write_check(out, level, c));
    }
    let scenes: Vec<_> = level.checks.iter().filter(scene).collect();
    if !scenes.is_empty() {
        out.push_str("<h3>Cutscenes</h3>");
        scenes.iter().for_each(|c| write_check(out, level, c));
    } else if level.checks.iter().any(|c| c.group == Group::Campaign) {
        out.push_str("<p>No cutscene was seen.</p>");
    }
}

fn class(check: &CheckResult) -> &'static str {
    match check.status {
        Status::Passed => "passed",
        Status::Failed => "failed",
        Status::NotRun => "",
    }
}

fn write_check(out: &mut String, level: &LevelReport, check: &CheckResult) {
    let new = level.changes.iter().any(|c| c.id == check.id && c.status == ChangeStatus::NewlyBroken);
    out.push_str(&format!(
        "<p>{}<b class=\"{}\">{}</b><br>{}",
        if new { "<span class=\"new\">New</span> " } else { "" },
        class(check),
        escape(&check.id),
        escape(&check.message)
    ));
    let mut place = Vec::new();
    if let Some([x, y, z]) = check.position {
        place.push(format!("at {x:.1}, {y:.1}, {z:.1}"));
    }
    if let Some(tick) = check.tick {
        place.push(format!("tick {tick}"));
    }
    if !place.is_empty() {
        out.push_str(&format!("<br><small>{}</small>", place.join(", ")));
    }
    if check.id.starts_with("campaign.crash.") && !check.log.is_empty() {
        out.push_str(&format!("<br><small>{}</small>", escape(&check.log.join("\n")).replace('\n', "<br>")));
    }
    if !check.pictures.is_empty() {
        out.push_str("<br>");
    }
    for picture in &check.pictures {
        out.push_str(&format!("<img src=\"{}\" alt=\"{}\">", escape(picture), escape(&check.id)));
    }
    out.push_str("</p>");
}
