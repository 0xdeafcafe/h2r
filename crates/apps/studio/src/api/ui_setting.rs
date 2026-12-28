//! `ui.setting.add`: a setting row on a settings page of the UI package
//! (docs/extensions/game/adding-ui.md, "Add a setting row"), registered in
//! [`super::seams`].
//!
//! The page is a file of the checkout, `content/ui/settings/<page>.yaml`
//! (`boot::ui_kit::inject::settings`); its `settings` item in
//! `content/ui/package.toml` is added with the first row. The package
//! build turns the file into `sily` tags and a `goof` page.

use std::path::{Path, PathBuf};

use boot::ui_kit::inject::settings::{self, ListDoc, OptionDoc, SettingDoc, SettingsDoc};
use content::package::{Item, Kind, Manifest};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::ui_screens::edit::ours::UI_MANIFEST;

/// The settings provider.
#[derive(Default)]
pub struct UiSetting;

const METHODS: &[MethodDef] = &[
    MethodDef {
        name: m::UI_SETTING_LIST,
        summary: "Add or replace a list on a page of the UI package (docs/apps/studio/benches.md, slice U2): `max` setting slots numbered from the next free number, each a row of `choices` options that a feed fills from the game's list `source` (a script's options). Writes content/ui/settings/<page>.yaml and lists the page as a settings item like ui.setting.add. A row of a list opens the value picker, never cycles. Refused outside a checkout, and for a page the build would refuse",
        params: r#"{"page":"string","key":"string","source":"string","max":"integer (1 to 64)","choices":"integer (2 to 16)","title?":"string","number?":"integer","page_id?":"integer"}"#,
        result: r#"{"path":"string","page":"string","page_id":"integer","number":"integer","slots":"integer","replaced":"boolean","item_added":"boolean"}"#,
        example: r#"{"page":"more-options","key":"opt","source":"script_options","max":8,"choices":4}"#,
        planned: None,
    },
    MethodDef {
    name: m::UI_SETTING_ADD,
    summary: "Add or replace a setting row on a page of the UI package: writes content/ui/settings/<page>.yaml in the checkout (a new page takes the next free page_id, a new row the next free number from 4096) and lists the page as a settings item in content/ui/package.toml. key names the row; feed names the value's source (ext.<field> or a settings::Store key); options are {value, label}; default is a value of options (the first when omitted). Refused outside a checkout, and for a page or row the build would refuse",
    params: r#"{"page":"string","key":"string","title":"string","feed":"string","options":"[{value,label}]","help?":"string","default?":"integer","number?":"integer","page_id?":"integer"}"#,
    result: r#"{"path":"string","page":"string","page_id":"integer","number":"integer","replaced":"boolean","item_added":"boolean"}"#,
    example: r#"{"page":"more-options","key":"gravity","title":"Gravity","feed":"ext.gravity","options":[{"value":50,"label":"50%"},{"value":100,"label":"100%"}],"default":100}"#,
    planned: None,
    },
];

impl Provider for UiSetting {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::UI_SETTING_ADD => Some(add(app, &P(params))),
            m::UI_SETTING_LIST => Some(list(app, &P(params))),
            _ => None,
        }
    }
}

/// The settings files of `dir` but `page`'s own, parsed.
fn others(dir: &Path, page: &str) -> Result<Vec<SettingsDoc>, String> {
    let mut docs = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(docs);
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .collect();
    files.sort();
    for file in files {
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if name == page {
            continue;
        }
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        docs.push(SettingsDoc::parse(name, &text)?);
    }
    Ok(docs)
}

fn options(p: &P) -> Result<Vec<OptionDoc>, agent_proto::RpcError> {
    let list = p
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(|| err(code::INVALID_PARAMS, "options is a list of {value, label}"))?;
    list.iter()
        .map(|o| {
            let value = o.get("value").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok());
            let label = o.get("label").and_then(Value::as_str);
            match (value, label) {
                (Some(value), Some(label)) => Ok(OptionDoc {
                    value,
                    label: label.to_owned(),
                }),
                _ => Err(err(
                    code::INVALID_PARAMS,
                    format!("options: {o} is not {{value: integer, label: string}}"),
                )),
            }
        })
        .collect()
}

fn add(app: &mut App, p: &P) -> Reply {
    let page = p.str("page")?.to_owned();
    let key = p.str("key")?.to_owned();
    let new_options = options(p)?;
    let Some(checkout) = app.ui_screens.edit.ours.checkout_path().map(PathBuf::from) else {
        return Err(err(
            code::REFUSED,
            "no checkout: the editor was not started inside a checkout with content/ui/package.toml",
        ));
    };
    let dir = checkout.join(settings::DIR);
    let file = dir.join(format!("{page}.yaml"));
    let refuse = |why: String| err(code::REFUSED, why);

    let others = others(&dir, &page).map_err(&refuse)?;
    let free = |used: &mut dyn Iterator<Item = u32>| {
        used.max().map_or(settings::FIRST_NUMBER, |m| m + 1).max(settings::FIRST_NUMBER)
    };
    let mut doc = match std::fs::read_to_string(&file) {
        Ok(text) => SettingsDoc::parse(&page, &text).map_err(&refuse)?,
        Err(_) => SettingsDoc {
            page: page.clone(),
            page_id: match p.opt_u64("page_id")? {
                Some(id) => u32::try_from(id)
                    .map_err(|_| err(code::INVALID_PARAMS, "page_id: out of range"))?,
                None => free(&mut others.iter().map(|d| d.page_id)),
            },
            settings: Vec::new(),
            lists: Vec::new(),
        },
    };
    let default = match p.get("default").and_then(Value::as_i64) {
        Some(d) => i32::try_from(d).map_err(|_| err(code::INVALID_PARAMS, "default: out of range"))?,
        None => new_options.first().map_or(0, |o| o.value),
    };
    let existing = doc.settings.iter().position(|s| s.key == key);
    let number = match (p.opt_u64("number")?, existing) {
        (Some(n), _) => u32::try_from(n).map_err(|_| err(code::INVALID_PARAMS, "number: out of range"))?,
        (None, Some(i)) => doc.settings[i].number,
        (None, None) => free(
            &mut others
                .iter()
                .chain(std::iter::once(&doc))
                .flat_map(|d| d.rows().into_iter().map(|s| s.number)),
        ),
    };
    let row = SettingDoc {
        key: key.clone(),
        number,
        feed: p.str("feed")?.to_owned(),
        title: p.str("title")?.to_owned(),
        help: p.opt_str("help")?.unwrap_or("").to_owned(),
        default,
        options: new_options,
    };
    match existing {
        Some(i) => doc.settings[i] = row,
        None => doc.settings.push(row),
    }
    let item_added = commit(&checkout, &page, &doc, others)?;
    Ok(json!({
        "path": file.display().to_string(),
        "page": page,
        "page_id": doc.page_id,
        "number": number,
        "replaced": existing.is_some(),
        "item_added": item_added,
    }))
}

/// What the build would say, said now (the page alone, then the page beside
/// the others), then the page's file and its `settings` item written.
/// Answers whether the item was added.
fn commit(
    checkout: &Path,
    page: &str,
    doc: &SettingsDoc,
    others: Vec<SettingsDoc>,
) -> Result<bool, agent_proto::RpcError> {
    let refuse = |why: String| err(code::REFUSED, why);
    let dir = checkout.join(settings::DIR);
    let file = dir.join(format!("{page}.yaml"));
    let text = doc.to_yaml();
    SettingsDoc::parse(page, &text).map_err(&refuse)?;
    let mut all = others;
    all.push(doc.clone());
    settings::check_all(&all).map_err(&refuse)?;

    let source = format!("settings/{page}.yaml");
    let manifest_path = checkout.join(UI_MANIFEST);
    let manifest_text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", manifest_path.display())))?;
    let mut manifest = Manifest::from_toml(&manifest_text).map_err(|e| refuse(e.to_string()))?;
    let item_added = !manifest
        .items
        .iter()
        .any(|i| i.kind == Kind::Settings && i.source.as_deref() == Some(source.as_str()));
    if item_added {
        let item: Item = serde_json::from_value(
            json!({"kind": "settings", "source": source, "maps": ["mainmenu"]}),
        )
        .map_err(|e| err(code::FAILED, e.to_string()))?;
        manifest.items.push(item);
        manifest.validate().map_err(|e| refuse(e.to_string()))?;
    }
    let manifest_now = manifest.to_toml_over(&manifest_text).map_err(|e| refuse(e.to_string()))?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    std::fs::write(&file, text).map_err(|e| err(code::FAILED, format!("{}: {e}", file.display())))?;
    if item_added {
        std::fs::write(&manifest_path, manifest_now)
            .map_err(|e| err(code::FAILED, format!("{}: {e}", manifest_path.display())))?;
    }
    Ok(item_added)
}

/// `ui.setting.list`: a list of `max` slots on a page, new or the list of
/// that key replaced, its slots numbered from the next free number.
fn list(app: &mut App, p: &P) -> Reply {
    let page = p.str("page")?.to_owned();
    let key = p.str("key")?.to_owned();
    let to_u32 = |name: &str, n: u64| {
        u32::try_from(n).map_err(|_| err(code::INVALID_PARAMS, format!("{name}: out of range")))
    };
    let max = to_u32("max", p.u64("max")?)?;
    let choices = to_u32("choices", p.u64("choices")?)?;
    let Some(checkout) = app.ui_screens.edit.ours.checkout_path().map(PathBuf::from) else {
        return Err(err(
            code::REFUSED,
            "no checkout: the editor was not started inside a checkout with content/ui/package.toml",
        ));
    };
    let dir = checkout.join(settings::DIR);
    let file = dir.join(format!("{page}.yaml"));
    let refuse = |why: String| err(code::REFUSED, why);
    let others = others(&dir, &page).map_err(&refuse)?;
    let mut doc = match std::fs::read_to_string(&file) {
        Ok(text) => SettingsDoc::parse(&page, &text).map_err(&refuse)?,
        Err(_) => SettingsDoc {
            page: page.clone(),
            page_id: match p.opt_u64("page_id")? {
                Some(id) => to_u32("page_id", id)?,
                None => others
                    .iter()
                    .map(|d| d.page_id)
                    .max()
                    .map_or(settings::FIRST_NUMBER, |m| m + 1)
                    .max(settings::FIRST_NUMBER),
            },
            settings: Vec::new(),
            lists: Vec::new(),
        },
    };
    let existing = doc.lists.iter().position(|l| l.key == key);
    let number = match (p.opt_u64("number")?, existing) {
        (Some(n), _) => to_u32("number", n)?,
        // A replaced list keeps its first number.
        (None, Some(i)) => doc.lists[i].number,
        (None, None) => others
            .iter()
            .flat_map(|d| d.rows())
            .chain(doc.rows())
            .map(|s| s.number)
            .max()
            .map_or(settings::FIRST_NUMBER, |m| m + 1)
            .max(settings::FIRST_NUMBER),
    };
    let made = ListDoc {
        key: key.clone(),
        number,
        source: p.str("source")?.to_owned(),
        max,
        choices,
        title: p.opt_str("title")?.unwrap_or("").to_owned(),
    };
    match existing {
        Some(i) => doc.lists[i] = made,
        None => doc.lists.push(made),
    }
    let item_added = commit(&checkout, &page, &doc, others)?;
    Ok(json!({
        "path": file.display().to_string(),
        "page": page,
        "page_id": doc.page_id,
        "number": number,
        "slots": max,
        "replaced": existing.is_some(),
        "item_added": item_added,
    }))
}
