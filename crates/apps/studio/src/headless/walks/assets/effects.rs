//! Effects and colours: every drawn control.
//! Real clicks on real assets, checked against what the editor holds.
use effect_edit::key_curves::Keyed;
use effect_edit::{CurveName, CurveView, EFFE, EffectTag, Item, ItemId, Kind, Shape, Template, Timeline};

use super::*;
use crate::app::Action;
use crate::app::effect_edit::EffectAction;
use crate::script::Button;
use crate::ui::kit::colour::many;

const STAGE: &str = "###effect-stage";
const SWATCH: &str = "##effect-colour_lower-field-swatch";

fn effect(w: &Walk<'_>, id: TagId) -> Result<EffectTag> {
    w.app.effect(id).map_err(anyhow::Error::msg)
}

fn line(w: &Walk<'_>, id: TagId) -> Result<Timeline> {
    Ok(effect(w, id)?.timeline(&|_| None)?)
}

/// An effect of the level that sends out particles and can be changed.
fn burst(w: &Walk<'_>) -> Result<(String, ItemId)> {
    let tags = w.app.tags.tags().iter().filter(|t| t.group == EFFE && w.app.tags.refusal(t.id).is_none());
    for t in tags {
        let Ok(line) = line(w, t.id) else { continue };
        let first = line.items.iter().find(|i| i.kind == Kind::Particles && i.reference.is_some());
        let made = |i: &&Item| curves(w, t.id, i.id).is_ok_and(|all| {
            let many = all.iter().find(|c| c.id.curve == CurveName::SpawnRate);
            many.is_some_and(|c| matches!(&c.shape, Shape::Number { value: Keyed::Fixed(v), .. } if *v > 0.0))
        });
        // One whose number is plain, so that a drag of it shows.
        if let Some(item) = first.filter(made).filter(|_| line.events.len() < 4) {
            return Ok((t.name.clone(), item.id));
        }
    }
    Err(anyhow!("no effect of {LEVEL} has particles"))
}

fn curves(w: &Walk<'_>, id: TagId, item: ItemId) -> Result<Vec<CurveView>> {
    Ok(effect(w, id)?.emitter(item, 0)?.curves)
}

/// Presses `button`, checks what it did, then undoes it and does it again.
fn changes(w: &mut Walk<'_>, id: TagId, button: &str, is: impl Fn(&Timeline, &Timeline) -> bool) -> Result<()> {
    let was = line(w, id)?;
    w.click(button)?;
    w.input(Step::Wait(4))?;
    let now = line(w, id)?;
    ensure!(is(&was, &now), "{button} did not do what it says");
    w.shortcut(Key::Z, false)?;
    ensure!(line(w, id)? == was, "{button} did not undo as one step");
    w.shortcut(Key::Z, true)?;
    ensure!(line(w, id)? == now, "{button} did not redo");
    w.shortcut(Key::Z, false)
}

/// The first part drawn whose name starts and ends so.
fn named(w: &Walk<'_>, start: &str, end: &str) -> Result<String> {
    let found = w.h.scene.items.iter().find(|i| i.label.starts_with(start) && i.label.ends_with(end));
    found.map(|i| i.label.clone()).with_context(|| format!("no {start}...{end}"))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_drawn_effect_page_is_worked_by_hand() -> Result<()> {
    walk("assets-effect-page", |run| {
        let mut w = open_level(run)?;
        let (mut id, mut item) = (TagId::NULL, None);
        w.step("open-effect", |w| {
            allow_growth(w)?;
            let (path, first) = burst(w)?;
            id = tag(w, EFFE.0, &path)?;
            item = Some(first);
            w.until("the effect", |w| w.h.scene.find(STAGE).is_ok() && w.h.scene.find("###effect-comes-out").is_ok())
        });
        let item = item.context("no effect opened")?;
        let first = curves(&w, id, item)?;
        w.step("play", |w| {
            w.click("##effect-start")?;
            w.input(Step::Wait(4))?;
            let still = w.last.clone();
            w.click("##effect-play")?;
            w.input(Step::Wait(30))?;
            w.click("##effect-play")?;
            stage_change(w, &still, STAGE)
        });
        w.step("speed-repeat-again", |w| {
            w.click("###effect-speed")?;
            w.click("###menu-effect-speed-3")?;
            w.click("##effect-repeat")?;
            w.click("##effect-repeat")?;
            w.click("##effect-again")?;
            w.input(Step::Wait(5))?;
            w.click("##effect-play")
        });
        w.step("show", |w| {
            let plain = w.last.clone();
            w.click("###effect-show")?;
            w.click("###effect-backdrop")?;
            w.input(Step::Wait(10))?;
            w.key(Key::Escape)?;
            stage_change(w, &plain, STAGE)
        });
        w.step("scale-a-curve", |w| {
            let number = named(w, "##effect-curve-", "-all")?;
            let [x, y] = center(rect(w, &number)?);
            drag(w, [x, y], [x + 30.0, y])?;
            w.input(Step::Wait(4))?;
            ensure!(curves(w, id, item)? != first, "the curve did not scale");
            let scaled = curves(w, id, item)?;
            w.shortcut(Key::Z, false)?;
            ensure!(curves(w, id, item)? == first, "the drag is more than one step");
            w.shortcut(Key::Z, true)?;
            ensure!(curves(w, id, item)? == scaled, "the drag did not redo");
            Ok(())
        });
        w.step("put-the-curve-back", |w| {
            let number = named(w, "##effect-curve-", "-all")?;
            let mark = number.replace("-curve-all", "-mark");
            w.click(&mark)?;
            w.input(Step::Wait(4))?;
            ensure!(curves(w, id, item)? == first, "the mark did not put the curve back");
            w.shortcut(Key::Z, false)?;
            ensure!(curves(w, id, item)? != first, "putting it back did not undo");
            Ok(())
        });
        let kept = curves(&w, id, item)?;
        w.step("add", |w| {
            w.click("##effect-add")?;
            changes(w, id, "###menu-add-0", |was, now| now.items.len() == was.items.len() + 1)
        });
        w.step("another-event", |w| {
            w.click("##effect-line-start")?;
            changes(w, id, "##effect-event", |was, now| now.events.len() == was.events.len() + 1)
        });
        w.step("clips-curves-snap-fit", |w| {
            let clips = w.last.clone();
            w.click("###effect-line-view-1")?;
            w.input(Step::Wait(5))?;
            stage_change(w, &clips, "win:pane-effect-timeline")?;
            w.click("###effect-line-view-0")?;
            w.click("##effect-snap")?;
            w.click("##effect-snap")?;
            w.click("##effect-line-fit")
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            let (path, _) = burst(w)?;
            let id = tag(w, EFFE.0, &path)?;
            ensure!(curves(w, id, item)? == kept, "the curve is not as it was saved");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn an_empty_effect_says_what_to_do_and_repeats() -> Result<()> {
    walk("assets-effect-empty", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("nothing-in-it", |w| {
            allow_growth(w)?;
            let (path, _) = burst(w)?;
            id = tag(w, EFFE.0, &path)?;
            // The level has no effect with nothing in it: this one is emptied.
            w.app.dispatch(Action::Effect(EffectAction::Start { tag: id, template: Template::Blank }));
            w.until("the empty page", |w| w.h.scene.find("###effect-add-particles").is_ok())?;
            ensure!(w.h.scene.find("###effect-start-from").is_ok(), "no way to start from another");
            ensure!(w.h.scene.find("###effect-used-by").is_ok(), "nothing says what uses it");
            Ok(())
        });
        w.step("repeats", |w| {
            changes(w, id, "##effect-repeat-on", |was, now| now.loops != was.loops)
        });
        w.step("add-particles", |w| {
            w.click("###effect-add-particles")?;
            w.input(Step::Wait(4))?;
            let items = line(w, id)?.items;
            ensure!(items.len() == 1 && items[0].kind == Kind::Particles, "no particles were added");
            w.shortcut(Key::Z, false)?;
            ensure!(line(w, id)?.items.is_empty(), "adding them did not undo");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_drawn_colour_picker_is_worked_by_hand() -> Result<()> {
    const FIELD: &str = "colour_lower";
    walk("assets-colour-picker", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-picker", |w| {
            id = tag(w, *b"deca", METAL)?;
            w.until("decal preview", |w| w.h.scene.find(STAGE).is_ok())?;
            with_probe(w, &[SWATCH], |w| w.click(SWATCH))
        });
        let first = input_bytes(&w, id, FIELD)?;
        w.step("wheel", |w| {
            let wheel = rect(w, "##colour-wheel-field")?;
            w.click(&point(part(wheel, 0.68, 0.46)))?;
            ensure!(input_bytes(w, id, FIELD)? != first, "the wheel changed nothing");
            Ok(())
        });
        let turned = input_bytes(&w, id, FIELD)?;
        w.step("hold-before", |w| {
            w.input(Step::Move("##colour-before".into()))?;
            w.input(Step::Down)?;
            w.input(Step::Sleep(500))?;
            w.input(Step::Wait(30))?;
            let held = input_bytes(w, id, FIELD)?;
            w.input(Step::Up)?;
            w.input(Step::Wait(4))?;
            ensure!(held == first, "holding Before does not show what it was");
            ensure!(input_bytes(w, id, FIELD)? == turned, "letting go did not put the colour back");
            Ok(())
        });
        w.step("before-and-now", |w| {
            w.click("##colour-before")?;
            ensure!(input_bytes(w, id, FIELD)? == first, "Before did not go back");
            w.click("##colour-wheel-field")?;
            let now = input_bytes(w, id, FIELD)?;
            w.key(Key::X)?;
            ensure!(input_bytes(w, id, FIELD)? == first, "X did not show what it was");
            w.key(Key::X)?;
            ensure!(input_bytes(w, id, FIELD)? == now, "X did not go back to what it is");
            Ok(())
        });
        w.step("bars", |w| {
            for (tab, bar) in [("###colour-bars-1", "##colour-hue"), ("###colour-bars-0", "##colour-red")] {
                w.click(tab)?;
                let was = input_bytes(w, id, FIELD)?;
                let at = rect(w, bar)?;
                w.click(&point(part(at, 0.3, 0.5)))?;
                let low = input_bytes(w, id, FIELD)?;
                w.click(&point(part(at, 0.8, 0.5)))?;
                ensure!(low != was || input_bytes(w, id, FIELD)? != low, "{bar} changes nothing");
            }
            Ok(())
        });
        w.step("keep-in-yours", |w| {
            let count = |w: &mut Walk<'_>| -> usize { w.app.colour_sets().iter().map(|s| s.swatches.len()).sum() };
            let was = count(w);
            w.click("##colour-keep")?;
            w.input(Step::Wait(5))?;
            ensure!(count(w) > was, "the star kept nothing");
            Ok(())
        });
        w.step("escape", |w| {
            w.key(Key::Escape)?;
            ensure!(input_bytes(w, id, FIELD)? == first, "Escape did not put the colour back");
            Ok(())
        });
        w.step("find-where-used", |w| {
            with_probe(w, &[SWATCH], |w| w.click(SWATCH))?;
            let chip = named(w, "##colour-chip-", "-0")?;
            w.input(Step::Click(chip, Button::Right))?;
            w.click("###menu-find")?;
            w.until("what has the colour", |_| many::is_open())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn many_colours_turn_together_by_the_arrows() -> Result<()> {
    walk("assets-colour-many", |run| {
        let mut w = run.open()?;
        w.step("open", |w| {
            w.choose_level(LEVEL)?;
            command(w, ">Change colours together")?;
            w.until("the level's colours", |_| many::is_open())
        });
        w.step("arrows", |w| {
            // The name of a pane has the keyboard in it and no part of it.
            w.click("###colour-many-leave")?;
            w.click("###colour-many-leave")?;
            w.input(Step::Wait(3))?;
            ensure!(!many::changed(), "folding a band changed a colour");
            w.key(Key::RightArrow)?;
            w.input(Step::Wait(3))?;
            ensure!(many::changed(), "Right did not turn the hue");
            ensure!(many::count()[0] > 0, "no colour changed");
            Ok(())
        });
        w.step("put-back", |w| {
            w.click("###colour-many-back")?;
            w.input(Step::Wait(3))?;
            ensure!(!many::changed(), "Put back left a change");
            Ok(())
        });
        Ok(())
    })
}
