//! `check.run`: every content check over the open document, map and our
//! own content, in one list ([`super::Provider`], registered in
//! [`super::seams`]). docs/apps/studio/agent-api/agent-api.md, "Content checks".
//!
//! A check is a row of [`CHECKS`]: its area (`models`, `sounds`, `ui`,
//! `hud`, `markers`, `stage`, `shaders`), its name (the method that shows the same findings in detail)
//! and a function from the app and the optional `target` to
//! [`Finding`]s, or why it could not run. Adding a check is one row.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

/// How bad a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Worth a look, often by design.
    Note,
    /// Likely wrong.
    Warning,
    /// Wrong: the check's own tool fails on it.
    Error,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Severity::Note => "note",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// One finding of a content check.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The check's area: one of [`AREAS`].
    pub area: &'static str,
    /// What was found, dotted from the area (`sound.loud`,
    /// `ui.layout.unsafe`, `hud.kit.fit`).
    pub code: String,
    pub severity: Severity,
    pub message: String,
    /// What it is about: a tag, a clip id, `screen/state`, a HUD.
    pub target: String,
    /// The file in the checkout that holds it, when there is one.
    pub path: Option<String>,
}

impl Finding {
    pub fn json(&self) -> Value {
        let mut v = json!({
            "area": self.area,
            "code": self.code,
            "severity": self.severity.name(),
            "message": self.message,
            "target": self.target,
        });
        if let Some(p) = &self.path {
            v["path"] = json!(p);
        }
        v
    }
}

/// A check: its findings over the app (and `target`, when given), or why
/// it did not run.
pub type CheckFn = fn(&mut App, Option<&str>) -> Result<Vec<Finding>, String>;

/// One registered check.
pub struct ContentCheck {
    pub area: &'static str,
    /// The method whose findings these are, for the detail.
    pub name: &'static str,
    pub run: CheckFn,
}

/// The areas `what` may name, besides `all`.
pub const AREAS: [&str; 9] = ["models", "sounds", "ui", "hud", "markers", "stage", "shaders", "encounters", "creatures"];

/// Every content check, in the order they run. One row each.
pub const CHECKS: &[ContentCheck] = &[
    ContentCheck {
        area: "models",
        name: m::MODEL_CHECK,
        run: super::models::check,
    },
    ContentCheck {
        area: "sounds",
        name: m::SOUND_MEASURE,
        run: super::sound_measure::check,
    },
    ContentCheck {
        area: "ui",
        name: m::UI_CHECK,
        run: super::ui_check::check,
    },
    ContentCheck {
        area: "hud",
        name: m::HUD_CHECK,
        run: super::ui_check::hud_check,
    },
    ContentCheck {
        area: "hud",
        name: "hud.kit",
        run: super::ui_check::hud_kit_check,
    },
    ContentCheck {
        area: "markers",
        name: "markers.check",
        run: super::markers_check::check,
    },
    // Halo 1's nine shader groups: each draws with its family's look, and
    // the placeholder is a finding (docs/engine/native-render/h1-shaders.md).
    ContentCheck {
        area: "shaders",
        name: "shaders.check",
        run: super::h1_shaders::check,
    },
    // The open level's squads, zones and firing positions against its AI
    // pathfinding (docs/apps/studio/encounters.md, "Checks").
    ContentCheck {
        area: "encounters",
        name: m::ENCOUNTERS_CHECK,
        run: super::encounters::content_check,
    },
    // The open level's flocks: what keeps one from doing in the game what
    // it says (docs/apps/studio/creatures.md).
    ContentCheck {
        area: "creatures",
        name: m::CREATURE_LIST,
        run: super::creatures::content_check,
    },
    // The content stage: the last `stage.run`'s failed checks, or why the
    // stage is skipped (no disc, no image, no own game).
    ContentCheck {
        area: "stage",
        name: m::STAGE_RUN,
        run: super::stage_checks::check,
    },
];

/// The provider.
#[derive(Default)]
pub struct Checks;

const RUN: MethodDef = def(
    m::CHECK_RUN,
    "Run every registered content check (or one area's: models, sounds, ui, hud, markers, stage, shaders (every Halo 1 shader tag of the open map has its family's look; a group on the placeholder is a warning), encounters (encounters.check's findings: squads, spawns, zones, areas, firing positions and orders against the level's AI pathfinding), creatures (what keeps a flock of the open level from doing in the game what it says); or `geometry.seams`, the open level's seam findings, which `all` does not run: `target` is empty, `bsp:<n>` or `bsp:<n>/c<cluster>`) over the open map and document and our own content, in one list: each finding's area, code, severity (error, warning, note), message, target and file. `target` narrows each check to one thing (an object tag, a clip id or prefix, a snd! tag, a screen, a HUD). `asset` (an asset id) reads the Problems list again and answers only the rows about that asset, as the header's Check count and `problems.list {asset}` do (`what` and `target` are then not used). For a package item it refreshes package checks and open-script diagnostics. The stage source is the last stage.run's failed checks; with no disc, no h2 image or no own game it is skipped with why. A check that cannot run says why under `skipped`",
    r#"{"what?":"all|models|sounds|ui|hud|markers|stage|shaders|encounters|creatures|geometry.seams","target?":"string","asset?":"string"}"#,
    r#"{"findings":"[{area,code,severity,message,target,path?}]","counts":"{error,warning,note,total,by_area:{area:integer}}","ran":"[{area,check,findings}]","skipped":"[{area,check?,why}]"}"#,
    r#"{"what":"ui","target":"$SCREEN"}"#,
);

impl Provider for Checks {
    fn methods(&self) -> Vec<MethodDef> {
        vec![RUN]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::CHECK_RUN).then(|| run(app, &P(params), CHECKS))
    }
}

/// `check.run` over `checks`.
pub fn run(app: &mut App, p: &P, checks: &[ContentCheck]) -> Reply {
    let what = p.opt_str("what")?.unwrap_or("all");
    // The level's seams are not an area of `all`: they read every cluster.
    if what == "geometry.seams" || what == "geometry" {
        return super::inspect::seams_run(app, p.opt_str("target")?);
    }
    if what != "all" && !AREAS.contains(&what) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("what: all, {} (not {what:?})", AREAS.join(", ")),
        ));
    }
    if let Some(asset) = p.opt_str("asset")? {
        return of_asset(app, asset, checks);
    }
    let target = p.opt_str("target")?;
    let mut findings: Vec<Finding> = Vec::new();
    let mut ran = Vec::new();
    let mut skipped = Vec::new();
    for area in AREAS.iter().filter(|a| what == "all" || **a == what) {
        let of_area: Vec<&ContentCheck> = checks.iter().filter(|c| c.area == *area).collect();
        if of_area.is_empty() {
            skipped
                .push(json!({"area": area, "why": format!("no check is registered for {area}")}));
            continue;
        }
        for c in of_area {
            match (c.run)(app, target) {
                Ok(found) => {
                    ran.push(json!({"area": area, "check": c.name, "findings": found.len()}));
                    findings.extend(found);
                }
                Err(why) => skipped.push(json!({"area": area, "check": c.name, "why": why})),
            }
        }
    }
    // Worst first, then by area and target, as found within those.
    findings.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| {
                AREAS
                    .iter()
                    .position(|x| *x == a.area)
                    .cmp(&AREAS.iter().position(|x| *x == b.area))
            })
            .then_with(|| a.target.cmp(&b.target))
    });
    Ok(json!({
        "findings": findings.iter().map(Finding::json).collect::<Vec<_>>(),
        "counts": counts(&findings),
        "ran": ran,
        "skipped": skipped,
    }))
}

/// `check.run {asset}`: refresh the Problems list and return the rows
/// about `asset` ([`App::refresh_asset_problems`]).
fn of_asset(app: &mut App, asset: &str, checks: &[ContentCheck]) -> Reply {
    let problems = app
        .refresh_asset_problems(asset, None, checks)
        .map_err(|e| err(code::INVALID_PARAMS, e))?;
    let rows = &problems.rows;
    let n = |s: Severity| rows.iter().filter(|p| p.severity == s).count();
    let by_area: serde_json::Map<String, Value> = AREAS
        .iter()
        .map(|a| ((*a).to_owned(), json!(rows.iter().filter(|p| p.area == *a).count())))
        .collect();
    Ok(json!({
        "asset": asset,
        "findings": rows.iter().map(crate::app::problems::Problem::json).collect::<Vec<_>>(),
        "counts": {
            "error": n(Severity::Error),
            "warning": n(Severity::Warning),
            "note": n(Severity::Note),
            "total": rows.len(),
            "by_area": by_area,
        },
        "ran": problems.ran,
        "skipped": problems.skipped,
    }))
}

/// The findings counted by severity and area.
pub fn counts(findings: &[Finding]) -> Value {
    let n = |s: Severity| findings.iter().filter(|f| f.severity == s).count();
    let by_area: serde_json::Map<String, Value> = AREAS
        .iter()
        .map(|a| {
            (
                (*a).to_owned(),
                json!(findings.iter().filter(|f| f.area == *a).count()),
            )
        })
        .collect();
    json!({
        "error": n(Severity::Error),
        "warning": n(Severity::Warning),
        "note": n(Severity::Note),
        "total": findings.len(),
        "by_area": by_area,
    })
}

#[cfg(test)]
mod tests;
