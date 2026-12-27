//! `check`: what Studio's checks find, worst first, by the ids the other
//! tools take.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::P;
use super::{Answer, Desk, RpcError, cut_text, more, page, paged};

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let what = p.opt_str("what")?.unwrap_or("all");
    let (offset, limit) = page(p, 20)?;
    let mut skipped = Vec::new();
    let mut rows = match what {
        "package" => package(desk, p.opt_str("id")?)?,
        "rules" => rules(desk)?,
        _ => {
            let mut params = json!({"what": what});
            if let Some(id) = p.opt_str("id")? {
                params["target"] = json!(target(id));
            }
            let ran = desk.ask(m::CHECK_RUN, params)?;
            skipped = ran["skipped"].as_array().into_iter().flatten().map(|s| json!({"what": s["area"], "why": s["why"]})).collect();
            let rows = ran["findings"].as_array().into_iter().flatten().map(|f| {
                let mut row = json!({"severity": f["severity"], "code": f["code"], "id": id_of(f["target"].as_str().unwrap_or_default()), "says": says(&f["message"])});
                if !f["path"].is_null() {
                    row["path"] = f["path"].clone();
                }
                row
            });
            rows.collect()
        }
    };
    if what == "all" && p.opt_str("id")?.is_none() {
        // With no package yet there is nothing of it to check.
        rows.extend(package(desk, None).unwrap_or_default());
    }
    let rank = |row: &Value| match row["severity"].as_str() {
        Some("error") => 0,
        Some("warning") => 1,
        _ => 2,
    };
    rows.sort_by_key(rank);
    let count = |n| rows.iter().filter(|row| rank(row) == n).count();
    let (errors, warnings, notes) = (count(0), count(1), count(2));
    let mut data = paged(rows, offset, limit);
    data["counts"] = json!({"error": errors, "warning": warnings, "note": notes});
    if !skipped.is_empty() {
        data["not_checked"] = json!(skipped);
    }
    let answer = more(Answer::new(format!("{errors} errors, {warnings} warnings and {notes} notes."), data));
    Ok(match errors + warnings {
        0 => answer,
        _ => answer.next("read the id and path of one, then change it. What was wrong before your change is not yours to mend unasked."),
    })
}

fn says(message: &Value) -> String {
    cut_text(message.as_str().unwrap_or_default(), 400)
}

/// A finding's target by the id the other tools take.
fn id_of(target: &str) -> String {
    match target.split_once(':') {
        Some(("squad", n)) if n.parse::<usize>().is_ok() => format!("squad[{n}]"),
        _ => target.to_owned(),
    }
}

/// The same the other way.
fn target(id: &str) -> String {
    match id.strip_prefix("squad[").and_then(|rest| rest.strip_suffix(']')) {
        Some(n) => format!("squad:{n}"),
        None => id.to_owned(),
    }
}

fn package(desk: &mut Desk, id: Option<&str>) -> Result<Vec<Value>, RpcError> {
    let id = id.map(|id| id.strip_prefix("package:").unwrap_or(id).to_owned()).unwrap_or_else(|| desk.app.patch_package(None));
    let read = desk.ask(m::PACKAGE_CHECK, json!({"id": id}))?;
    let found = read["findings"].as_array().into_iter().flatten().map(|f| {
        // Each keeps the package from being built as it stands.
        let mut row = json!({"severity": "error", "code": format!("package.{}", f["kind"].as_str().unwrap_or_default()), "id": format!("package:{id}"), "says": says(&f["message"])});
        for key in ["item", "file", "line"] {
            if !f[key].is_null() {
                row[key] = f[key].clone();
            }
        }
        row
    });
    Ok(found.collect())
}

/// The problems of the script that is open.
fn rules(desk: &mut Desk) -> Result<Vec<Value>, RpcError> {
    let read = desk.ask(m::RULES_GET, json!({}))?;
    let problems = read["problems"].as_array().ok_or_else(|| super::super::err(code::NO_DOCUMENT, "no rules script is open: rules.open opens one"))?;
    let rows = problems.iter().map(|f| {
        json!({"severity": f["severity"], "code": f["code"], "id": "rules", "line": f["line"], "col": f["col"], "says": says(&f["message"])})
    });
    Ok(rows.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_names_what_read_and_change_take() {
        assert_eq!(id_of("squad:3"), "squad[3]");
        assert_eq!(target("squad[3]"), "squad:3");
        for same in ["position:0/3", "vehi:objects\\vehicles\\warthog\\warthog", ""] {
            assert_eq!((id_of(same), target(same)), (same.to_owned(), same.to_owned()));
        }
    }
}
