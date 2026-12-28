//! Which package saves go to, which are on and the order they load in: the
//! files beside the packages, `target.txt` and `set.toml`.

use std::path::Path;

use content::package::ALWAYS_ON;
use hostfs as fs;
use serde_json::{Value, json};

use super::files::Refusal::{Failed, Params, Refused};
use super::files::{Res, known, ordered, root, set_file, write_set_file};

/// The edit target's file under `<data>/packages/`: the package id and a
/// newline.
pub const TARGET_FILE: &str = "target.txt";

/// The edit target's id as the file holds it, whether or not it is still a
/// package.
pub fn target_id(data: &Path) -> Option<String> {
    let text = fs::read_to_string(root(data).join(TARGET_FILE)).ok()?;
    let id = text.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

/// The edit target when it is a package under `<data>/packages/`.
pub fn target(data: &Path) -> Option<String> {
    let id = target_id(data)?;
    known(data)
        .get(&id)
        .is_some_and(|(_, d)| d.is_some())
        .then_some(id)
}

/// `package.target`: read the edit target, set it to the local package `id`,
/// or clear it.
pub fn edit_target(data: &Path, id: Option<&str>, clear: bool) -> Res {
    let file = root(data).join(TARGET_FILE);
    if clear && id.is_some() {
        return Err(Params("pass an id or clear, not both".into()));
    }
    if clear {
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Failed(format!("{}: {e}", file.display()))),
        }
    } else if let Some(id) = id {
        let k = known(data);
        k.local(id)?;
        fs::create_dir_all(root(data)).map_err(|e| Failed(e.to_string()))?;
        fs::write(&file, format!("{id}\n"))
            .map_err(|e| Failed(format!("{}: {e}", file.display())))?;
    }
    let k = known(data);
    let held = target_id(data);
    Ok(match held {
        Some(id) => match k.get(&id) {
            Some((l, Some(d))) => json!({
                "target": id,
                "name": l.package.manifest.package.name,
                "dir": d.display().to_string(),
            }),
            _ => json!({
                "target": null,
                "stale": id,
                "why": format!("{TARGET_FILE} names {id:?}, which is not a package under <data>/packages/"),
            }),
        },
        None => json!({ "target": null }),
    })
}

/// `package.enable`: switch a package on or off in `set.toml`. An always-on
/// package is refused by name. The result lists the packages the change
/// leaves out because they `require` this one.
pub fn enable(data: &Path, id: &str, on: bool) -> Res {
    if !on && ALWAYS_ON.contains(&id) {
        return Err(Refused(
            content::package::SetError::AlwaysOn(id.to_owned()).to_string(),
        ));
    }
    let k = known(data);
    k.need(id)?;
    let mut file = set_file(data)?;
    file.off.retain(|n| n != id);
    if !on {
        file.off.push(id.to_owned());
    }
    let set = ordered(&k, &file)?;
    write_set_file(data, &file)?;
    let left_out: Vec<Value> = set
        .problems
        .iter()
        .map(|p| json!({ "package": p.package(), "why": p.to_string() }))
        .collect();
    Ok(json!({
        "id": id,
        "on": on,
        "off": file.off,
        "left_out": left_out,
        "order": set.loaded.iter().map(|p| p.name()).collect::<Vec<_>>(),
    }))
}

/// `package.order`: the user's load order, first to load first. It breaks
/// ties the dependencies leave. An order that puts a package before one it
/// `requires` (or follows with `after`) is refused naming both.
pub fn order(data: &Path, ids: &[String]) -> Res {
    let k = known(data);
    for (i, id) in ids.iter().enumerate() {
        k.need(id)?;
        if ids[..i].contains(id) {
            return Err(Params(format!("ids: {id:?} is listed twice")));
        }
    }
    let at = |n: &str| ids.iter().position(|i| i == n);
    for id in ids {
        let h = &k.need(id)?.0.package.manifest.package;
        for (list, word) in [(&h.requires, "requires"), (&h.after, "follows")] {
            for dep in list {
                if let (Some(me), Some(them)) = (at(id), at(dep))
                    && them > me
                {
                    return Err(Refused(format!(
                        "package {id:?} {word} {dep:?}, so {dep:?} must come before it in the order"
                    )));
                }
            }
        }
    }
    let mut file = set_file(data)?;
    file.order = ids.to_vec();
    let set = ordered(&k, &file)?;
    write_set_file(data, &file)?;
    Ok(json!({
        "order": ids,
        "loaded": set.loaded.iter().map(|p| p.name()).collect::<Vec<_>>(),
        "left_out": set.problems.iter().map(|p| json!({
            "package": p.package(), "why": p.to_string(),
        })).collect::<Vec<_>>(),
    }))
}
