//! A new screen of ours in the checkout's package: a floating menu, which
//! the game draws from its file alone (docs/apps/studio/benches.md, "2.
//! Screen"). The Flow view makes one for a button that needs somewhere to
//! go, and `ui.screen.new` with the actions it was given.

use std::path::{Path, PathBuf};

use ::content::package::{Kind, Manifest};

use crate::app::App;
use crate::app::screen_kit::ui_kit::data::{self, ScreenDoc};
use crate::app::screen_kit::ui_kit::screens::NAMES;
use crate::app::ui_screens::edit::ours::{UI_MANIFEST, file_of};

/// What an action of the menu does: opens a screen, or what Rust does by a
/// name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    Open(String),
    Act(String),
}

/// Why nothing was made: it may not be, or a file could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Not {
    Refused(String),
    Failed(String),
}

impl Not {
    pub fn words(self) -> String {
        match self {
            Self::Refused(why) | Self::Failed(why) => why,
        }
    }
}

pub struct Made {
    pub file: PathBuf,
    pub states: Vec<String>,
    /// The package did not list it before.
    pub listed: bool,
}

/// A YAML double-quoted scalar (JSON's string syntax is YAML's).
fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Writes `doc` in the checkout once it reads back as a screen, and shows it
/// in place of the built one.
pub fn write(checkout: &Path, doc: &ScreenDoc, install: bool) -> Result<PathBuf, Not> {
    let text = data::to_yaml(doc);
    ScreenDoc::parse(&doc.screen, &text, data::design()).map_err(|e| Not::Refused(e.to_string()))?;
    let file = file_of(checkout, &doc.screen);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Not::Failed(format!("{}: {e}", dir.display())))?;
    }
    std::fs::write(&file, text).map_err(|e| Not::Failed(format!("{}: {e}", file.display())))?;
    if install {
        data::reload(doc.clone()).map_err(|e| Not::Refused(e.to_string()))?;
    }
    Ok(file)
}

/// Makes the screen `name` with these actions and lists it in the package.
pub fn make(app: &mut App, name: &str, title: &str, actions: &[(String, Does)]) -> Result<Made, Not> {
    if !data::plain(name) {
        return Err(Not::Refused(format!("{name:?} can't be a screen's name: lower case, digits, '.', '-' and '_', starting with a letter")));
    }
    let checkout = app.ui_screens.edit.ours.package_checkout();
    let checkout = checkout.ok_or_else(|| Not::Refused("no checkout: the editor was not started inside a checkout with content/ui/package.toml".to_owned()))?;
    if NAMES.contains(&name) || app.ui_screens.made.iter().any(|n| n == name) || file_of(&checkout, name).is_file() {
        return Err(Not::Refused(format!("{name} is a screen already")));
    }
    let rows: String = actions
        .iter()
        .enumerate()
        .map(|(i, (text, does))| {
            let (key, to) = match does {
                Does::Open(to) => ("open", to),
                Does::Act(act) => ("act", act),
            };
            format!("    action.{i}:\n      text: {}\n      {key}: {}\n", quoted(text), quoted(to))
        })
        .collect();
    let text = format!(
        "screen: {name}\nkind: list\nlayout: moved\nbacking: none\nstates:\n  centre:\n    focus: 0\n    point: [0, 0]\nwidgets:\n  title:\n    component: title\n    text: {title}\n  legend:\n    component: legend\n    prompts: [[A, \"SELECT\"], [B, \"BACK\"]]\nfloating:\n  anchor: world\n  offset: [12, 0]\n  actions:\n{rows}",
        title = quoted(&title.to_uppercase()),
    );
    let doc = ScreenDoc::parse(name, &text, data::design()).map_err(|e| Not::Refused(e.to_string()))?;

    // The package lists the screen in its `screens` item.
    let path = checkout.join(UI_MANIFEST);
    let failed = |e: std::io::Error| Not::Failed(format!("{}: {e}", path.display()));
    let was = std::fs::read_to_string(&path).map_err(failed)?;
    let mut manifest = Manifest::from_toml(&was).map_err(|e| Not::Refused(e.to_string()))?;
    let input = format!("screens/{name}.yaml");
    let item = manifest.items.iter_mut().find(|i| i.kind == Kind::Screens);
    let item = item.ok_or_else(|| Not::Refused("the package has no `screens` item to list the screen in".to_owned()))?;
    let listed = !item.inputs.contains(&input);
    if listed {
        let at = item.inputs.partition_point(|i| *i < input);
        item.inputs.insert(at, input);
        manifest.validate().map_err(|e| Not::Refused(e.to_string()))?;
    }
    let now = manifest.to_toml_over(&was).map_err(|e| Not::Refused(e.to_string()))?;
    let file = write(&checkout, &doc, true)?;
    if listed {
        std::fs::write(&path, now).map_err(failed)?;
    }
    app.ui_screens.made.push(name.to_owned());
    Ok(Made { file, states: doc.states.keys().cloned().collect(), listed })
}
