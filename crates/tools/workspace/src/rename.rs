//! A new name for a picture that a package adds
//! (docs/apps/studio/design/picture.md, "A picture of a package").
//! [`rename_picture`] gives the item its new tag, moves the files kept under
//! the old name, and writes the new one wherever the package's own files name
//! the picture (`bitm:<path>`): its tags, its edits, its patches. All of it is
//! done or none of it is.
//!
//! Another package that names it is left as it is: [`names`] finds one, for
//! the caller to say so.
use std::path::{Path, PathBuf};

use content::package::{Kind, LOCK_FILE, MANIFEST_FILE, Manifest};
use hostfs::PathExt;
use map::FourCC;
use tags::repo::TagKey;

use crate::importer::{ImportRefusal, clean_tag, file_stem};
use crate::patches;
use crate::picture_names::{COPIES, Names};
use crate::pixels::{name_of, sidecar_path};

/// The files that can name a tag.
const TEXT: [&str; 5] = [".yaml", ".yml", ".json", ".toml", ".rules"];


/// What a rename did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    /// The tag's path.
    pub tag: String,
    /// The item's PNG.
    pub source: String,
    /// The package's files that named it and name it anew.
    pub named: Vec<String>,
}

/// `text` with every `bitm:<from>` made `bitm:<to>`, also where a string
/// writes `\` twice; `None` when nothing names it.
fn renamed(text: &str, from: &str, to: &str) -> Option<String> {
    let twice = |path: &str| path.replace('\\', "\\\\");
    let mut out = replaced(text, &format!("bitm:{from}"), &format!("bitm:{to}"));
    if from.contains('\\') || to.contains('\\') {
        let was = format!("bitm:{}", twice(from));
        let next = replaced(out.as_deref().unwrap_or(text), &was, &format!("bitm:{}", twice(to)));
        out = next.or(out);
    }
    out
}

/// `text` with each `from` that ends there made `to`.
fn replaced(text: &str, from: &str, to: &str) -> Option<String> {
    let mut out = String::new();
    let mut done = 0;
    for (at, _) in text.match_indices(from) {
        let end = at + from.len();
        if at < done || goes_on(&text[end..]) {
            continue;
        }
        out.push_str(&text[done..at]);
        out.push_str(to);
        done = end;
    }
    (done > 0).then(|| out + &text[done..])
}

/// Whether a tag's path goes on into `rest`. A path may have a space in it;
/// one at the end of a line, or before a comment, is not its.
fn goes_on(rest: &str) -> bool {
    let next = rest.trim_start_matches(' ').chars().next();
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\' | '(' | ')');
    next.is_some_and(part)
}

/// Whether `text` names the bitmap at `path`.
pub fn names(text: &str, path: &str) -> bool {
    renamed(text, path, path).is_some()
}

fn is_text(file: &str) -> bool {
    TEXT.iter().any(|ext| file.ends_with(ext))
}

/// Everything to be written and taken away.
#[derive(Default)]
pub(crate) struct Plan {
    pub write: Vec<(String, Vec<u8>)>,
    pub gone: Vec<String>,
}

impl Plan {
    /// Writes and takes away, or leaves everything as it was.
    pub(crate) fn run(&self, dir: &Path) -> Result<(), ImportRefusal> {
        let mut was: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
        let mut each = || -> std::io::Result<()> {
            for (file, bytes) in &self.write {
                let path = dir.join(file);
                let before = path.fs_exists().then(|| hostfs::read(&path)).transpose()?;
                if let Some(d) = path.parent() {
                    hostfs::create_dir_all(d)?;
                }
                was.push((path.clone(), before));
                hostfs::write(&path, bytes)?;
            }
            for file in &self.gone {
                let path = dir.join(file);
                was.push((path.clone(), Some(hostfs::read(&path)?)));
                hostfs::remove_file(&path)?;
            }
            Ok(())
        };
        let done = each().map_err(|e| e.to_string()).and_then(|()| {
            // The lock follows the files, as `package.check` expects.
            let loaded = crate::Loaded::from_dir(dir).map_err(|e| e.to_string())?;
            let lock = dir.join(LOCK_FILE);
            hostfs::write(&lock, loaded.package.lock.to_toml()).map_err(|e| e.to_string())
        });
        done.map_err(|why| {
            for (path, before) in was.iter().rev() {
                let _ = match before {
                    Some(bytes) => hostfs::write(path, bytes),
                    None => hostfs::remove_file(path),
                };
            }
            ImportRefusal::Failed(why)
        })
    }
}

/// Has the picture that item `index` of the package at `dir` adds be called
/// `to` (its whole path).
pub fn rename_picture(dir: &Path, index: usize, to: &str) -> Result<Renamed, ImportRefusal> {
    use ImportRefusal::{Failed, Refused};
    let read = |file: &str| {
        let path = dir.join(file);
        hostfs::read(&path).map_err(|e| Failed(format!("{}: {e}", path.display())))
    };
    let text = |bytes: Vec<u8>, file: &str| String::from_utf8(bytes).map_err(|_| Failed(format!("{file} is not text")));
    let manifest_was = text(read(MANIFEST_FILE)?, MANIFEST_FILE)?;
    let mut manifest = Manifest::from_toml(&manifest_was).map_err(|e| Failed(e.to_string()))?;
    let item = manifest.items.get(index).filter(|i| i.kind == Kind::Bitmap && i.replaces.is_none() && i.like.is_none());
    let (item, from, source) = item
        .and_then(|i| Some((i.clone(), i.tag.clone()?, i.source.clone()?)))
        .ok_or_else(|| Refused(format!("item {index} is no picture of the package's own")))?;
    let to = clean_tag(to)?;
    if to == from {
        return Ok(Renamed { tag: to, source, named: Vec::new() });
    }
    let key = TagKey::new(FourCC(*b"bitm"), to.clone());
    if manifest.items.iter().any(|i| crate::added_tag(i).as_ref() == Some(&key)) {
        return Err(Refused(format!("this package has a picture called {to} already")));
    }
    let names = Names::read(dir).map_err(Failed)?;

    let mut plan = Plan::default();
    // The PNG and what is beside it under the same name.
    let mut moved: Vec<(String, String)> = Vec::new();
    let others = || manifest.items.iter().enumerate().filter(|(n, _)| *n != index).map(|(_, i)| i);
    let listed = others().any(|i| i.files().any(|f| f == source));
    let stem = source.strip_suffix(".png").filter(|_| !listed);
    if let Some(stem) = stem {
        let folder = stem.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
        let want = format!("{folder}{}", file_stem(&to, "bitmap"));
        let mut each = std::iter::once(want.clone()).chain((2..).map(|n| format!("{want}-{n}")));
        let free = each.find(|n| n == stem || !dir.join(format!("{n}.png")).fs_exists());
        let new = free.unwrap_or(want);
        if new != stem {
            let own = item.files().filter_map(|f| Some((f, f.strip_prefix(stem)?)));
            moved.extend(own.filter(|(_, rest)| rest.starts_with('.')).map(|(f, rest)| (f.to_owned(), format!("{new}{rest}"))));
        }
    }
    for (was, now) in &moved {
        plan.write.push((now.clone(), read(was)?));
        plan.gone.push(was.clone());
    }

    // The layers, whose list says whose they are.
    if let Some(home) = names.item(&from).filter(|h| h.ours) {
        let was = home.name;
        let shared = names.is_others(&was, &from);
        let same = name_of(&from).eq_ignore_ascii_case(&name_of(&to)) && !shared;
        let now = if same { was.clone() } else { names.unused(&to) };
        for copy in 0..=COPIES {
            let part = if copy == 0 { String::new() } else { format!(".copy{copy}") };
            let side = |name: &str| sidecar_path(&format!("{name}{part}"));
            if !dir.join(side(&was)).fs_exists() {
                continue;
            }
            let (before, after) = (format!("sources/{was}{part}."), format!("sources/{now}{part}."));
            let json = text(read(&side(&was))?, &side(&was))?;
            let failed = |e: serde_json::Error| Failed(format!("{}: {e}", side(&was)));
            let value: serde_json::Value = serde_json::from_str(&json).map_err(failed)?;
            let mut files = Vec::new();
            strings(&value, &mut |s| files.extend(s.strip_prefix(&before).map(str::to_owned)));
            for rest in files.iter().filter(|_| !same) {
                plan.write.push((format!("{after}{rest}"), read(&format!("{before}{rest}"))?));
                if !shared {
                    plan.gone.push(format!("{before}{rest}"));
                }
            }
            let mut value: serde_json::Value = serde_json::from_str(&json.replace(&before, &after)).map_err(failed)?;
            if let Some(list) = value.as_object_mut() {
                list.insert("tag".to_owned(), format!("bitm:{to}").into());
            }
            plan.write.push((side(&now), serde_json::to_vec_pretty(&value).map_err(failed)?));
            if !shared && !same {
                plan.gone.push(side(&was));
            }
        }
    }

    // What names it.
    let mut files: Vec<String> = others().flat_map(|i| i.files().map(str::to_owned).collect::<Vec<_>>()).collect();
    files.extend(dir.join(patches::FILE).fs_exists().then(|| patches::FILE.to_owned()));
    files.sort_unstable();
    files.dedup();
    let mut named = Vec::new();
    for file in files.into_iter().filter(|f| is_text(f) && dir.join(f).fs_exists()) {
        let Ok(before) = String::from_utf8(read(&file)?) else { continue };
        if let Some(after) = renamed(&before, &from, &to) {
            plan.write.push((file.clone(), after.into_bytes()));
            named.push(file);
        }
    }
    for i in &mut manifest.items {
        if i.kind == Kind::BitmapImages && i.tag.as_deref() == Some(from.as_str()) {
            i.tag = Some(to.clone());
        }
    }
    let place = |file: &str| moved.iter().find(|(was, _)| was == file).map_or(file.to_owned(), |(_, now)| now.clone());
    let source = place(&source);
    let item = &mut manifest.items[index];
    item.tag = Some(to.clone());
    item.source = Some(source.clone());
    for input in &mut item.inputs {
        *input = place(input);
    }
    manifest.validate().map_err(|e| Refused(e.to_string()))?;
    let manifest_now = manifest.to_toml_over(&manifest_was).map_err(|e| Failed(e.to_string()))?;
    plan.write.push((MANIFEST_FILE.to_owned(), manifest_now.into_bytes()));
    plan.run(dir)?;
    Ok(Renamed { tag: to, source, named })
}

/// Each string in `v`.
fn strings(v: &serde_json::Value, f: &mut impl FnMut(&str)) {
    match v {
        serde_json::Value::String(s) => f(s),
        serde_json::Value::Array(all) => all.iter().for_each(|v| strings(v, f)),
        serde_json::Value::Object(all) => all.values().for_each(|v| strings(v, f)),
        _ => {}
    }
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
