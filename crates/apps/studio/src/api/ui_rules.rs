//! The Screen bench's methods (docs/apps/studio/benches.md, "2. Screen",
//! slices U2, U3 and U6), registered in [`super::seams`]: `ui.screen.new`
//! (a screen of ours in the package), `ui.flow` (what a screen opens and
//! what opens it), `ui.rule.check` (the owner's three rules over our
//! screens and their art) and `ui.rule.fix` (a rule's fix in the doc).
//!
//! The rules are the owner's: a choice opens a picker dialog, never cycles
//! its value with arrows (`ui.rule.arrows`); an icon is a flat white
//! silhouette on alpha (`ui.rule.icon`); copy has no doubled or missing
//! space (`ui.rule.copy`). A screen is a file of the package
//! (`content/ui/screens/<name>.yaml`), so every write here is a file of the
//! checkout and never a `wgit` patch.
//!
//! The checks are pure functions over a [`ScreenDoc`] or a picture
//! ([`arrows`], [`copy`], [`icon`]), so tests run them on invented docs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use boot::ui_kit::data::{self, ScreenDoc};
use content::package::{Kind, Manifest};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::stage_checks::Picture;
use super::{MethodDef, P, Provider, Reply, RpcError, def, err};
use crate::App;
use crate::app::ui_screens::edit::ours::{SCREENS_DIR, UI_MANIFEST, file_of};

/// The provider.
#[derive(Default)]
pub struct UiRules;

/// Where the package keeps its art, from the checkout.
pub const ART_DIR: &str = "content/ui/art";

/// The rule codes, in the order the table of the page lists them.
pub const ARROWS: &str = "ui.rule.arrows";
pub const ICON: &str = "ui.rule.icon";
pub const COPY: &str = "ui.rule.copy";

const METHODS: &[MethodDef] = &[
    def(
        m::UI_SCREEN_NEW,
        "Make a screen of ours in the package: a floating menu (`layout: moved`, `backing: none`; the engine primitive that draws from its doc alone) with the `actions` given, each {text, open?: a screen's name, act?: what the feature does}. Writes content/ui/screens/<name>.yaml in the checkout, lists it in the `screens` item of content/ui/package.toml, installs it in this game's doc table and lists it in ui.screens, so ui.pick and ui.render show it. The doc is checked as the build checks it; a name that is taken, an action with neither or both of open and act, and a doc the build would refuse are REFUSED",
        r#"{"name":"string","title?":"string","actions":"[{text, open?, act?}]"}"#,
        r#"{"path":"string","screen":"string","states":"[string]","item_added":"boolean"}"#,
        r#"{"name":"example.menu","title":"CRATE","actions":[{"text":"Edit","open":"forge.coordinates"},{"text":"Delete","act":"delete"}]}"#,
    ),
    def(
        m::UI_FLOW,
        "The Flow rows of one screen: the screens its rows, cards, floating actions and properties open (`opens`), the screens that open it (`opened_by`) and what it is a dialog over (`over`). Read from the screens' docs, the checkout's files in place of the baked ones",
        r#"{"screen":"string"}"#,
        r#"{"screen":"string","opens":"[{screen, via}]","opened_by":"[{screen, via}]","over":"string|null"}"#,
        r#"{"screen":"kit.example"}"#,
    ),
    def(
        m::UI_RULE_CHECK,
        "The owner's three rules over our screens (or one) and the package's icons: ui.rule.arrows (a row that cycles its value with left and right, or text drawn with value arrows), ui.rule.icon (an `art/icon-*.png` that is not one white colour on alpha), ui.rule.copy (a doubled, leading, trailing or missing space). Each finding names its rule, the screen, the row or widget (or the art file) and what to do; every one is an error",
        r#"{"screen?":"string","rule?":"arrows|icon|copy"}"#,
        r#"{"findings":"[{code,severity,screen,id,message,path}]","counts":"{arrows,icon,copy,total}"}"#,
        r#"{"screen":"kit.example"}"#,
    ),
    def(
        m::UI_RULE_FIX,
        "Fix a rule's finding in the doc and write the screen's file: `arrows` makes the row a picker (its kind `value` becomes `pick`, which opens the value picker dialog on top; `row` names it), `copy` collapses and trims the spaces of every string of the screen. The new doc is checked and written; the editor takes the file when the screen has no unsaved edits. An icon is regenerated or opened in Pixels, not fixed here",
        r#"{"rule":"arrows|copy","screen":"string","row?":"string"}"#,
        r#"{"path":"string","screen":"string","changed":"[string]"}"#,
        r#"{"rule":"arrows","screen":"kit.example","row":"row.0"}"#,
    ),
];

impl Provider for UiRules {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::UI_SCREEN_NEW => Some(screen_new(app, &p)),
            m::UI_FLOW => Some(flow(app, &p)),
            m::UI_RULE_CHECK => Some(rule_check(app, &p)),
            m::UI_RULE_FIX => Some(rule_fix(app, &p)),
            _ => None,
        }
    }
}

/// One finding of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub code: &'static str,
    /// The screen, or empty for an art file.
    pub screen: String,
    /// The row or widget, or the art file's name.
    pub id: String,
    pub message: String,
}

impl Found {
    fn json(&self) -> Value {
        let path = if self.screen.is_empty() {
            format!("{ART_DIR}/{}", self.id)
        } else {
            format!("{SCREENS_DIR}/{}.yaml", self.screen)
        };
        json!({
            "code": self.code,
            "severity": "error",
            "screen": self.screen,
            "id": self.id,
            "message": self.message,
            "path": path,
        })
    }
}

/// Whether `s` is drawn with value arrows round it (`< High >`) or is an
/// arrow alone.
pub fn has_arrows(s: &str) -> bool {
    let t = s.trim();
    const GLYPHS: [char; 8] = ['\u{25c4}', '\u{25ba}', '\u{25c0}', '\u{25b6}', '\u{2039}', '\u{203a}', '\u{2190}', '\u{2192}'];
    if t.chars().any(|c| GLYPHS.contains(&c)) {
        return true;
    }
    (t.starts_with('<') && t.ends_with('>') && t.len() > 2) || t.starts_with("< ") || t.ends_with(" >")
}

/// `ui.rule.arrows` over `doc`: a row of a screen with no settings dialog
/// whose kind is `value` cycles between its values, and any text drawn
/// with arrows round it does too.
pub fn arrows(doc: &ScreenDoc) -> Vec<Found> {
    let mut out = Vec::new();
    let found = |id: &str, why: String| Found {
        code: ARROWS,
        screen: doc.screen.clone(),
        id: id.to_owned(),
        message: why,
    };
    if doc.settings.is_none() {
        for (id, r) in &doc.rows {
            if r.kind == "value" {
                out.push(found(
                    id,
                    format!("row {:?} cycles its value with left and right: make it a picker (it opens the value picker dialog on top)", r.text),
                ));
            }
        }
    }
    let texts = doc
        .widgets
        .iter()
        .filter_map(|(id, w)| w.text.as_deref().map(|t| (id.as_str(), t)))
        .chain(doc.rows.iter().flat_map(|(id, r)| {
            r.value
                .as_deref()
                .into_iter()
                .chain(r.values.iter().flatten().map(String::as_str))
                .map(move |t| (id.as_str(), t))
        }));
    for (id, t) in texts {
        if has_arrows(t) {
            out.push(found(id, format!("{t:?} is drawn with value arrows: a choice is made in the picker A opens, never stepped between arrows")));
        }
    }
    out
}

/// The problem with the spacing of `s`, when it has one.
pub fn spacing(s: &str) -> Option<&'static str> {
    if s.contains("  ") {
        return Some("two spaces in a row");
    }
    if s.starts_with(' ') || s.ends_with(' ') {
        return Some("a space at the start or the end");
    }
    let chars: Vec<char> = s.chars().collect();
    for w in chars.windows(3) {
        if w[0].is_alphabetic() && matches!(w[1], ',' | ';' | ':' | '!' | '?') && w[2].is_alphabetic() {
            return Some("no space after a mark of punctuation");
        }
    }
    None
}

/// Every string of `doc` that the copy rule reads, with where it is.
fn strings(doc: &ScreenDoc) -> Vec<(String, &str)> {
    let mut out = Vec::new();
    for (id, w) in &doc.widgets {
        if let Some(t) = &w.text {
            out.push((id.clone(), t.as_str()));
        }
    }
    for (id, r) in &doc.rows {
        out.push((id.clone(), r.text.as_str()));
        for t in [&r.value, &r.help, &r.explain].into_iter().flatten() {
            out.push((id.clone(), t.as_str()));
        }
        for t in r.values.iter().flatten() {
            out.push((id.clone(), t.as_str()));
        }
    }
    if let Some(f) = &doc.floating {
        for (id, a) in &f.actions {
            out.push((id.clone(), a.text.as_str()));
        }
    }
    out
}

/// `ui.rule.copy` over `doc`.
pub fn copy(doc: &ScreenDoc) -> Vec<Found> {
    strings(doc)
        .into_iter()
        .filter_map(|(id, t)| {
            spacing(t).map(|why| Found {
                code: COPY,
                screen: doc.screen.clone(),
                id,
                message: format!("{t:?}: {why}"),
            })
        })
        .collect()
}

/// `ui.rule.icon` over one picture: the first pixel that is drawn and not
/// white, or that nothing is drawn.
pub fn icon(name: &str, p: &Picture) -> Option<Found> {
    let mut drawn = false;
    for y in 0..p.h {
        for x in 0..p.w {
            let i = ((y * p.w + x) * 4) as usize;
            let px = &p.rgba[i..i + 4];
            if px[3] == 0 {
                continue;
            }
            drawn = true;
            if px[..3].iter().any(|c| *c < 250) {
                return Some(Found {
                    code: ICON,
                    screen: String::new(),
                    id: name.to_owned(),
                    message: format!(
                        "pixel ({x}, {y}) is rgb({}, {}, {}): an icon is a flat white silhouette on alpha; regenerate it or open it in Pixels",
                        px[0], px[1], px[2]
                    ),
                });
            }
        }
    }
    (!drawn).then(|| Found {
        code: ICON,
        screen: String::new(),
        id: name.to_owned(),
        message: "nothing is drawn: an icon is a flat white silhouette on alpha".into(),
    })
}

fn checkout(app: &App) -> Result<PathBuf, RpcError> {
    app.ui_screens.edit.ours.checkout_path().map(PathBuf::from).ok_or_else(|| {
        err(
            code::REFUSED,
            "no checkout: the editor was not started inside a checkout with content/ui/package.toml",
        )
    })
}

/// Every screen doc: the baked ones, each replaced by the checkout's file
/// of its name, and the checkout's files of no baked screen; and the files
/// that did not parse, by name.
pub fn docs(checkout: &Path) -> (BTreeMap<String, ScreenDoc>, Vec<(String, String)>) {
    let mut docs: BTreeMap<String, ScreenDoc> = data::names()
        .into_iter()
        .filter_map(|n| data::baked(n).map(|d| (n.to_owned(), (*d).clone())))
        .collect();
    let mut bad = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(checkout.join(SCREENS_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .collect();
    files.sort();
    for file in files {
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned();
        match std::fs::read_to_string(&file) {
            Ok(text) => match ScreenDoc::parse(&name, &text, data::design()) {
                Ok(doc) => {
                    docs.insert(name, doc);
                }
                Err(e) => bad.push((name, e.to_string())),
            },
            Err(e) => bad.push((name, e.to_string())),
        }
    }
    (docs, bad)
}

/// The icons of the checkout's art, parsed: `icon-*.png`.
fn icons(checkout: &Path) -> Vec<(String, Result<Picture, String>)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(checkout.join(ART_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "png")
                && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("icon-"))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|f| {
            let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
            (name, Picture::read(&f))
        })
        .collect()
}

fn rule_check(app: &mut App, p: &P) -> Reply {
    let only = p.opt_str("screen")?;
    let rule = p.opt_str("rule")?;
    if let Some(r) = rule
        && !matches!(r, "arrows" | "icon" | "copy")
    {
        return Err(err(code::INVALID_PARAMS, format!("rule: arrows, icon or copy (not {r:?})")));
    }
    let checkout = checkout(app)?;
    let (docs, bad) = docs(&checkout);
    if let Some(s) = only
        && !docs.contains_key(s)
    {
        return Err(err(code::INVALID_PARAMS, format!("no screen {s:?} with a doc (ui.screens lists them)")));
    }
    if let Some((name, why)) = bad.iter().find(|(n, _)| only.is_none_or(|s| s == n)) {
        return Err(err(code::REFUSED, format!("screens/{name}.yaml: {why}")));
    }
    let want = |r: &str| rule.is_none_or(|x| x == r);
    let mut found: Vec<Found> = Vec::new();
    for (name, doc) in &docs {
        if only.is_some_and(|s| s != name) {
            continue;
        }
        if want("arrows") {
            found.extend(arrows(doc));
        }
        if want("copy") {
            found.extend(copy(doc));
        }
    }
    if want("icon") && only.is_none() {
        for (name, pic) in icons(&checkout) {
            match pic {
                Ok(pic) => found.extend(icon(&name, &pic)),
                Err(e) => found.push(Found {
                    code: ICON,
                    screen: String::new(),
                    id: name,
                    message: format!("not a PNG that reads: {e}"),
                }),
            }
        }
    }
    let count = |c: &str| found.iter().filter(|f| f.code == c).count();
    Ok(json!({
        "findings": found.iter().map(Found::json).collect::<Vec<_>>(),
        "counts": {"arrows": count(ARROWS), "icon": count(ICON), "copy": count(COPY), "total": found.len()},
    }))
}

/// Writes `doc` as its screen's file in the checkout. A new screen is
/// installed in this process's doc table (`install`: no baked doc stands
/// for it); a changed one is taken from the file by the editor's poll of
/// the folder, as a file changed by hand is.
fn write_doc(checkout: &Path, doc: &ScreenDoc, install: bool) -> Result<PathBuf, RpcError> {
    let text = data::to_yaml(doc);
    ScreenDoc::parse(&doc.screen, &text, data::design()).map_err(|e| err(code::REFUSED, e.to_string()))?;
    let file = file_of(checkout, &doc.screen);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    std::fs::write(&file, text).map_err(|e| err(code::FAILED, format!("{}: {e}", file.display())))?;
    if install {
        data::reload(doc.clone()).map_err(|e| err(code::REFUSED, e.to_string()))?;
    }
    Ok(file)
}

/// Applies the copy fix to one string: runs of spaces become one, the ends
/// are trimmed and a space follows a mark of punctuation between letters.
pub fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.trim().chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == ' ' && out.ends_with(' ') {
            continue;
        }
        out.push(*c);
        if matches!(c, ',' | ';' | ':' | '!' | '?')
            && i > 0
            && chars[i - 1].is_alphabetic()
            && chars.get(i + 1).is_some_and(|n| n.is_alphabetic())
        {
            out.push(' ');
        }
    }
    out
}

/// `doc` with every string [`tidy`]; the ids of what changed.
fn tidied(doc: &ScreenDoc) -> (ScreenDoc, Vec<String>) {
    let mut doc = doc.clone();
    let mut changed = Vec::new();
    let mut fix = |id: &str, s: &mut String| {
        let t = tidy(s);
        if t != *s {
            *s = t;
            if !changed.iter().any(|c| c == id) {
                changed.push(id.to_owned());
            }
        }
    };
    for (id, w) in doc.widgets.iter_mut() {
        if let Some(t) = &mut w.text {
            fix(id, t);
        }
    }
    for (id, r) in doc.rows.iter_mut() {
        fix(id, &mut r.text);
        for t in [&mut r.value, &mut r.help, &mut r.explain].into_iter().flatten() {
            fix(id, t);
        }
        for t in r.values.iter_mut().flatten() {
            fix(id, t);
        }
    }
    if let Some(f) = &mut doc.floating {
        for (id, a) in f.actions.iter_mut() {
            fix(id, &mut a.text);
        }
    }
    (doc, changed)
}

fn rule_fix(app: &mut App, p: &P) -> Reply {
    let rule = p.str("rule")?;
    let screen = p.str("screen")?;
    let checkout = checkout(app)?;
    let (docs, bad) = docs(&checkout);
    if let Some((name, why)) = bad.iter().find(|(n, _)| n == screen) {
        return Err(err(code::REFUSED, format!("screens/{name}.yaml: {why}")));
    }
    let doc = docs
        .get(screen)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("no screen {screen:?} with a doc (ui.screens lists them)")))?;
    let (new, changed) = match rule {
        "arrows" => {
            let id = p.str("row")?;
            let mut new = doc.clone();
            let row = new
                .rows
                .get_mut(id)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("{screen} has no row {id:?}")))?;
            if row.kind != "value" || new.settings.is_some() {
                return Err(err(
                    code::REFUSED,
                    format!("{id} does not cycle its value (its kind is {:?}): nothing to make a picker of", row.kind),
                ));
            }
            row.kind = "pick".into();
            (new, vec![id.to_owned()])
        }
        "copy" => {
            let (new, changed) = tidied(doc);
            if changed.is_empty() {
                return Err(err(code::REFUSED, format!("{screen}'s copy has no space to fix")));
            }
            (new, changed)
        }
        "icon" => {
            return Err(err(
                code::REFUSED,
                "an icon is regenerated (image.generate) or opened in Pixels: it is not a doc to fix",
            ));
        }
        other => return Err(err(code::INVALID_PARAMS, format!("rule: arrows or copy (not {other:?})"))),
    };
    let file = write_doc(&checkout, &new, false)?;
    Ok(json!({"path": file.display().to_string(), "screen": screen, "changed": changed}))
}

/// What a doc opens: each screen it names, and the row that names it.
pub fn opens(doc: &ScreenDoc) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (id, r) in &doc.rows {
        if let Some(o) = &r.open {
            out.push((o.clone(), id.clone()));
        }
    }
    if let Some(c) = &doc.cards {
        if let Some(o) = &c.open {
            out.push((o.clone(), "cards".into()));
        }
        for (id, card) in &c.items {
            if let Some(o) = &card.open {
                out.push((o.clone(), id.clone()));
            }
        }
    }
    if let Some(f) = &doc.floating {
        for (id, a) in &f.actions {
            if let Some(o) = &a.open {
                out.push((o.clone(), id.clone()));
            }
        }
    }
    for (id, pr) in &doc.props {
        if !matches!(pr.open.as_str(), "picker" | "keyboard" | "act") {
            out.push((pr.open.clone(), id.clone()));
        }
    }
    out
}

fn flow(app: &mut App, p: &P) -> Reply {
    let screen = p.str("screen")?;
    let checkout = checkout(app)?;
    let (docs, _) = docs(&checkout);
    let doc = docs
        .get(screen)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("no screen {screen:?} with a doc (ui.screens lists them)")))?;
    let opens_of = |d: &ScreenDoc| -> Vec<Value> {
        opens(d).into_iter().map(|(s, via)| json!({"screen": s, "via": via})).collect()
    };
    let opened_by: Vec<Value> = docs
        .values()
        .flat_map(|d| {
            opens(d)
                .into_iter()
                .filter(|(s, _)| s == screen)
                .map(|(_, via)| json!({"screen": d.screen, "via": via}))
                .collect::<Vec<_>>()
        })
        .collect();
    Ok(json!({
        "screen": screen,
        "opens": opens_of(doc),
        "opened_by": opened_by,
        "over": doc.opener,
    }))
}

/// A YAML double-quoted scalar (JSON's string syntax is YAML's).
fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn screen_new(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?.to_owned();
    if !data::plain(&name) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("name {name:?}: lower case, digits, '.', '-', '_', starting with a letter"),
        ));
    }
    let title = p.opt_str("title")?.unwrap_or(&name).to_uppercase();
    let actions = p
        .get("actions")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| err(code::INVALID_PARAMS, "actions: a list of {text, open?, act?}, at least one"))?;
    let checkout = checkout(app)?;
    let (docs, _) = docs(&checkout);
    if docs.contains_key(&name) || boot::ui_kit::screens::NAMES.contains(&name.as_str()) {
        return Err(err(code::REFUSED, format!("{name} is a screen already")));
    }
    let mut rows = String::new();
    for (i, a) in actions.iter().enumerate() {
        let text = a.get("text").and_then(Value::as_str).filter(|t| !t.is_empty());
        let open = a.get("open").and_then(Value::as_str);
        let act = a.get("act").and_then(Value::as_str);
        let Some(text) = text else {
            return Err(err(code::INVALID_PARAMS, format!("actions[{i}].text: the action's words")));
        };
        let (key, to) = match (open, act) {
            (Some(o), None) => ("open", o),
            (None, Some(a)) => ("act", a),
            _ => {
                return Err(err(
                    code::REFUSED,
                    format!("actions[{i}] ({text:?}) names open or act, one of the two"),
                ));
            }
        };
        rows.push_str(&format!(
            "    action.{i}:\n      text: {}\n      {key}: {}\n",
            quoted(text),
            quoted(to)
        ));
    }
    let text = format!(
        "screen: {name}\nkind: list\nlayout: moved\nbacking: none\nstates:\n  centre:\n    focus: 0\n    point: [0, 0]\nwidgets:\n  title:\n    component: title\n    text: {title}\n  legend:\n    component: legend\n    prompts: [[A, \"SELECT\"], [B, \"BACK\"]]\nfloating:\n  anchor: world\n  offset: [12, 0]\n  actions:\n{rows}",
        title = quoted(&title),
    );
    let doc = ScreenDoc::parse(&name, &text, data::design()).map_err(|e| err(code::REFUSED, e.to_string()))?;

    // The package lists the screen in its `screens` item.
    let manifest_path = checkout.join(UI_MANIFEST);
    let manifest_text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", manifest_path.display())))?;
    let mut manifest = Manifest::from_toml(&manifest_text).map_err(|e| err(code::REFUSED, e.to_string()))?;
    let input = format!("screens/{name}.yaml");
    let item = manifest
        .items
        .iter_mut()
        .find(|i| i.kind == Kind::Screens)
        .ok_or_else(|| err(code::REFUSED, "the package has no `screens` item to list the screen in"))?;
    let item_added = !item.inputs.contains(&input);
    if item_added {
        let at = item.inputs.partition_point(|i| *i < input);
        item.inputs.insert(at, input);
    }
    let file = write_doc(&checkout, &doc, true)?;
    if item_added {
        manifest.validate().map_err(|e| err(code::REFUSED, e.to_string()))?;
        std::fs::write(&manifest_path, manifest.to_toml())
            .map_err(|e| err(code::FAILED, format!("{}: {e}", manifest_path.display())))?;
    }
    if !app.ui_screens.made.contains(&name) {
        app.ui_screens.made.push(name.clone());
    }
    let states: Vec<String> = doc.states.keys().cloned().collect();
    Ok(json!({
        "path": file.display().to_string(),
        "screen": name,
        "states": states,
        "item_added": item_added,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(rows: &str) -> ScreenDoc {
        let text = format!(
            "screen: invented.rules\nkind: list\nlayout: controls\nbacking: shell\nwidgets:\n  title:\n    component: title\n    text: \"RULES\"\nrows:\n{rows}"
        );
        ScreenDoc::parse("invented.rules", &text, data::design()).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn a_row_that_cycles_and_a_text_with_arrows_are_found_and_a_picker_row_is_not() {
        let d = doc("  row.0:\n    kind: value\n    text: \"Shadows\"\n    values: [\"Low\", \"High\"]\n    current: 1\n  row.1:\n    kind: pick\n    text: \"Detail\"\n    values: [\"Low\", \"High\"]\n    current: 0\n  row.2:\n    kind: info\n    text: \"Quality\"\n    value: \"< High >\"\n");
        let f = arrows(&d);
        assert_eq!(f.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["row.0", "row.2"], "{f:?}");
        assert!(f.iter().all(|f| f.code == ARROWS));
        assert!(has_arrows("< All >") && has_arrows("\u{25c4} Low \u{25ba}") && !has_arrows("A < B and C > D"));
    }

    #[test]
    fn doubled_and_missing_spaces_are_found_and_tidy_fixes_them() {
        assert_eq!(spacing("Field  of view"), Some("two spaces in a row"));
        assert_eq!(spacing(" Field"), Some("a space at the start or the end"));
        assert_eq!(spacing("Hello,world"), Some("no space after a mark of punctuation"));
        assert_eq!(spacing("Field of view, 90"), None);
        assert_eq!(spacing("3,5"), None);
        for s in ["Field  of view", " Field ", "Hello,world", "A,  B"] {
            assert_eq!(spacing(&tidy(s)), None, "{s}");
        }
        assert_eq!(tidy("Hello,world  now "), "Hello, world now");
        let d = doc("  row.0:\n    kind: action\n    text: \"Start  now\"\n    help: \"Go,fast\"\n");
        let f = copy(&d);
        assert_eq!(f.len(), 2, "{f:?}");
        let (fixed, changed) = tidied(&d);
        assert_eq!(changed, ["row.0"]);
        assert!(copy(&fixed).is_empty());
    }

    #[test]
    fn an_icon_is_white_on_alpha_and_anything_else_is_named_by_pixel() {
        let mut p = Picture::filled(4, 4, [0, 0, 0, 0]);
        p.paint(1, 1, 3, 3, [255, 255, 255, 255]);
        p.paint(0, 0, 1, 1, [255, 255, 255, 128]);
        assert_eq!(icon("icon-a.png", &p), None);
        p.paint(2, 2, 3, 3, [255, 0, 0, 255]);
        let f = icon("icon-a.png", &p).expect("a red pixel");
        assert_eq!((f.code, f.id.as_str()), (ICON, "icon-a.png"));
        assert!(f.message.contains("(2, 2)"), "{}", f.message);
        let empty = Picture::filled(2, 2, [255, 255, 255, 0]);
        assert!(icon("icon-b.png", &empty).unwrap().message.contains("nothing is drawn"));
    }

    #[test]
    fn what_a_doc_opens_is_its_rows_cards_actions_and_properties() {
        let d = doc("  row.0:\n    kind: open\n    text: \"More\"\n    open: forge.coordinates\n  row.1:\n    kind: action\n    text: \"Go\"\n");
        assert_eq!(opens(&d), [("forge.coordinates".to_owned(), "row.0".to_owned())]);
    }
}
