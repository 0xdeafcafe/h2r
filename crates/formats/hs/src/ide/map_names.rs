//! Translate HaloScript parameter types into the live name index's keys.

use super::model::{DefItem, Model, Role, spelled};
use super::syntax::List;
use super::{Context, Position, Range, TextEdit};
use script_names::Name;
use std::borrow::Cow;

/// The index group for a HaloScript value type.
pub fn name_key(ty: &str) -> &str {
    match ty {
        "object" => "object_name",
        "unit" => "unit_name",
        "vehicle" => "vehicle_name",
        "weapon" => "weapon_name",
        "device" => "device_name",
        "scenery" => "scenery_name",
        "sound" => "tag:snd!",
        "effect" => "tag:effe",
        "damage" | "damage_effect" => "tag:jpt!",
        "looping_sound" => "tag:lsnd",
        "animation_graph" => "tag:jmad",
        "object_definition" => "rules:tag",
        "bitmap" => "tag:bitm",
        "shader" => "tag:shad",
        "render model" => "tag:mode",
        "structure definition" => "tag:sbsp",
        "lightmap definition" => "tag:ltmp",
        "style" => "tag:styl",
        _ => ty,
    }
}

/// A graph's animation names are a subset of the level's string IDs.
pub fn animation_key(graph: &str) -> String {
    format!("animation:{}", graph.replace('\\', "/").to_lowercase())
}

pub(crate) fn argument_key(
    m: &Model<'_>,
    list: &List,
    params: &[String],
    arg: usize,
) -> Option<String> {
    let ty = params.get(arg)?;
    let index = m.ctx.name_index.as_ref();
    let head = list.items.first().and_then(|n| n.atom(m.src));
    let specialised = match (head, arg, ty.as_str()) {
        (
            Some("ai_play_line" | "ai_play_line_at_player" | "ai_play_line_on_object"),
            1,
            "string_id",
        ) => Some("ai_line"),
        (Some("ai_scene"), 0, "string_id") => Some("mission_scene"),
        (Some("objectives_show_up_to" | "objectives_finish_up_to"), 0, "long") => Some("objective"),
        _ => None,
    };
    if let Some(key) = specialised
        && index.is_some_and(|i| {
            i.groups()
                .any(|(group, rows)| group == key && !rows.is_empty())
        })
    {
        return Some(key.to_owned());
    }
    if ty == "string_id"
        && let Some(graph) = arg
            .checked_sub(1)
            .filter(|&i| params[i] == "animation_graph")
        && let Some(n) = list.items.get(graph + 1).and_then(|n| spelled(m.src, n))
        && let Some(index) = index
    {
        let key = animation_key(n);
        if index.has_kind(&key) || index.groups().any(|(group, _)| group == key) {
            return Some(key);
        }
    }
    Some(name_key(ty).to_owned())
}

pub(crate) fn find<'a>(ctx: &'a Context, key: &str, name: &str) -> Option<&'a Name> {
    let index = ctx.name_index.as_ref()?;
    index.get(key, name).or_else(|| {
        (key.starts_with("tag:") || key == "rules:tag")
            .then(|| name.replace('\\', "/"))
            .and_then(|path| index.get(key, &path))
    })
}

/// Resolve a name as the compiler's requested literal source type. An
/// object name is queried separately from the live handle it converts to.
pub fn literal_value(index: &script_names::Index, ty: &str, spelling: &str) -> Option<u32> {
    let key = name_key(ty);
    if key.ends_with("_name") && key != ty {
        return None;
    }
    let path;
    let lookup = if key.starts_with("tag:") || key == "rules:tag" {
        path = spelling.replace('\\', "/");
        &path
    } else {
        spelling
    };
    index.get(key, lookup)?.value
}

/// The HaloScript source spelling, quoted and escaped when a name requires it.
pub fn spell_name(name: &str) -> Cow<'_, str> {
    if name
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | ';' | '"'))
    {
        return Cow::Owned(format!(
            "\"{}\"",
            name.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    Cow::Borrowed(name)
}

/// The live level entry at the caret, including its definition.
pub fn map_name_at(src: &str, pos: Position, ctx: &Context) -> Option<Name> {
    let model = Model::new(src, ctx);
    let occ = model.occ_at(model.lines.offset(pos))?;
    let key = occ.name_key.as_deref()?;
    find(ctx, key, model.occ_name(occ)).cloned()
}

/// Update references to a renamed level entry. The type and, for squad
/// starts, the qualified spelling distinguish these from unrelated words.
pub fn rename_level_name(
    src: &str,
    ctx: &Context,
    ty: &str,
    old: &str,
    new: &str,
) -> Vec<TextEdit> {
    let key = name_key(ty);
    let model = Model::new(src, ctx);
    model
        .occs
        .iter()
        .filter_map(|occ| {
            if occ.name_key.as_deref() != Some(key) {
                return None;
            }
            let name = model.occ_name(occ);
            let suffix = if name.eq_ignore_ascii_case(old) {
                ""
            } else if key == "ai"
                && let Some((squad, _)) = name.split_once('/')
                && squad.eq_ignore_ascii_case(old)
            {
                &name[squad.len()..]
            } else {
                return None;
            };
            let spelling = format!("{new}{suffix}");
            let range = Range {
                start: model.lines.position(occ.start),
                end: model.lines.position(occ.end),
            };
            Some(TextEdit {
                range,
                new_text: spell_name(&spelling).into_owned(),
            })
        })
        .collect()
}

/// The places that name a script (or, `global`, a global) called `old`: its
/// own definition, its calls and what holds it. A line of text and a thing
/// of the level by the same name are none.
pub fn rename_definition(src: &str, ctx: &Context, global: bool, old: &str, new: &str) -> Vec<TextEdit> {
    let model = Model::new(src, ctx);
    let of = |d: usize, is: DefItem| model.defs[d].item == is && model.defs[d].name == old;
    model
        .occs
        .iter()
        .filter(|occ| match &occ.role {
            Role::DefName(d) => of(*d, if global { DefItem::Global } else { DefItem::Script }),
            Role::GlobalRef(d) => global && of(*d, DefItem::Global),
            Role::CallScript(d) | Role::ScriptRef(d) => !global && of(*d, DefItem::Script),
            Role::Name(ty) => !global && matches!(ty.as_str(), "script" | "ai_command_script") && model.occ_name(occ) == old,
            _ => false,
        })
        .map(|occ| TextEdit {
            range: Range { start: model.lines.position(occ.start), end: model.lines.position(occ.end) },
            new_text: new.to_owned(),
        })
        .collect()
}
