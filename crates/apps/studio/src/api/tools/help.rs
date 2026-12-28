//! `help`: how a thing is done here, from the guide, the docs and the
//! methods; and `call`, which runs a method found that way.

use serde_json::{Value, json};
use studio_proto::{code, method as m, tools as list};

use super::super::{MethodDef, P, describe, err, scope};
use super::{Answer, Desk, RpcError, copy, find, gate, ids, words};

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    if let Some(name) = p.opt_str("method")? {
        return method(desk, name.strip_prefix("method:").unwrap_or(name));
    }
    if let Some(page) = p.opt_str("page")? {
        // A page is read as read reads it; a bare name is the guide's.
        let id = if page.contains(':') { page.to_owned() } else { format!("guide:{page}") };
        if !matches!(ids::parse(desk.app, &id)?, ids::Id::Guide(_) | ids::Id::Doc(_)) {
            return Err(err(code::INVALID_PARAMS, "page: guide:NAME or doc:NAME, as find answers them"));
        }
        return super::read::call(desk, &P(&json!({"id": id, "offset": p.opt_usize("offset")?.unwrap_or(0)})));
    }
    let asked = words::asked(p.opt_str("query")?.unwrap_or(""));
    if asked.is_empty() {
        let tools: Vec<Value> = list::TOOLS.iter().map(|t| json!({"tool": t.name, "for": t.title})).collect();
        let pages = desk.ask(m::GUIDE_READ, json!({}))?;
        let pages: Vec<Value> = pages["pages"].as_array().into_iter().flatten().map(|page| json!({"id": format!("guide:{}", page["id"].as_str().unwrap_or_default()), "title": page["title"]})).collect();
        return Ok(Answer::new("The tools, and the pages of the guide.", json!({"tools": tools, "pages": pages})).next("query finds what to do by plain words."));
    }
    let methods = find::methods(&desk.api.methods(), &asked, 0, 6);
    let pages = find::docs(&asked, 0, 4);
    let answer = Answer::new("What answers best.", json!({"methods": methods["rows"], "pages": pages["rows"]}));
    Ok(answer.next("help with method answers its params and an example; with page it reads one."))
}

/// All there is to say of a method before it is called.
pub(super) fn method(desk: &mut Desk, name: &str) -> Result<Answer, RpcError> {
    let methods = desk.api.methods();
    let Some(d) = methods.iter().find(|d| d.name == name) else {
        return Err(err(code::INVALID_PARAMS, format!("no method {name:?}. Near it: {}", nearest(&methods, name).join(", "))));
    };
    let mut data = describe(d);
    data["id"] = json!(format!("method:{name}"));
    let owner = match scope::chat_refusal(name) {
        Some(_) => Some(gate::Why::Verdict),
        None => gate::owners(desk.app, name, &json!({})).map(|(why, _)| why),
    };
    let next = if owner.is_some() { "It is the owner's to call: tell them what for." } else { "call runs it." };
    if let Some(why) = owner {
        data["owners"] = json!(why.word());
    }
    Ok(Answer::new("A method. A param with ? may be left out.", data).next(next))
}

/// A page of the guide as one text.
pub(super) fn guide(desk: &mut Desk, id: &str) -> Result<Answer, RpcError> {
    let page = desk.ask(m::GUIDE_READ, json!({"page": id}))?;
    let said = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let mut text = said(&page["lead"]);
    for section in page["sections"].as_array().into_iter().flatten() {
        text.push_str(&format!("\n\n## {}", said(&section["title"])));
        for line in section["lines"].as_array().into_iter().flatten() {
            text.push_str(&format!("\n- {}", said(line)));
        }
    }
    for step in page["tries"]["steps"].as_array().into_iter().flatten() {
        text.push_str(&format!("\n- {}", said(step)));
    }
    let next: Vec<String> = page["next"].as_array().into_iter().flatten().map(|id| format!("guide:{}", said(id))).collect();
    Ok(Answer::new("A page of the guide, as the owner reads it.", json!({"id": format!("guide:{id}"), "title": page["title"], "text": text, "see_also": next})))
}

/// The methods whose names are most like `name`.
pub(super) fn nearest(methods: &[MethodDef], name: &str) -> Vec<&'static str> {
    let parts: Vec<String> = name.to_lowercase().split(['.', '_', ' ']).filter(|w| !w.is_empty()).map(str::to_owned).collect();
    let mut near: Vec<(u32, &'static str)> =
        methods.iter().filter(|d| d.planned.is_none()).map(|d| (words::score(&parts, d.name, ""), d.name)).filter(|(score, _)| *score > 0).collect();
    near.sort_by_key(|(score, name)| (std::cmp::Reverse(*score), name.len()));
    near.into_iter().take(6).map(|(_, name)| name).collect()
}

/// `call`: any method by its name.
pub(super) fn run(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let method = p.str("method")?;
    if method.starts_with("tools.") {
        return Err(err(code::INVALID_PARAMS, "method: a tool is called by itself, not through call"));
    }
    copy::may_call(desk, method)?;
    let done = desk.act(method, p.get("params").cloned().unwrap_or_else(|| json!({})))?;
    if done["pending"] == true && method == m::SHELL_CAPTURE {
        return Ok(Answer { pending: Some(done["path"].clone()), ..Default::default() });
    }
    Ok(Answer::new("Done.", json!({"result": done})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;

    #[test]
    fn a_misspelt_method_names_those_near_it() {
        let methods = Api::new().methods();
        assert!(nearest(&methods, "tag.sett").iter().any(|name| name.starts_with("tag.")));
        assert_eq!(nearest(&methods, "scenario.move")[0], "scenario.move");
        assert!(nearest(&methods, "qqzzx").is_empty());
    }
}
