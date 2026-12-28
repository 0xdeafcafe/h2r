//! Proof walks for the asset editors. UI input makes every edit; the
//! readers below only locate fixtures and verify what the UI produced.
use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use map::{FourCC, TagId};
use serde_json::json;

use super::{
    Run, Step, Walk,
    picture::{Picture, Rect},
    walk,
    world::point,
};
use crate::app::{Doc, package_doc, tag_api, tag_structure};

mod film_and_text;
mod sounds;
mod shape;
mod effects;
mod field_pictures;
mod globals;
mod pictures;
mod materials;
mod models;
mod seat_shapes;
mod wrap;

const LEVEL: &str = "beavercreek";
const PACKAGE: &str = "scratch";
const SNIPER: &str = r"objects\weapons\rifle\sniper_rifle\sniper_rifle";
const GLOBALS: &str = r"globals\globals";
const METAL: &str = r"effects\decals\bullet_holes\metal";
const BITMAP: &str = r"objects\weapons\grenade\frag_grenade\bitmaps\frag_grenade";
const MATERIAL: &str = r"objects\weapons\grenade\frag_grenade\shaders\frag_metal";
const SOUND: &str = r"sound\weapons\plasma_pistol\fire";

fn open_level(run: &mut Run) -> Result<Walk<'_>> {
    let mut w = run.open_with_world(false)?;
    w.step("level", |w| {
        w.choose_level(LEVEL)?;
        w.until("level tags", |w| {
            w.app.tags.is_open() && w.app.tags.tags().iter().any(|t| t.name == GLOBALS)
        })
    });
    Ok(w)
}

/// Lists and names can grow. It is on unless the settings say otherwise,
/// and the command turns it over.
fn allow_growth(w: &mut Walk<'_>) -> Result<()> {
    if !w.app.session.allow_growth() {
        command(w, ">Allow growing full blocks")?;
    }
    ensure!(w.app.session.allow_growth(), "full blocks still cannot grow");
    Ok(())
}

fn command(w: &mut Walk<'_>, query: &str) -> Result<()> {
    w.shortcut(Key::K, false)?;
    w.input(Step::Type(query.into()))?;
    w.key(Key::Enter)?;
    w.until(query, |w| !w.app.dialog_open("command-bar"))
}

fn tag(w: &mut Walk<'_>, group: [u8; 4], path: &str) -> Result<TagId> {
    let level = w.app.session.map_name().context("no level")?.to_owned();
    let id = w
        .app
        .tags
        .tags()
        .iter()
        .find(|t| t.group == FourCC(group) && t.name == path)
        .with_context(|| format!("no {path} on {level}"))?
        .id;
    let group = std::str::from_utf8(&group)?.trim_end();
    command(w, &format!("# in:{level} group:{group} {path}"))?;
    ensure!(w.app.shown_tags().selected == Some(id), "search opened another tag");
    // Command search first inspects the tag in Disc. Give the editor its
    // own document so Save and the undo menu belong to the tag.
    let doc = Doc::Tag(id);
    if w.app.front_doc() != Some(doc) {
        w.click("##tag-head-more")?;
        w.click("###menu-tag-act-new-tab")?;
        w.click(&format!("##document-tabs>###document-{doc:?}"))?;
    }
    ensure!(w.app.visible_doc() == Some(doc), "{path} has no document in front");
    Ok(id)
}

fn form(w: &mut Walk<'_>) -> Result<()> {
    if w.h.scene.find("##field-search").is_ok() {
        return Ok(());
    }
    w.click("##tag-head-more")?;
    w.click("###menu-tag-act-as-data")?;
    w.h.scene.find("##field-search")?;
    Ok(())
}

fn inspect(w: &mut Walk<'_>, path: &str) -> Result<()> {
    command(w, &format!(":{path}"))
}

fn input_bytes(w: &Walk<'_>, tag: TagId, path: &str) -> Result<Vec<u8>> {
    let doc = w.app.shown_tags();
    let (at, _, field) = tag_api::resolve(doc, tag, path).map_err(anyhow::Error::msg)?;
    doc.read(tag, at + field.offset, field.kind.width())
        .with_context(|| format!("unreadable {path}"))
}

fn drag(w: &mut Walk<'_>, from: [f32; 2], to: [f32; 2]) -> Result<()> {
    w.input(Step::Move(point(from)))?;
    w.input(Step::Down)?;
    let moved = w.input(Step::Move(point(to)));
    let up = w.input(Step::Up);
    moved.and(up)
}

fn edit_box(w: &mut Walk<'_>, target: &str, text: &str) -> Result<()> {
    w.click(target)?;
    w.shortcut(Key::A, false)?;
    w.input(Step::Type(text.into()))?;
    w.key(Key::Enter)
}

fn game(w: &Walk<'_>, asset: &str, expect: &str) -> Result<()> {
    let mut calls = vec![json!(["packages.list", {}]), json!(["maps.list", {}])];
    let patch = package_doc::kept_map_patch(&w.app.data_root(), PACKAGE, LEVEL).map_err(|why| anyhow!("{why}"))?;
    let map_id = patch.map(|(base, patch)| {
        let mut map = content::Manifest::retail(LEVEL, base);
        map.patches.push(content::manifest::Layer {
            file: "geometry.bps".into(),
            sha256: content_hash::Sha256::of(&patch),
        });
        map.map_id().to_string()
    });
    if let Some(id) = &map_id {
        calls.push(json!(["maps.load", {"map_id": id}]));
    }
    calls.push(json!(["session.wait", {"until":{"phase":"gameplay","map_ticks":30},"timeout_ms":120000}]));
    calls.push(json!(["edit.tags", {"name": asset, "limit": 16}]));
    if asset == SOUND {
        calls.push(json!(["audio.play", {"sound": asset}]));
        calls.push(json!(["audio.voices", {}]));
    } else {
        calls.push(json!(["render.capture", {}]));
    }
    w.hand_over(PACKAGE, json!({
        "level": LEVEL, "asset": asset, "package": "packages/scratch",
        "map_id": map_id,
        "launch": "Start h2 play with the same disc, --offline and --data pointing to this game folder. Start at the menu for maps.load, or launch on Beaver Creek when no map_id is listed.",
        "expect": expect,
        "verify": "Verify the package is active and gameplay is on Beaver Creek or its patched alias before inspecting the asset.",
        "calls": calls
    }))
}

fn rect(w: &Walk<'_>, target: &str) -> Result<Rect> {
    Ok(w.h.scene.find(target)?.0)
}

fn center([l, t, r, b]: Rect) -> [f32; 2] {
    [(l + r) * 0.5, (t + b) * 0.5]
}

fn part([l, t, r, b]: Rect, x: f32, y: f32) -> [f32; 2] {
    [l + x * (r - l), t + y * (b - t)]
}

fn stage_change(w: &Walk<'_>, before: &Option<Picture>, stage: &str) -> Result<()> {
    let field = rect(w, stage)?;
    let [l, t] = part(field, 0.06, 0.06);
    let [r, b] = part(field, 0.94, 0.94);
    w.compare(before, field, [l, t, r, b], true)
}

fn check_bytes(w: &Walk<'_>, id: TagId, path: &str, want: &[u8]) -> Result<()> {
    ensure!(input_bytes(w, id, path)? == want, "unexpected value in {path}");
    Ok(())
}

/// Keep the edited field and a control field from the same tag. The
/// control field detects writes targeting the wrong row or list entry.
#[derive(Clone, Debug)]
struct Values {
    edit: Vec<u8>,
    control: Vec<u8>,
}

impl Values {
    fn read(w: &Walk<'_>, id: TagId, path: &str, control: &str) -> Result<Self> {
        Ok(Self {
            edit: input_bytes(w, id, path)?,
            control: input_bytes(w, id, control)?,
        })
    }

    fn check(&self, w: &Walk<'_>, id: TagId, path: &str, control: &str) -> Result<()> {
        check_bytes(w, id, path, &self.edit)?;
        check_bytes(w, id, control, &self.control)
    }
}

/// Pick a short top-level list by its second row, then the previous entry
/// with Up, as the list has the keys. The entry is displayed to the right.
fn short_list(w: &mut Walk<'_>, id: TagId) -> Result<()> {
    let path = "first_person";
    let list = tag_structure::list(&w.app.tags, id, path).map_err(anyhow::Error::msg)?;
    ensure!(list.count == 2, "expected the two first-person entries");
    inspect(w, path)?;
    let list_id = format!("list-{:x}-{:x}", id.0, list.pair);
    if !w.app.tag_fields.form.is_open(id, path) {
        w.click(&format!("###{list_id}"))?;
    }
    let row = format!("###{list_id}-1");
    w.reveal("##tag-form", &row)?;
    w.click(&row)?;
    ensure!(
        w.app.tag_fields.form.element(id, path) == 1,
        "mouse did not pick the second entry"
    );
    let [_, _, list_right, _] = rect(w, &row)?;
    let fields = format!("###{path}[1].");
    let [field_left, _, _, _] = w.h.scene.items.iter()
        .find(|item| item.label.contains(&fields) && item.label.ends_with("-name"))
        .context("the second entry shows no field")?
        .rect;
    ensure!(
        list_right <= field_left,
        "the fields do not stand to the right of the list"
    );
    w.key(Key::UpArrow)?;
    ensure!(
        w.app.tag_fields.form.element(id, path) == 0,
        "Up did not pick the first entry"
    );
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn tag_form_and_short_list() -> Result<()> {
    const FIELD: &str = "bounding_radius";
    const CONTROL: &str = "bounding_offset";
    walk("assets-tag-form", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-form", |w| {
            id = tag(w, *b"weap", SNIPER)?;
            form(w)
        });
        w.step("side-by-side", |w| short_list(w, id));
        w.step("find-radius", |w| inspect(w, FIELD));
        let before = Values::read(&w, id, FIELD, CONTROL)?;
        let original = w.last.clone();
        let row = rect(&w, "###bounding_radius-name")?;
        let field = w.app.tag_views.live.drawn.form.context("missing form bounds")?;
        let edit = [row[0], row[1] - 3.0, field[2] - 4.0, row[3] + 3.0];
        w.step("scrub-radius", |w| {
            with_probe(w, &["##v-0"], |w| {
                let from = value_control(w, FIELD, "##v-0")?;
                let [x, y] = center(rect(w, &from)?);
                drag(w, [x, y], [x + 16., y])
            })?;
            ensure!(input_bytes(w, id, FIELD)? != before.edit, "radius did not scrub");
            check_bytes(w, id, CONTROL, &before.control)
        });
        w.step("radius-picture", |w| w.compare(&original, field, edit, true));
        w.step("keyboard-radius", |w| {
            inspect(w, FIELD)?;
            with_probe(w, &["##v-0"], |w| {
                edit_box(w, &value_control(w, FIELD, "##v-0")?, "2.5")
            })?;
            check_bytes(w, id, FIELD, &2.5f32.to_le_bytes())
        });
        let saved = Values::read(&w, id, FIELD, CONTROL)?;
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                input_bytes(w, id, FIELD)? != saved.edit,
                "Undo did not take away the typed radius"
            );
            check_bytes(w, id, CONTROL, &before.control)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"weap", SNIPER)?;
            form(w)?;
            inspect(w, FIELD)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("game", |w| {
            game(
                w,
                SNIPER,
                "The sniper rifle uses the saved bounding radius and its bounding offset is unchanged.",
            )
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn tag_form_searches_a_long_list() -> Result<()> {
    const PATH: &str = "materials";
    let count = |w: &Walk<'_>, id| {
        tag_structure::list(&w.app.tags, id, PATH)
            .map(|list| list.count)
            .map_err(anyhow::Error::msg)
    };
    walk("assets-long-list", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        let mut original = 0;
        let mut block = String::new();
        w.step("pick-material", |w| {
            id = tag(w, *b"matg", GLOBALS)?;
            form(w)?;
            let list = tag_structure::list(&w.app.tags, id, PATH).map_err(anyhow::Error::msg)?;
            original = list.count;
            ensure!(list.count > 40, "Globals has only {} materials", list.count);
            block = format!("list-{:x}-{:x}", id.0, list.pair);
            inspect(w, PATH)?;
            let face = format!("###{block}-pick");
            w.click(&face)?;
            w.input(Step::Type((list.count - 1).to_string()))?;
            w.key(Key::Enter)?;
            ensure!(
                w.app.tag_fields.form.element(id, PATH) == list.count - 1,
                "Return did not pick the last material"
            );
            ensure!(
                w.h.scene.find(&format!("###{block}-0")).is_err(),
                "long rows stayed under the title"
            );
            w.key(Key::Enter)?;
            w.input(Step::Type("1".into()))?;
            w.click(&format!("###{block}-1"))?;
            ensure!(
                w.app.tag_fields.form.element(id, PATH) == 1,
                "a mouse pick addressed the wrong material"
            );
            Ok(())
        });
        w.step("append-material", |w| {
            allow_growth(w)?;
            w.click(&format!("##{block}-tool-0"))?;
            ensure!(count(w, id)? == original + 1, "Add did not append one material");
            Ok(())
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(count(w, id)? == original, "Undo did not remove the appended material");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(
                count(w, id)? == original + 1,
                "Redo did not restore the appended material"
            );
            Ok(())
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"matg", GLOBALS)?;
            form(w)?;
            inspect(w, PATH)?;
            ensure!(count(w, id)? == original + 1, "the added material did not reopen");
            Ok(())
        });
        w.step("game", |w| {
            game(
                w,
                GLOBALS,
                "Globals has one material appended and existing material indices still resolve.",
            )
        });
        Ok(())
    })
}

fn with_probe<T>(w: &mut Walk<'_>, names: &[&str], act: impl FnOnce(&mut Walk<'_>) -> Result<T>) -> Result<T> {
    crate::probe::want(names.iter().map(|name| (*name).to_owned()).collect());
    let done = w.input(Step::Wait(2)).and_then(|()| act(w));
    crate::probe::want(Vec::new());
    done
}

fn form_path(w: &Walk<'_>, tag: TagId, matching: impl Fn(&tags::registry::Field) -> bool) -> Result<String> {
    let layout = w.app.tags.layout(tag).context("no tag layout")?;
    let field = layout
        .fields
        .iter()
        .find(|f| matching(f))
        .context("no suitable field in the retail tag")?;
    Ok(tag_api::step_name(layout, field))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn tag_flags_toggle_and_reopen() -> Result<()> {
    use tags::registry::Kind;

    walk("assets-flags", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        let mut path = String::new();
        w.step("find-flags", |w| {
            id = tag(w, *b"weap", SNIPER)?;
            form(w)?;
            path = form_path(w, id, |f| matches!(&f.kind, Kind::Flags { bits, .. } if bits.iter().filter(|n| !n.is_empty() && *n != "_").count() > 2))?;
            inspect(w, &path)
        });
        let (at, _, f) = tag_api::resolve(&w.app.tags, id, &path).map_err(anyhow::Error::msg)?;
        let Kind::Flags { bits, .. } = f.kind else {
            return Err(anyhow!("not a flag word"));
        };
        let bit = bits
            .iter()
            .position(|name| !name.is_empty() && name != "_")
            .context("no named flag")?;
        let flag = format!("###flags-{:x}-{bit}", at + f.offset);
        let before = input_bytes(&w, id, &path)?;
        let mut toggled = before.clone();
        toggled[bit / 8] ^= 1 << (bit % 8);
        w.step("mouse-switch", |w| {
            w.click(&flag)?;
            check_bytes(w, id, &path, &toggled)
        });
        w.step("keyboard-switch", |w| {
            inspect(w, &path)?;
            w.key(Key::Space)?;
            check_bytes(w, id, &path, &before)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            check_bytes(w, id, &path, &toggled)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            check_bytes(w, id, &path, &before)
        });
        w.step("keep-toggled", |w| {
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::S, false)
        });
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"weap", SNIPER)?;
            form(w)?;
            inspect(w, &path)?;
            check_bytes(w, id, &path, &toggled)
        });
        w.step("game", |w| {
            game(w, SNIPER, &format!("Only flag bit {bit} of {path} is inverted."))
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn vehicle_seat_row_reports_camera_and_weapon_flags() -> Result<()> {
    fn open_driver(w: &mut Walk<'_>) -> Result<TagId> {
        let id = tag(w, *b"vehi", WARTHOG)?;
        form(w)?;
        inspect(w, "seats")?;
        let seats = tag_structure::list(&w.app.tags, id, "seats").map_err(anyhow::Error::msg)?;
        ensure!(seats.count >= 2, "the Warthog has no driver and passenger list");
        let list = format!("list-{:x}-{:x}", id.0, seats.pair);
        if !w.app.tag_fields.form.is_open(id, "seats") {
            w.click(&format!("###{list}"))?;
        }
        let row = format!("###{list}-0");
        w.reveal("##tag-form", &row)?;
        w.click(&row)?;
        ensure!(w.app.tag_fields.form.element(id, "seats") == 0, "the driver was not selected");
        Ok(id)
    }

    const FLAGS: &str = "seats[0].flags";
    const PASSENGER: &str = "seats[1].flags";
    walk("assets-seat-facts", |run| {
        let mut w = run.open_with_world(false)?;
        w.level("coagulation");
        let mut id = TagId::NULL;
        w.step("driver-seat", |w| {
            id = open_driver(w)?;
            w.words("##tag-form", "third person");
            w.words("##tag-form", "allows weapons");
            Ok(())
        });
        w.step("find-and-go-to-seat", |w| {
            let seats = tag_structure::list(&w.app.tags, id, "seats").map_err(anyhow::Error::msg)?;
            let list = format!("list-{:x}-{:x}", id.0, seats.pair);
            let (at, _, label) = tag_api::resolve(&w.app.tags, id, "seats[1].label").map_err(anyhow::Error::msg)?;
            let label = tag_api::value(&w.app.tags, id, at, &label);
            let name = label.as_str().context("the second seat has no label")?;
            let before = w.app.tags.rev();
            if seats.count > 4 {
                let all = format!("###{list}-all");
                w.reveal("##tag-form", &all)?;
                w.click(&all)?;
                let fifth = format!("###{list}-4");
                w.until("fifth seat", |w| w.h.scene.find(&fifth).is_ok())?;
            }
            let find = format!("##{list}-find");
            w.reveal("##tag-form", &find)?;
            w.click(&find)?;
            w.input(Step::Type(name.to_owned()))?;
            let second = format!("###{list}-1");
            w.until("only matching seat rows", |w| w.h.scene.find(&second).is_ok()
                && w.h.scene.find(&format!("###{list}-0")).is_err())?;
            w.click(&second)?;
            ensure!(w.app.tag_fields.form.element(id, "seats") == 1, "the search result did not select the passenger");
            let go = format!("##{list}-number");
            w.reveal("##tag-form", &go)?;
            edit_box(w, &go, "0")?;
            ensure!(w.app.tag_fields.form.element(id, "seats") == 0, "Go to did not return to the driver");
            ensure!(w.app.tags.rev() == before, "list navigation edited the tag");
            Ok(())
        });
        let was = Values::read(&w, id, FLAGS, PASSENGER)?;
        let (at, _, field) = tag_api::resolve(&w.app.tags, id, FLAGS).map_err(anyhow::Error::msg)?;
        let tags::registry::Kind::Flags { bits, .. } = &field.kind else { return Err(anyhow!("the seat has no flags")) };
        let bit = bits.iter().position(|name| name == "third_person_camera").context("no third person camera flag")?;
        let widget = format!("###flags-{:x}-{bit}", at + field.offset);
        let fold = format!("###flags-{:x}-fold", at + field.offset);
        let mut wanted = was.clone();
        ensure!(wanted.edit[bit / 8] & (1 << (bit % 8)) != 0, "the driver starts without its third person camera");
        wanted.edit[bit / 8] ^= 1 << (bit % 8);
        w.step("toggle-camera", |w| {
            inspect(w, FLAGS)?;
            if w.h.scene.find(&widget).is_err() {
                w.reveal("##tag-form", &fold)?;
                w.click(&fold)?;
            }
            w.reveal("##tag-form", &widget)?;
            w.click(&widget)?;
            wanted.check(w, id, FLAGS, PASSENGER)
        });
        w.step("undo-redo-save", |w| {
            w.shortcut(Key::Z, false)?;
            was.check(w, id, FLAGS, PASSENGER)?;
            w.shortcut(Key::Z, true)?;
            wanted.check(w, id, FLAGS, PASSENGER)?;
            w.shortcut(Key::S, false)
        });
        drop(w);
        let mut w = run.open_with_world(false)?;
        w.level("coagulation");
        w.step("reopened", |w| {
            let id = open_driver(w)?;
            wanted.check(w, id, FLAGS, PASSENGER)
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn tag_string_id_picks_a_name_and_keeps_it() -> Result<()> {
    use tags::registry::Kind;

    walk("assets-string-id", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        let mut path = String::new();
        w.step("find-string-id", |w| {
            id = tag(w, *b"weap", SNIPER)?;
            form(w)?;
            path = form_path(w, id, |f| {
                f.name.contains("message") && matches!(&f.kind, Kind::StringId)
            })?;
            inspect(w, &path)
        });
        let before = input_bytes(&w, id, &path)?;
        let names = ["default", "none", "body", "head"];
        let known: Vec<_> = names
            .into_iter()
            .filter_map(|name| {
                let bytes = w.app.tags.string_id(name)?.to_le_bytes();
                (before != bytes).then_some((name, bytes))
            })
            .collect();
        let [(first, first_id), (second, second_id), ..] = known.as_slice() else {
            return Err(anyhow!("need two different strings already on the disc"));
        };
        w.step("mouse-pick", |w| {
            with_probe(w, &["##v"], |w| {
                w.click(&value_control(w, &path, "##v")?)?;
                w.shortcut(Key::A, false)?;
                w.input(Step::Type((*first).into()))?;
                w.click(&format!("{first}###string-"))
            })?;
            check_bytes(w, id, &path, first_id)
        });
        w.step("keyboard-pick", |w| {
            with_probe(w, &["##v"], |w| edit_box(w, &value_control(w, &path, "##v")?, second))?;
            check_bytes(w, id, &path, second_id)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            check_bytes(w, id, &path, first_id)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            check_bytes(w, id, &path, second_id)
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"weap", SNIPER)?;
            form(w)?;
            inspect(w, &path)?;
            check_bytes(w, id, &path, second_id)
        });
        w.step("game", |w| {
            game(w, SNIPER, &format!("The edited {path} field resolves to {second}."))
        });
        Ok(())
    })
}

fn bitmap_pixels(w: &Walk<'_>) -> Result<Vec<u8>> {
    Ok(w.app.pixels.doc.as_ref().context("no picture document")?.composite())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn picture_paints_a_patch_and_keeps_its_layers() -> Result<()> {
    const SHEET: &str = "###picture-sheet";
    walk("assets-picture", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-picture", |w| {
            id = tag(w, *b"bitm", BITMAP)?;
            w.until("paintable picture", |w| {
                w.app.pixels.doc.is_some() && w.h.scene.find(SHEET).is_ok()
            })?;
            // Over the picture the pointer shows the brush in its colour.
            w.input(Step::Move("##studio-bar>##bar-maps".into()))
        });
        let field = rect(&w, SHEET)?;
        let [x, y] = center(field);
        let edit = [x - 96., y - 74., x + 96., y + 74.];
        let reference = w.last.clone();
        let before = bitmap_pixels(&w)?;
        w.step("brush-by-mouse", |w| {
            w.click("##picture-brush")?;
            drag(w, [x - 30., y - 22.], [x + 30., y - 22.])?;
            w.input(Step::Move("##studio-bar>##bar-maps".into()))?;
            ensure!(
                w.app.picture_dirty(id) && bitmap_pixels(w)? != before,
                "the mouse stroke did not reach the picture"
            );
            w.input(Step::Wait(2))?;
            w.words("", "1 layer of yours");
            Ok(())
        });
        let mouse = bitmap_pixels(&w)?;
        w.step("mouse-picture", |w| w.compare(&reference, field, edit, true));
        w.step("brush-by-key", |w| {
            w.key(Key::V)?;
            w.key(Key::B)?;
            drag(w, [x - 30., y + 22.], [x + 30., y + 22.])?;
            w.input(Step::Move("##studio-bar>##bar-maps".into()))?;
            ensure!(bitmap_pixels(w)? != mouse, "B did not bring back the brush");
            Ok(())
        });
        let painted = bitmap_pixels(&w)?;
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(bitmap_pixels(w)? == mouse, "Undo did not take back just one stroke");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(bitmap_pixels(w)? == painted, "Redo did not restore the second stroke");
            Ok(())
        });
        let finished = w.last.clone();
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            ensure!(!w.app.picture_dirty(id), "Picture is still unsaved");
            Ok(())
        });
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            tag(w, *b"bitm", BITMAP)?;
            w.until("painted picture", |w| {
                w.app.pixels.doc.is_some() && w.h.scene.find(SHEET).is_ok()
            })?;
            ensure!(
                bitmap_pixels(w)? == painted,
                "reopened picture lost one or both strokes"
            );
            w.input(Step::Move("##studio-bar>##bar-maps".into()))
        });
        w.step("retained-picture", |w| {
            ensure!(rect(w, SHEET)? == field, "the canvas moved on reopen");
            w.compare(&finished, field, edit, false)
        });
        w.step("game", |w| {
            game(
                w,
                BITMAP,
                "The frag grenade texture shows the two painted lines on its model.",
            )
        });
        Ok(())
    })
}

fn sound_mix<'a>(w: &'a Walk<'_>) -> Result<&'a crate::app::mixes::Mix> {
    let Some(Doc::Sound(id)) = w.app.front_doc() else {
        return Err(anyhow!("no sound mix in front"));
    };
    w.app.mixes.get(id).map_err(anyhow::Error::msg)
}

/// The first clip of the mix, as the timeline has it: its id is the mix's.
fn mix_clip(w: &Walk<'_>) -> Result<String> {
    let clip = sound_mix(w)?.project().tracks.first().and_then(|track| track.clips.first()).context("no clip")?;
    Ok(format!("###sound-clip-{}", clip.id))
}

fn fades(w: &Walk<'_>) -> Result<[u64; 2]> {
    let clip = sound_mix(w)?
        .project()
        .tracks
        .first()
        .and_then(|track| track.clips.first())
        .context("no clip")?;
    Ok([clip.fade_in.len, clip.fade_out.len])
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn sound_fades_a_retail_take() -> Result<()> {
    walk("assets-sound", |run| {
        let mut w = open_level(run)?;
        w.step("open-wave", |w| {
            w.app.audition.headless = true;
            tag(w, *b"snd!", SOUND)?;
            w.until("take waveform", |w| w.h.scene.find("###sound-wave-clip-1").is_ok())
        });
        w.step("fade-in", |w| {
            w.click("tools-sound>###sound-rise")?;
            w.until("mix", |w| sound_mix(w).is_ok())?;
            let [rise, fall] = fades(w)?;
            ensure!(rise > 0 && fall == 0, "wrong initial fades");
            Ok(())
        });
        let first = fades(&w)?;
        w.step("select-clip", |w| {
            let track = rect(w, &mix_clip(w)?)?;
            w.click(&point(center(track)))
        });
        let reference = w.last.clone();
        w.step("fade-out-by-key", |w| {
            w.key(Key::RightBracket)?;
            let [rise, fall] = fades(w)?;
            ensure!(
                rise == first[0] && fall > 0,
                "the bracket did not fade out the same clip"
            );
            Ok(())
        });
        let both = fades(&w)?;
        w.step("fade-picture", |w| {
            let field = rect(w, "win:screen-sound")?;
            let clip = rect(w, &mix_clip(w)?)?;
            w.compare(&reference, field, clip, true)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(fades(w)? == first, "fade-out did not undo");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(fades(w)? == both, "fade-out did not redo");
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            ensure!(!sound_mix(w)?.is_changed(), "the mix is still unsaved");
            Ok(())
        });
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            w.app.audition.headless = true;
            tag(w, *b"snd!", SOUND)?;
            w.until("take waveform", |w| w.h.scene.find("###sound-wave-clip-1").is_ok())?;
            w.click("###sound-tracks")?;
            w.until("saved mix", |w| sound_mix(w).is_ok())?;
            ensure!(fades(w)? == both, "the reopened take lost its editable fades");
            Ok(())
        });
        w.step("game", |w| {
            game(
                w,
                SOUND,
                "The first plasma pistol fire take fades in and out, at its original pitch and length.",
            )
        });
        Ok(())
    })
}

fn value_control(w: &Walk<'_>, path: &str, id: &str) -> Result<String> {
    let [_, top, _, bottom] = rect(w, &format!("###{path}-name"))?;
    w.h.scene
        .items
        .iter()
        .find(|item| {
            let y = center(item.rect)[1];
            item.label == id && item.window.contains("##tag-form") && y >= top && y <= bottom
        })
        .map(|item| point(center(item.rect)))
        .with_context(|| format!("no visible value for {path}"))
}

fn number_drag(w: &mut Walk<'_>, id: &str, by: f32) -> Result<()> {
    with_probe(w, &[id], |w| {
        let [x, y] = center(rect(w, id)?);
        drag(w, [x, y], [x + by, y])
    })
}

fn number_type(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    with_probe(w, &[id], |w| edit_box(w, id, words))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn shader_edits_texture_softness() -> Result<()> {
    /// The preview is the game's own picture, not the one that stands in
    /// for it while that is made.
    fn drawn(w: &mut Walk<'_>) -> Result<()> {
        const NOT_YET: [&str; 4] = ["Finding what has it", "A first look", "Reading it", "Reading the changes"];
        w.until("the game's own picture of the material", |w| {
            w.h.scene.find("###material-stage").is_ok() && !NOT_YET.iter().any(|words| crate::probe::says("", words))
        })
    }
    const FIELD: &str = "postprocess[0].bitmaps[0].lod_offset";
    const CONTROL: &str = "postprocess[0].bitmaps[0].bitmap";
    /// How often the base map goes across.
    const TILING: &str = "##postprocess[0].vectors[1].vector-0";
    let widget = format!("##{FIELD}");
    walk("assets-shader", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-shader", |w| {
            id = tag(w, *b"shad", MATERIAL)?;
            drawn(w)
        });
        let before = Values::read(&w, id, FIELD, CONTROL)?;
        let reference = w.last.clone();
        w.step("scrub-softness", |w| {
            number_drag(w, &widget, 20.)?;
            ensure!(input_bytes(w, id, FIELD)? != before.edit, "softness did not scrub");
            check_bytes(w, id, CONTROL, &before.control)
        });
        let dragged = Values::read(&w, id, FIELD, CONTROL)?;
        w.step("type-softness", |w| {
            number_type(w, &widget, "0.5")?;
            check_bytes(w, id, FIELD, &0.5f32.to_le_bytes())?;
            drawn(w)
        });
        let saved = Values::read(&w, id, FIELD, CONTROL)?;
        // Which copy the Xbox loads is not seen here; how often the picture
        // goes round is.
        w.step("shader-picture", |w| {
            number_type(w, TILING, "4")?;
            drawn(w)?;
            stage_change(w, &reference, "###material-stage")?;
            w.shortcut(Key::Z, false)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            dragged.check(w, id, FIELD, CONTROL)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"shad", MATERIAL)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("game", |w| {
            game(
                w,
                MATERIAL,
                "The frag grenade looks as it did, and nothing about its material is refused.",
            )
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn shader_surface_edits_while_a_pulse_is_selected() -> Result<()> {
    use shader_edit::graph::{Cover, Kind};

    fn reveal(w: &mut Walk<'_>, target: &str) -> Result<()> {
        let pane = w.h.scene.items.iter().find(|item| item.label.ends_with(target))
            .context("missing material property")?.window.clone();
        w.reveal(&pane, target)
    }

    walk("assets-shader-surface", |run| {
        let mut w = open_level(run)?;
        let mut id = 0;
        w.step("select-the-pulse", |w| {
            command(w, ">New material")?;
            let Some(Doc::Material(graph)) = w.app.front_doc() else { return Err(anyhow!("no material tab opened")) };
            id = graph;
            w.click("###material-start-0")?;
            let pulse = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph().nodes.iter()
                .find(|node| matches!(node.kind, Kind::Pulse { .. })).context("the glow strip has no pulse")?.id;
            let title = part(rect(w, &format!("###material-node-{}", pulse.0))?, 0.5, 0.08);
            w.click(&point(title))?;
            reveal(w, "###material-covers-field")
        });
        let before = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph().clone();
        w.step("pulse-rate", |w| {
            let pulse = before.nodes.iter().find(|n| matches!(n.kind, Kind::Pulse { .. })).context("no pulse")?.id;
            let rate = format!("##node-{}-speed-n", pulse.0);
            reveal(w, &rate)?;
            number_type(w, &rate, "1.25")?;
            let edit = shader_edit::graph::Op::Value {
                node: pulse,
                input: "speed".into(),
                value: shader_edit::graph::Value::Number(1.25),
            };
            materials::exactly(w, id, before.clone(), edit)?;
            w.shortcut(Key::Z, false)?;
            reveal(w, "###material-surface")?;
            w.click("###material-surface")?;
            ensure!(w.h.scene.find("###material-covers-field").is_err(), "Surface stayed open");
            w.click("###material-surface")?;
            reveal(w, "###material-covers-field")
        });
        w.step("surface-cover", |w| {
            w.click("###material-covers-field")?;
            w.click("###menu-material-covers-field-1")?;
            let graph = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph();
            let mut expected = before.clone();
            expected.look.cover = Cover::CutOut;
            ensure!(*graph == expected, "the cover edit changed something outside the surface");
            Ok(())
        });
        let cut_out = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph().clone();
        w.step("surface-sides", |w| {
            reveal(w, "###material-sides-field")?;
            w.click("###material-sides-field")?;
            let graph = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph();
            let mut expected = cut_out.clone();
            expected.look.two_sided = true;
            ensure!(*graph == expected, "Draw both did not only change the surface's sides");
            Ok(())
        });
        let saved = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph().clone();
        w.step("undo-redo-save", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(*w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph() == cut_out, "Undo did not put the sides back");
            w.shortcut(Key::Z, true)?;
            ensure!(*w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph() == saved, "Redo did not recover the surface");
            w.shortcut(Key::S, false)
        });
        let path = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.path.clone().context("the material was not saved")?;
        drop(w);
        let mut w = open_level(run)?;
        w.step("reopened", |w| {
            // Headless cannot open the native file chooser.
            let reply = w.h.api.call(&mut w.app, studio_proto::method::SHADER_GRAPH_OPEN, json!({"path": path}))
                .map_err(|why| anyhow!("{}", why.message))?;
            let id = reply["graph"].as_u64().context("the file did not reopen")?;
            ensure!(*w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph() == saved, "reopen lost the surface edit");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn effect_edits_the_decal_radius() -> Result<()> {
    const FIELD: &str = "radius";
    const CONTROL: &str = "lifetime_bounds";
    const MIN: &str = "##effect-radius-field-0";
    const MAX: &str = "##effect-radius-field-1";
    walk("assets-effect", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-decal", |w| {
            id = tag(w, *b"deca", METAL)?;
            w.until("decal preview", |w| w.h.scene.find("###effect-stage").is_ok())
        });
        let before = Values::read(&w, id, FIELD, CONTROL)?;
        let reference = w.last.clone();
        // Grow the high end first, so that the range remains ordered.
        w.step("scrub-max-radius", |w| {
            number_drag(w, MAX, 35.)?;
            ensure!(input_bytes(w, id, FIELD)? != before.edit, "radius did not scrub");
            check_bytes(w, id, CONTROL, &before.control)
        });
        let dragged = Values::read(&w, id, FIELD, CONTROL)?;
        w.step("type-min-radius", |w| {
            let high = f32::from_le_bytes(dragged.edit[4..8].try_into()?);
            number_type(w, MIN, &format!("{:.3}", high * 0.8))?;
            let got = input_bytes(w, id, FIELD)?;
            ensure!(
                got != dragged.edit && got[4..] == dragged.edit[4..],
                "the wrong end of the range changed"
            );
            Ok(())
        });
        let saved = Values::read(&w, id, FIELD, CONTROL)?;
        w.step("decal-picture", |w| stage_change(w, &reference, "###effect-stage"));
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            dragged.check(w, id, FIELD, CONTROL)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"deca", METAL)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("game", |w| {
            game(
                w,
                METAL,
                "A fresh metal impact decal is larger and keeps its original lifetime.",
            )
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn colour_picker_preserves_the_other_end_of_the_range() -> Result<()> {
    const FIELD: &str = "colour_lower";
    const CONTROL: &str = "colour_upper";
    const SWATCH: &str = "##effect-colour_lower-field-swatch";
    walk("assets-colour", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-colour", |w| {
            id = tag(w, *b"deca", METAL)?;
            w.until("decal preview", |w| w.h.scene.find("###effect-stage").is_ok())
        });
        let before = Values::read(&w, id, FIELD, CONTROL)?;
        let reference = w.last.clone();
        w.step("mouse-colour", |w| {
            with_probe(w, &[SWATCH], |w| w.click(SWATCH))?;
            let wheel = rect(w, "##colour-wheel-field")?;
            w.click(&point(part(wheel, 0.68, 0.46)))?;
            ensure!(
                input_bytes(w, id, FIELD)? != before.edit,
                "wheel did not change the decal colour"
            );
            check_bytes(w, id, CONTROL, &before.control)
        });
        w.step("finish-mouse-colour", |w| w.key(Key::Enter));
        let dragged = Values::read(&w, id, FIELD, CONTROL)?;
        w.step("colour-picture", |w| stage_change(w, &reference, "###effect-stage"));
        w.step("type-colour", |w| {
            with_probe(w, &[SWATCH], |w| w.click(SWATCH))?;
            number_type(w, "##colour-hex", "#2080D0")?;
            w.key(Key::Enter)?;
            ensure!(
                input_bytes(w, id, FIELD)? != dragged.edit,
                "the typed colour did not reach the decal"
            );
            check_bytes(w, id, CONTROL, &before.control)
        });
        let saved = Values::read(&w, id, FIELD, CONTROL)?;
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            dragged.check(w, id, FIELD, CONTROL)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"deca", METAL)?;
            saved.check(w, id, FIELD, CONTROL)
        });
        w.step("game", |w| {
            game(
                w,
                METAL,
                "New metal impacts use the edited lower colour and the original upper colour.",
            )
        });
        Ok(())
    })
}

const FONT: &str = "arial-13";

fn glyph(w: &Walk<'_>, letter: u8) -> Result<(u32, u32, Vec<u8>)> {
    w.app
        .font_edit
        .open
        .as_ref()
        .context("no font open")?
        .glyph_rgba(u16::from(letter))
        .context("missing glyph")
}

fn font_page(w: &mut Walk<'_>, font: &str) -> Result<()> {
    command(w, ">Fonts")?;
    w.until("font sheet", |w| w.app.font_edit.open.is_some())?;
    if !w.app.font_edit.open.as_ref().is_some_and(|open| open.name == font) {
        w.reveal("##fonts-list", &format!("###font-row-{font}"))?;
        w.click(&format!("###font-row-{font}"))?;
    }
    w.click("tools-fonts>##fonts-find")?;
    w.input(Step::Type("U+0041".into()))?;
    let sheet = rect(w, "###fonts-cells")?;
    w.click(&point([sheet[0] + 8.0, sheet[1] + 8.0]))?;
    w.key(Key::Home)?;
    w.key(Key::Enter)?;
    ensure!(
        w.app.font_edit.unit == Some(u16::from(b'A')),
        "the glyph picker did not select A"
    );
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn font_paints_and_reopens_a_glyph() -> Result<()> {
    const CANVAS: &str = "###font-glyph";
    walk("assets-font", |run| {
        let mut w = run.open_with_world(false)?;
        let fonts = w.run.dir.join("game").join("maps").join("fonts");
        std::fs::create_dir_all(&fonts)?;
        let out = fonts.join(FONT);
        w.step("open-font", |w| font_page(w, FONT));
        let before = glyph(&w, b'A')?;
        let other = glyph(&w, b'B')?;
        let field = rect(&w, CANVAS)?;
        let [x, y] = center(field);
        // A clear pixel between A's legs. The paint fills that one alone.
        let clear = [x - 24., y + 60.];
        let edit = [clear[0] - 40., clear[1] - 40., clear[0] + 40., clear[1] + 40.];
        let reference = w.last.clone();
        w.step("mouse-paint", |w| {
            w.click(&point(clear))?;
            w.input(Step::Move("##studio-bar>##bar-maps".into()))?;
            ensure!(
                glyph(w, b'A')? != before && glyph(w, b'B')? == other,
                "mouse paint missed A or changed B"
            );
            Ok(())
        });
        let painted = glyph(&w, b'A')?;
        w.step("mouse-picture", |w| w.compare(&reference, field, edit, true));
        w.step("keys-paint", |w| {
            w.key(Key::B)?;
            // The first arrow marks the middle. The next ones go below the bar.
            w.key(Key::RightArrow)?;
            w.key(Key::RightArrow)?;
            w.key(Key::DownArrow)?;
            w.key(Key::DownArrow)?;
            w.key(Key::Enter)?;
            ensure!(
                glyph(w, b'A')? != painted && glyph(w, b'B')? == other,
                "Return did not paint the marked pixel in A"
            );
            Ok(())
        });
        let finished = glyph(&w, b'A')?;
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(glyph(w, b'A')? == painted, "Undo did not take away the keyboard stroke");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(glyph(w, b'A')? == finished, "Redo did not restore the keyboard stroke");
            Ok(())
        });
        w.step("save", |w| {
            with_probe(w, &["##font-save-to"], |w| {
                w.reveal("pane-fonts-about", "##font-save-to")?;
                edit_box(w, "##font-save-to", out.to_str().context("non-UTF-8 font output path")?)
            })?;
            w.shortcut(Key::S, false)?;
            ensure!(out.is_file(), "Save did not write the font");
            Ok(())
        });
        drop(w);

        let mut w = run.open_with_world(false)?;
        w.step("reopen-font-file", |w| {
            // The native file picker cannot run in Headless. Use Studio's
            // supported file-open method for the file we just saved.
            w.h.api
                .call(
                    &mut w.app,
                    studio_proto::method::FONT_READ,
                    json!({"path": out, "units": "A-B", "show": "glyph"}),
                )
                .map_err(|why| anyhow!("{}", why.message))?;
            w.input(Step::Wait(3))?;
            ensure!(
                glyph(w, b'A')? == finished && glyph(w, b'B')? == other,
                "reopened font does not match"
            );
            Ok(())
        });
        w.step("game", |w| {
            std::fs::write(w.run.dir.join("game").join("check.json"), serde_json::to_vec_pretty(&json!({
                "file": "maps/fonts/arial-13",
                "launch": "Put this one file in the corresponding path in a folder copy of the user's disc and load a screen that uses Arial 13.",
                "expect": "The changed pixels in A are visible at game scale. B and the rest of the line keep their original glyphs."
            }))?)?;
            Ok(())
        });
        Ok(())
    })
}

const GRENADE: &str = r"objects\weapons\grenade\frag_grenade\frag_grenade";
const WARTHOG: &str = r"objects\vehicles\warthog\warthog";

fn looks(w: &mut Walk<'_>, id: TagId) -> Result<Vec<String>> {
    Ok(w.app
        .inline(|app| app.model_setup(id))
        .map_err(anyhow::Error::msg)?
        .variants
        .into_iter()
        .map(|look| look.name)
        .collect())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn model_lists_the_role_of_a_vehicle_seat_marker() -> Result<()> {
    walk("assets-model-point", |run| {
        let mut w = run.open_with_world(false)?;
        w.level("coagulation");
        w.step("driver-point", |w| {
            let vehicle = tag(w, *b"vehi", WARTHOG)?;
            w.until("model picture", |w| w.h.scene.find("###model-picture").is_ok())?;
            let marker = "seats[0].seat_marker_name";
            let (at, _, f) = tag_api::resolve(w.app.shown_tags(), vehicle, marker).map_err(anyhow::Error::msg)?;
            let value = tag_api::value(w.app.shown_tags(), vehicle, at, &f);
            let marker = value.as_str().context("the driver's seat has no marker name")?;
            let row = format!("###model-point-{marker}");
            w.reveal("##model-tree", &row)?;
            w.words("##model-tree", "Driver");
            let rev = w.app.shown_tags().rev();
            w.click(&row)?;
            ensure!(w.app.shown_tags().rev() == rev, "picking the driver point edited the model");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn tag_search_finds_the_weapon_fields_for_spread() -> Result<()> {
    const RIFLE: &str = r"objects\weapons\rifle\battle_rifle\battle_rifle";
    walk("assets-tag-spread", |run| {
        let mut w = run.open_with_world(false)?;
        w.level("coagulation");
        w.step("search-spread", |w| {
            let id = tag(w, *b"weap", RIFLE)?;
            form(w)?;
            w.words("##status-row", "No changes");
            let before = w.app.shown_tags().rev();
            w.click("##field-search")?;
            w.input(Step::Type("spread".to_owned()))?;
            let error = "###tag-hit-*barrels[].error_angle";
            w.until("firing error", |w| w.h.scene.find(error).is_ok())?;
            w.click(error)?;
            let location = w.app.nav_location();
            ensure!(location.tag() == Some(id) && location.path.as_deref() == Some("barrels[0].error_angle"),
                "Spread opened another field");
            ensure!(w.app.shown_tags().rev() == before, "the search edited the rifle");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn model_duplicates_and_names_a_look() -> Result<()> {
    const NAME: &str = "walk_warthog";
    walk("assets-model", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-model", |w| {
            id = tag(w, *b"hlmt", WARTHOG)?;
            w.until("Looks", |w| {
                w.h.scene.find("###model-picture").is_ok() && w.h.scene.find("##looks-duplicate").is_ok()
            })?;
            allow_growth(w)
        });
        let before = looks(&mut w, id)?;
        w.step("duplicate-look", |w| {
            w.click("##looks-duplicate")?;
            ensure!(looks(w, id)?.len() == before.len() + 1, "Duplicate did not make a look");
            Ok(())
        });
        let copied = looks(&mut w, id)?;
        w.step("rename-look-by-key", |w| {
            // Duplication offers the new name in the selected look's properties.
            number_type(w, "##look-name-field", NAME)?;
            ensure!(
                looks(w, id)?.iter().any(|name| name == NAME),
                "the copied look was not renamed"
            );
            Ok(())
        });
        let saved = looks(&mut w, id)?;
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(looks(w, id)? == copied, "Undo did not restore the copied look's name");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(looks(w, id)? == saved, "Redo did not restore the name");
            Ok(())
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"hlmt", WARTHOG)?;
            ensure!(looks(w, id)? == saved, "reopen lost the named look");
            Ok(())
        });
        w.step("game", |w| {
            game(
                w,
                WARTHOG,
                "The model has one additional named look. The default look keeps its previous parts.",
            )
        });
        Ok(())
    })
}

fn model_uv(w: &mut Walk<'_>, id: TagId) -> Result<Vec<[f32; 2]>> {
    let pose = w.app.inline(|app| app.model_view_pose(id)).map_err(anyhow::Error::msg)?;
    let model = &pose.piece.model.model;
    // In triangle order. A UV-only edit may split a vertex while keeping
    // the faces in order, and a writer can assign different vertex numbers.
    Ok(model.indices.iter().map(|&i| model.vertices[i as usize].uv).collect())
}

fn wrap(w: &mut Walk<'_>, id: TagId) -> Result<()> {
    // A render model alone has Model, Shape and Wrap.
    w.click("tools-model>###model-bench-2")?;
    w.until("model wrap sheet", |w| w.h.scene.find("###model-lay-easel").is_ok())?;
    if let Some(why) = w.app.wrap_off(id) {
        return Err(anyhow!("{why}"));
    }
    Ok(())
}

fn pick_wrap_piece(w: &mut Walk<'_>) -> Result<()> {
    let card = w.h.scene.items.iter().find(|item| {
        item.label.contains("###lay-piece-") && w.h.scene.windows.iter().any(|win| {
            let [x, y] = center(item.rect);
            (item.window == win.name || item.window.starts_with(&format!("{}/", win.name)))
                && (win.inner[0]..=win.inner[2]).contains(&x)
                && (win.inner[1]..=win.inner[3]).contains(&y)
        })
    }).context("no visible UV piece card")?;
    w.click(&point(center(card.rect)))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn model_wrap_picks_from_the_picture_and_frames_the_selection() -> Result<()> {
    use crate::app::model_view::{camera_for, laid::Skinned};
    use crate::script::Button;

    walk("assets-wrap-picture-selection", |run| {
        let mut w = open_level(run)?;
        w.step("pick-and-frame", |w| {
            let id = tag(w, *b"mode", GRENADE)?;
            wrap(w, id)?;
            let before = model_uv(w, id)?;
            let ([x, y, right, bottom], _) = w.h.scene.find("###model-picture")?;
            let size = [right - x, bottom - y];
            let screen = |[u, v]: [f32; 2]| [x + u * size[0], y + v * size[1]];
            let posed = w.app.inline(|app| app.model_view_pose(id)).map_err(anyhow::Error::msg)?;
            let orbit = w.app.model_view.state.orbit.clone();
            let camera = camera_for(&posed, &orbit, size.map(|n| n.round() as u32));
            let model = Skinned::new(&posed.piece, &posed.nodes);
            let at = (1..10).flat_map(|u| (1..10).map(move |v| [u as f32 / 10.0, v as f32 / 10.0]))
                .find(|&at| model.at(&camera, size[0] / size[1], at).is_some()).context("no face in the model picture")?;
            w.click(&point(screen(at)))?;
            w.key(Key::Key3)?;
            w.input(Step::Click(point(screen(at)), Button::Double))?;
            w.key(Key::F)?;
            ensure!(w.app.model_view.state.orbit.on.is_some(), "F did not frame the picked piece");
            w.key(Key::Escape)?;
            w.h.hold(Key::ModShift, true);
            let picked = drag(w, screen([0.03, 0.03]), screen([0.97, 0.97]));
            w.h.hold(Key::ModShift, false);
            picked?;
            ensure!(
                w.app.model_view.state.orbit.yaw == orbit.yaw && w.app.model_view.state.orbit.pitch == orbit.pitch,
                "Shift-drag orbited the picture"
            );
            w.words("##status-row", "of");
            ensure!(model_uv(w, id)? == before, "selection changed the model's UVs");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn model_uv_lays_flat_at_the_chosen_bend_and_gap() -> Result<()> {
    walk("assets-wrap-flat", |run| {
        let mut w = open_level(run)?;
        let mut saved = None;
        w.step("lay-flat", |w| {
            let id = tag(w, *b"mode", GRENADE)?;
            wrap(w, id)?;
            pick_wrap_piece(w)?;
            let before = model_uv(w, id)?;
            for (field, value) in [("##lay-bends", "57"), ("##lay-gap", "7")] {
                w.reveal("pane-model-properties", field)?;
                number_type(w, field, value)?;
            }
            let wearing = w.app.model_view.wearing;
            ensure!((wearing.bends(), wearing.gap()) == (57.0, 7.0), "the new angle and gap did not take");
            ensure!(model_uv(w, id)? == before, "changing the tool settings moved the UVs");
            w.reveal("pane-model-properties", "###lay-flat")?;
            w.click("###lay-flat")?;
            let after = model_uv(w, id)?;
            ensure!(after != before && after.len() == before.len(), "Lay flat did not move the selected UVs");
            w.shortcut(Key::Z, false)?;
            ensure!(model_uv(w, id)? == before, "Undo did not restore the UVs");
            w.shortcut(Key::Z, true)?;
            ensure!(model_uv(w, id)? == after, "Redo did not recover the flattened UVs");
            saved = Some(after);
            command(w, ">Allow unverified geometry writes")?;
            w.shortcut(Key::S, false)
        });
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopened", |w| {
            let id = tag(w, *b"mode", GRENADE)?;
            wrap(w, id)?;
            let reopened = model_uv(w, id)?;
            let saved = saved.as_ref().context("no flattened UVs")?;
            ensure!(reopened.len() == saved.len() && reopened.iter().zip(saved).all(|(a, b)| {
                (0..2).all(|i| (a[i] - b[i]).abs() < 0.001)
            }), "the flattened UVs did not reopen");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn model_uv_moves_one_piece_and_keeps_it() -> Result<()> {
    walk("assets-wrap", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-wrap", |w| {
            id = tag(w, *b"mode", GRENADE)?;
            wrap(w, id)
        });
        let before = model_uv(&mut w, id)?;
        w.step("mouse-move-piece", |w| {
            // Clicking a card keeps its piece selected while the position
            // field scrubs. This avoids picking overlapping UV triangles.
            pick_wrap_piece(w)?;
            number_drag(w, "##lay-across", 16.)?;
            ensure!(model_uv(w, id)? != before, "the mouse did not move the piece");
            Ok(())
        });
        let moved = model_uv(&mut w, id)?;
        let reference = w.last.clone();
        w.step("keyboard-move-piece", |w| {
            number_type(w, "##lay-down", "0.15")?;
            let edit = model_uv(w, id)?;
            ensure!(
                edit.len() == before.len() && edit != moved,
                "typing did not move the chosen UV piece"
            );
            ensure!(
                before.iter().zip(&edit).any(|(a, b)| a == b),
                "no untouched triangle corners remain"
            );
            Ok(())
        });
        let saved = model_uv(&mut w, id)?;
        w.step("wrap-picture", |w| stage_change(w, &reference, "###model-lay-easel"));
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(model_uv(w, id)? == moved, "Undo did not restore the first UV move");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(model_uv(w, id)? == saved, "Redo did not restore the second UV move");
            Ok(())
        });
        w.step("allow-writes", |w| {
            command(w, ">Allow unverified geometry writes")?;
            ensure!(w.app.modeling.allow_unverified, "geometry writes still refused");
            Ok(())
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        w.step("checker-size", |w| {
            w.click("tools-model>###model-lay-wearing-bar-1")?;
            w.until("checker on sheet", |w| w.h.scene.find("###model-lay-each-bar").is_ok())?;
            w.click("###model-lay-each-bar")?;
            w.click("###model-lay-each-bar-1")?;
            ensure!(w.app.model_view.wearing.each() == 16, "Each did not choose 16 dots");
            Ok(())
        });
        let checker = w.last.clone();
        w.step("checker-key", |w| {
            w.key(Key::RightBracket)?;
            ensure!(w.app.model_view.wearing.each() == 32, "the right bracket did not enlarge the squares");
            ensure!(model_uv(w, id)? == saved, "viewing the checker moved the UVs");
            Ok(())
        });
        w.step("checker-picture", |w| stage_change(w, &checker, "###model-lay-easel"));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"mode", GRENADE)?;
            wrap(w, id)?;
            let reopened = model_uv(w, id)?;
            ensure!(
                reopened.len() == saved.len(),
                "reopened model has a different number of corners"
            );
            ensure!(
                reopened
                    .iter()
                    .zip(&saved)
                    .all(|(a, b)| (0..2).all(|i| (a[i] - b[i]).abs() < 0.001)),
                "reopened model lost its UV edit"
            );
            Ok(())
        });
        w.step("game", |w| game(w, GRENADE, "Inspect the grenade from several angles. One UV piece has moved and the surface keeps the look of its saved paint."));
        Ok(())
    })
}

/// Takes a part off in its New cell: off the look shown alone, though looks
/// that are alike share it on the disc, and off every look with **Every
/// look** on. Each is one Undo step.
fn damage_looks(w: &mut Walk<'_>, id: TagId) -> Result<()> {
    use crate::app::model_damage::plan::{Choice, Plan};

    let count = w.app.inline(|app| app.model_setup(id)).map_err(anyhow::Error::msg)?.variants.len();
    let shown = w.app.inline(|app| app.model_setup(id)).map_err(anyhow::Error::msg)?.variant.context("no look is shown")?;
    let read = |w: &Walk<'_>, row: usize| -> Result<Vec<Vec<Choice>>> {
        (0..count)
            .map(|look| {
                let plan = Plan::read(&w.app.tags, id, Some(look)).map_err(anyhow::Error::msg)?;
                Ok(plan.parts.get(row).context("the part is gone")?.choices.clone())
            })
            .collect()
    };
    let parts = w.app.inline(|app| app.model_damage_plan(id)).map_err(anyhow::Error::msg)?.parts.len();
    let drawn = |look: &[Choice]| look.iter().any(|c| c.shows.is_some());
    let mut found = None;
    for row in 0..parts {
        let looks = read(w, row)?;
        if looks.iter().filter(|look| drawn(look)).count() > 1 && drawn(&looks[shown]) && rect(w, &format!("###model-damage-{}-2", row + 1)).is_ok() {
            found = Some((row, looks));
            break;
        }
    }
    let (row, before) = found.context("no part that two looks show")?;
    let cell = format!("###model-damage-{}-2", row + 1);
    let none = |w: &mut Walk<'_>| {
        w.click(&cell)?;
        w.key(Key::Enter)?;
        w.input(Step::Wait(3))?;
        w.click("###menu-model-damage-choice-0")
    };
    w.step("one-look", |w| {
        none(w)?;
        let after = read(w, row)?;
        ensure!(!drawn(&after[shown]), "None left the part on the look shown");
        for look in (0..count).filter(|look| *look != shown) {
            ensure!(after[look] == before[look], "the edit of look {shown} changed look {look}");
        }
        w.shortcut(Key::Z, false)?;
        ensure!(read(w, row)? == before, "one Undo did not put the look back");
        Ok(())
    });
    w.step("every-look", |w| {
        w.click("###damage-every-look")?;
        none(w)?;
        ensure!(read(w, row)?.iter().all(|look| !drawn(look)), "Every look left the part on one of them");
        w.shortcut(Key::Z, false)?;
        ensure!(read(w, row)? == before, "one Undo did not put every look back");
        w.click("###damage-every-look")
    });
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn damage_variant_moves_its_threshold() -> Result<()> {
    use crate::app::model_damage::plan::State;

    walk("assets-damage", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-damage", |w| {
            id = tag(w, *b"hlmt", WARTHOG)?;
            w.click("tools-model>###model-bench-1")?;
            w.until("damage table", |w| w.h.scene.find("###model-damage-head-6").is_ok())
        });
        let plan = w.app.inline(|app| app.model_damage_plan(id)).map_err(anyhow::Error::msg)?;
        let (part_name, state, cell, original) = plan
            .parts
            .iter()
            .enumerate()
            .find_map(|(row, part)| {
                State::ALL.into_iter().skip(1).find_map(|state| {
                    let section = plan.section(Some(&part.name))?;
                    let step = plan.step(Some(&part.name), state)?;
                    let cell = format!("###model-damage-{}-{}", row + 1, 2 + state as usize);
                    (section.index == step.section && (0.05..0.95).contains(&step.left) && rect(&w, &cell).is_ok())
                        .then(|| (part.name.clone(), state, cell, step.left))
                })
            })
            .context("no visible damage cell with a threshold of its own")?;
        let threshold = |w: &mut Walk<'_>, id| {
            let read = w.app.inline(|app| app.model_damage_plan(id)).map_err(anyhow::Error::msg)?;
            ensure!(
                [read.health, read.shield] == [plan.health, plan.shield],
                "whole-model health changed"
            );
            read.step(Some(&part_name), state)
                .map(|step| step.left)
                .context("damage step disappeared")
        };
        let reference = w.last.clone();
        let field = rect(&w, "###model-picture")?;
        let [l, t, r, b] = field;
        let edit = [
            l + 0.15 * (r - l),
            t + 0.12 * (b - t),
            r - 0.15 * (r - l),
            b - 0.12 * (b - t),
        ];
        // The floor goes to where the lowest part left is, so all round the
        // vehicle its lines move too. The vehicle itself has to change, and
        // the part above the floor, clear of the gun, to stay.
        let above = |x: f32| [l, t, l + x * (r - l), t + 0.11 * (b - t)];
        w.step("preview-destroyed", |w| w.click("###model-damage-head-6"));
        w.step("damage-picture", |w| {
            w.compare_global(&reference, edit, true)?;
            w.compare(&reference, above(0.4), above(0.2), false)
        });
        w.step("scrub-threshold", |w| {
            let [x, y] = part(rect(w, &cell)?, 0.8, 0.5);
            drag(w, [x, y], [x - 6., y])?;
            ensure!(threshold(w, id)? != original, "the damage threshold did not scrub");
            Ok(())
        });
        let dragged = threshold(&mut w, id)?;
        let percent = if (dragged - 0.35).abs() < 0.005 { 40 } else { 35 };
        let target = percent as f32 / 100.0;
        w.step("type-threshold", |w| {
            w.input(Step::Type(percent.to_string()))?;
            // The first digit opens the cell's box, which has the keys a
            // frame later.
            w.input(Step::Wait(2))?;
            w.key(Key::Enter)?;
            ensure!(
                (threshold(w, id)? - target).abs() < 0.0001,
                "the picked step did not take the typed threshold"
            );
            Ok(())
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(threshold(w, id)? == dragged, "Undo did not restore the mouse value");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(
                (threshold(w, id)? - target).abs() < 0.0001,
                "Redo did not restore the typed value"
            );
            Ok(())
        });
        damage_looks(&mut w, id)?;
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let id = tag(w, *b"hlmt", WARTHOG)?;
            w.click("tools-model>###model-bench-1")?;
            ensure!(
                (threshold(w, id)? - target).abs() < 0.0001,
                "reopened damage plan lost the threshold edit"
            );
            Ok(())
        });
        w.step("game", |w| game(w, WARTHOG, &format!("The Warthog's {part_name} shows {} at {percent}% health remaining, with the original whole-model health and shield.", state.words())));
        Ok(())
    })
}
