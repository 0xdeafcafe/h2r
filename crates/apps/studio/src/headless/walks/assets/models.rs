//! A model from nothing, and what damage does to one.
use super::*;
use crate::app::{Action, model_damage::plan::State};
use studio_proto::method as m;

const CART: &str = r"objects\vehicles\supply_cart\supply_cart";
const FIELDS: &str = "pane-model-properties";

/// A vehicle of the package's own that names no model, in front. Making a
/// tag is another page's walk, so the copy is made here.
fn cart(w: &mut Walk<'_>) -> Result<TagId> {
    let like = w.app.tags.tags().iter().find(|t| t.group == FourCC(*b"vehi") && t.name == WARTHOG).context("no Warthog")?.id;
    let id = w.app.copy_tag_to(like, CART).map_err(anyhow::Error::msg)?;
    let path = w.app.tags.tag(id).context("no copy")?.name.clone();
    let none = json!({"tag": format!("vehi:{path}"), "path": "model", "value": null});
    w.h.api.call(&mut w.app, m::TAG_SET, none).map_err(|why| anyhow!("{}", why.message))?;
    w.app.dispatch(Action::OpenDoc(Doc::Tag(id)));
    w.until("the ways to start a model", |w| w.h.scene.find("###model-start-build").is_ok())?;
    ensure!(w.app.nothing_to_draw(id), "the new vehicle has a model already");
    Ok(id)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_vehicle_with_no_model_is_built_from_a_box() -> Result<()> {
    walk("assets-model-blank", |run| {
        let mut w = run.open_with_world(false)?;
        w.level("coagulation");
        let mut id = TagId::NULL;
        w.step("blank", |w| {
            id = cart(w)?;
            w.words("tools-model", "default");
            w.words(FIELDS, "Drives like the warthog");
            w.words(FIELDS, "Taken from the warthog, 4 seats");
            w.words(FIELDS, "Made from the shape in one go");
            for off in ["###blank-name", "###blank-kind-field"] {
                ensure!(w.h.scene.find(off).is_ok(), "{off} is not in Properties");
            }
            Ok(())
        });
        w.step("drives-like", |w| {
            let like = w.app.drives_like(id).context("it drives like nothing")?;
            let other = w.app.tags.tags().iter()
                .find(|t| t.group == FourCC(*b"vehi") && ![id, like].contains(&t.id) && w.app.drives_like(t.id) != Some(like))
                .context("no other vehicle on the level")?.id;
            let seats = tag_structure::list(&w.app.tags, id, "seats").map_err(anyhow::Error::msg)?.count;
            w.click("###blank-drives")?;
            let row = format!("###menu-pick-{:x}", other.0);
            w.until("the vehicles", |w| w.h.scene.find(&row).is_ok())?;
            w.click(&row)?;
            ensure!(w.app.drives_like(id) == Some(other), "it does not drive like the one picked");
            ensure!(tag_structure::list(&w.app.tags, id, "seats").map_err(anyhow::Error::msg)?.count == seats, "its seats changed too");
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.drives_like(id) == Some(like), "one Undo did not bring its own driving back");
            Ok(())
        });
        w.step("box", |w| {
            w.click("###model-start-build")?;
            w.until("the box", |w| w.h.scene.find("###build-piece-0").is_ok())?;
            let body = &w.app.model_view.build.as_ref().context("nothing is being built")?.1;
            let (lo, hi) = body.bounds().context("no box")?;
            ensure!((0..3).all(|i| (hi[i] - lo[i] - 1.0).abs() < 1e-4), "the box is not one unit across");
            ensure!(w.app.nothing_to_draw(id), "the vehicle changed before it was built");
            Ok(())
        });
        w.step("another-box", |w| {
            w.reveal(FIELDS, "###build-box")?;
            w.click("###build-box")?;
            ensure!(w.h.scene.find("###build-piece-1").is_ok(), "there is no second box");
            w.key(Key::Delete)?;
            Ok(())
        });
        w.step("build", |w| {
            w.reveal(FIELDS, "###build-make")?;
            w.click("###build-make")?;
            ensure!(!w.app.nothing_to_draw(id), "building left it with no model");
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.nothing_to_draw(id), "one Undo did not take the model away");
            w.shortcut(Key::Z, true)?;
            ensure!(!w.app.nothing_to_draw(id), "Redo did not bring the model back");
            let shots = w.app.model_needs(id).into_iter().find(|n| n.what.word() == "shots").context("no need for shots")?;
            ensure!(shots.has.is_some(), "the shape made nothing to bump into");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_damage_step_is_dragged_into_order() -> Result<()> {
    walk("assets-damage-order", |run| {
        let mut w = open_level_of(run, "coagulation")?;
        let mut id = TagId::NULL;
        w.step("open-damage", |w| {
            id = tag(w, *b"hlmt", WARTHOG)?;
            w.click("tools-model>###model-bench-1")?;
            w.until("damage table", |w| w.h.scene.find("###model-damage-head-6").is_ok())
        });
        let plan = w.app.inline(|app| app.model_damage_plan(id)).map_err(anyhow::Error::msg)?;
        let (row, part, states) = plan.parts.iter().enumerate()
            .find_map(|(n, p)| Some((n + 1, p.name.clone(), plan.out_of_order(&p.name))).filter(|(_, _, s)| s.len() > 1))
            .context("the Warthog's steps are all in order")?;
        let (first, last) = (states[0], states[states.len() - 1]);
        let left = |w: &mut Walk<'_>, state: State| -> Result<f32> {
            let plan = w.app.inline(|app| app.model_damage_plan(id)).map_err(anyhow::Error::msg)?;
            plan.step(Some(&part), state).map(|s| s.left).context("the step is gone")
        };
        let was = [left(&mut w, first)?, left(&mut w, last)?];
        let cell = |state: State| format!("###model-damage-{row}-{}", 2 + state as usize);
        w.step("problems", |w| {
            w.click("Problems###model-foot-")?;
            w.until("the damage's problems", |w| w.h.scene.find("###damage-problem-0").is_ok())?;
            w.click("###damage-problem-0")?;
            w.until("the damage table again", |w| w.h.scene.find("###model-damage-head-6").is_ok())
        });
        w.step("drag-step", |w| {
            let [from, to] = [rect(w, &cell(last))?, rect(w, &cell(first))?].map(|r| part_of(r));
            drag(w, from, to)?;
            ensure!([left(w, first)?, left(w, last)?] == [was[1], was[0]], "the two steps did not trade places");
            w.shortcut(Key::Z, false)?;
            ensure!([left(w, first)?, left(w, last)?] == was, "one Undo did not put both back");
            w.shortcut(Key::Z, true)?;
            ensure!(left(w, first)? == was[1], "Redo did not trade them again");
            Ok(())
        });
        Ok(())
    })
}

/// By its words at the left: its number at the right is dragged for itself.
fn part_of(r: Rect) -> [f32; 2] {
    part(r, 0.15, 0.5)
}

fn open_level_of<'a>(run: &'a mut Run, level: &str) -> Result<Walk<'a>> {
    let mut w = run.open_with_world(false)?;
    w.level(level);
    Ok(w)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_whole_look_is_pasted_on_another_as_one_step() -> Result<()> {
    walk("assets-look-paste", |run| {
        let mut w = open_level_of(run, "coagulation")?;
        let mut id = TagId::NULL;
        w.step("open-looks", |w| {
            id = tag(w, *b"hlmt", WARTHOG)?;
            w.until("the looks", |w| w.h.scene.find("###model-looks-0-2").is_ok())?;
            allow_growth(w)
        });
        let look = |w: &mut Walk<'_>, n: usize| -> Result<String> {
            let setup = w.app.inline(|app| app.model_setup(id)).map_err(anyhow::Error::msg)?;
            let v = setup.variants.get(n).context("the look is gone")?;
            let worn: Vec<_> = setup.regions.iter().map(|r| v.wears(&r.name, &r.permutations)).collect();
            let fitted: Vec<_> = v.objects.iter().map(|o| (&o.marker, &o.object)).collect();
            Ok(format!("{worn:?} {fitted:?}"))
        };
        let count = w.app.inline(|app| app.model_setup(id)).map_err(anyhow::Error::msg)?.variants.len();
        let all = (0..count).map(|n| look(&mut w, n)).collect::<Result<Vec<_>>>()?;
        let to = all.iter().position(|v| *v != all[0]).context("every look of the Warthog is the same")?;
        let column = |w: &mut Walk<'_>, n: usize| -> Result<()> {
            w.click(&format!("###model-looks-0-{}", 2 + n))?;
            w.h.hold(Key::ModShift, true);
            let down = (0..4).try_for_each(|_| w.key(Key::PageDown));
            w.h.hold(Key::ModShift, false);
            down
        };
        w.step("paste-look", |w| {
            column(w, 0)?;
            w.shortcut(Key::C, false)?;
            column(w, to)?;
            w.shortcut(Key::V, false)?;
            ensure!(look(w, to)? != all[to], "nothing was pasted");
            let pasted = look(w, to)?;
            w.shortcut(Key::Z, false)?;
            ensure!(look(w, to)? == all[to], "one Undo did not put the whole look back");
            w.shortcut(Key::Z, true)?;
            ensure!(look(w, to)? == pasted, "Redo did not paste it again");
            Ok(())
        });
        Ok(())
    })
}
