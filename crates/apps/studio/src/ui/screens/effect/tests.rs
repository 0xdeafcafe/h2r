//! The screen over two invented effects and an invented particle (no game
//! data).

use std::io::Cursor;
use std::path::PathBuf;

use effect_edit::{Shape, Template, keys};
use map::Map;
use map::build::{TagPayload, TagSet};
use tags::defs::{self, Defs, Val};
use tags::effects::function::{Function, FunctionType};

use super::*;
use crate::api::effect::tests::burst_map;
use crate::app::effect_edit::{OWN_CURVES, Paste, own_carries};
use crate::app::fx::PRT3;
use crate::app::{tag_api, tag_tests};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};
use crate::ui::screens::parts::open_tag;

const BURST: &str = r"effe:invented\burst";
const PLUME: &str = r"effe:invented\plume";
const DUST: &str = r"prt3:invented\dust";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-effect-screen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The two effects, and a particle whose curves are each a number that
/// stays as it is.
fn dust_map() -> Vec<u8> {
    let mut map = Map::from_reader(Cursor::new(burst_map())).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    set.add_group(PRT3, None, None);
    let def = Defs::builtin().group(PRT3).unwrap();
    let mut dust = defs::default_record(def);
    let still = Function {
        kind: FunctionType::Constant,
        flags: 0,
        sub_types: [0; 2],
        range: [0.5, 0.5],
        unknown_0c: [0; 8],
        payload: vec![0; FunctionType::Constant.blob_len().unwrap() - 0x14],
    };
    for (field, _) in OWN_CURVES {
        let Some(Val::Struct(property)) = dust.get_mut(field) else { panic!("{field} is a property") };
        *property.get_mut("function").unwrap() = Val::Data(still.to_bytes());
    }
    let root = defs::to_built(def, &dust, &mut |_| None).unwrap();
    set.add_tag(PRT3, r"invented\dust", TagPayload::Built(root)).unwrap();
    set.build().unwrap().0
}

fn opened(dir: &Temp) -> App {
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, dust_map(), tags::registry::Registry::builtin());
    app.dispatch(Action::SetAllowGrowth(true));
    app
}

fn tag(app: &App, name: &str) -> TagId {
    tag_api::find_tag(app.shown_tags(), name).unwrap_or_else(|| panic!("{name}"))
}

/// Opens `name` in a tab.
fn go(app: &mut App, name: &str) -> TagId {
    let (group, path) = name.split_once(':').unwrap();
    let mut actions = Vec::new();
    open_tag(app, FourCC(group.as_bytes().try_into().unwrap()), path, &mut actions);
    for action in actions {
        app.dispatch(action);
    }
    tag(app, name)
}

fn frames(h: &mut Headless, app: &mut App, n: usize) {
    for _ in 0..n {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn click(h: &mut Headless, app: &mut App, on: &str) {
    h.step(app, &Step::Click(on.into(), Mouse::Left)).unwrap_or_else(|e| panic!("{on}: {e}"));
    frames(h, app, 2);
}

fn line_of(app: &App, tag: TagId) -> Timeline {
    app.effect(tag).unwrap().timeline(&|r| app.effect_lasts(r)).unwrap()
}

/// The function `field` of a particle, as its tag has it.
fn function(app: &App, tag: TagId, field: &str) -> Function {
    let fx::Read::Particle(p) = fx::read(app.shown_tags(), tag).unwrap() else { panic!("a particle") };
    let (_, at) = OWN_CURVES.into_iter().find(|(name, _)| *name == field).unwrap();
    p.prop(at).unwrap().function.clone().unwrap()
}

#[test]
fn an_effect_opens_as_a_picture_over_its_timeline() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("opens");
    let mut app = opened(&dir);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let burst = go(&mut app, BURST);
    assert_eq!(front(&app, app.front_page()), Some(Front::Effect(burst)));
    frames(&mut h, &mut app, 4);
    for part in ["tools-effect>##effect-add", "tools-effect>###effect-view-1", "pane-effect-timeline>##effect-snap"] {
        assert!(h.scene.find(part).is_ok(), "{part}");
    }
    assert!(h.scene.find("pane-effect-properties>###effect-comes-out").is_ok());

    let before = app.shown_tags().rev();
    // The local fixture has the burst. The running level in this test
    // has an earlier build without it.
    app.shown_tags_mut().live_datums = Some(std::sync::Arc::default());
    frames(&mut h, &mut app, 2);
    let show = "tools-effect>###effect-show";
    click(&mut h, &mut app, show);
    click(&mut h, &mut app, "###effect-needs");
    assert!(h.scene.find("screen-effect>###effect-reload").is_ok());
    assert!(h.scene.find("pane-effect-timeline>##effect-snap").is_ok());
    click(&mut h, &mut app, show);
    click(&mut h, &mut app, "###effect-local");
    assert_eq!(app.shown_tags().rev(), before);
    assert!(h.scene.find("screen-effect>###effect-reload").is_err());

    // Its fields are a press away, and the tag's own screen has them.
    click(&mut h, &mut app, "tools-effect>###effect-view-1");
    assert_eq!(front(&app, app.front_page()), None);
    assert!(h.scene.find("tools-effect>##effect-add").is_err());
}

#[test]
fn an_effect_with_nothing_in_it_says_what_to_do() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("empty");
    let mut app = opened(&dir);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let plume = go(&mut app, PLUME);
    app.dispatch(Action::Effect(EffectAction::Start { tag: plume, template: Template::Blank }));
    frames(&mut h, &mut app, 4);
    assert!(line_of(&app, plume).items.is_empty());
    assert!(h.scene.find("screen-effect>###effect-start-from").is_ok());

    click(&mut h, &mut app, "screen-effect>###effect-add-particles");
    let items = line_of(&app, plume).items;
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].kind, items[0].start), (Kind::Particles, 0.0));
    assert!(h.scene.find("screen-effect>###effect-add-particles").is_err(), "the picture is in their place");
}

#[test]
fn a_part_with_no_tag_says_so() {
    let dir = Temp::new("wrong");
    let mut app = opened(&dir);
    let burst = tag(&app, BURST);
    let open = Open::read(&app, burst).unwrap();
    let wants = open.line.items.iter().filter(|i| i.kind != Kind::Push).count();
    assert!(wants > 0);
    assert_eq!(open.wrong.len(), wants, "none of them has its tag yet: {:?}", open.wrong);
    assert_eq!(open.ends_before(0), 0.0);
    assert_eq!(open.ends_before(open.line.events.len()), open.line.events.last().unwrap().end);

    // One that is here is right.
    let system = open.line.items.iter().find(|i| i.kind == Kind::Particles).unwrap().id;
    let dust = Reference { group: "prt3".to_owned(), path: r"invented\dust".to_owned() };
    app.dispatch(line::edit(burst, Edit::Reference { item: system, reference: Some(dust) }, None));
    let open = Open::read(&app, burst).unwrap();
    assert_eq!(open.wrong.get(&system), None);
    let source = open.source(system, 0).expect("its first source");
    assert_eq!(source.view.curves.len(), source.lines.len());
    assert!(open.source(system, 99).is_none());
}

#[test]
fn a_copy_lies_at_the_time_of_the_first_and_the_clip_stays() {
    let dir = Temp::new("copy");
    let mut app = opened(&dir);
    let (burst, plume) = (tag(&app, BURST), tag(&app, PLUME));
    let was = line_of(&app, burst);
    let last = was.items.iter().max_by(|a, b| a.start.total_cmp(&b.start)).unwrap();
    let kept = line_of(&app, plume).items[0].clone();
    app.dispatch(Action::Effect(EffectAction::Copy { tag: plume, items: vec![kept.id] }));
    app.dispatch(Action::Effect(EffectAction::Duplicate { tag: burst, items: vec![last.id] }));
    let now = line_of(&app, burst);
    assert_eq!(now.items.len(), was.items.len() + 1);
    let (of, made) = app.effect_made.clone().expect("what was made is picked");
    assert_eq!((of, made.len()), (burst, 1));
    let made = now.items.iter().find(|i| i.id == made[0]).unwrap();
    assert_eq!(made.kind, last.kind);
    assert!((made.start - last.start).abs() < 1e-6, "{} and {}", made.start, last.start);

    // What was copied before is what is pasted.
    let count = |app: &App| line_of(app, plume).items.iter().filter(|i| i.kind == kept.kind).count();
    let had = count(&app);
    app.dispatch(Action::Effect(EffectAction::Paste { tag: plume, what: Paste::Copied, at: When::Time(0.0) }));
    assert_eq!(count(&app), had + 1);
}

#[test]
fn an_effect_starts_over_from_another() {
    let dir = Temp::new("from");
    let mut app = opened(&dir);
    let (burst, plume) = (tag(&app, BURST), tag(&app, PLUME));
    app.dispatch(Action::Effect(EffectAction::StartFrom { tag: plume, from: burst }));
    let kinds = |app: &App, tag| line_of(app, tag).items.iter().map(|i| (i.kind, i.start)).collect::<Vec<_>>();
    assert_eq!(kinds(&app, plume), kinds(&app, burst));
    assert_eq!(app.effect(plume).unwrap().key().path, r"invented\plume", "it is still itself");
}

#[test]
fn a_particles_own_curve_is_read_and_written() {
    let dir = Temp::new("own");
    let mut app = opened(&dir);
    let dust = tag(&app, DUST);
    let alone = Alone::read(&app, dust);
    assert_eq!(alone.curves().iter().map(|c| c.field).collect::<Vec<_>>(), OWN_CURVES.map(|(field, _)| field));

    app.dispatch(Action::Effect(EffectAction::Curve { tag: dust, field: "size", shape: Shape::number(2.0), run: None }));
    assert_eq!(keys(&function(&app, dust, "size"), own_carries("size")), Shape::number(2.0));
    let colour = keys(&function(&app, dust, "color"), own_carries("color"));
    assert!(matches!(colour, Shape::Colour { .. }), "a colour stays one: {colour:?}");

    let was = Alone::read(&app, dust).own.into_iter().find(|o| o.field == "size").and_then(|o| o.was).expect("it was changed");
    app.dispatch(Action::Effect(EffectAction::CurveBack { tag: dust, field: "size", bytes: was.to_bytes() }));
    assert_eq!(function(&app, dust, "size"), was);
    assert!(Alone::read(&app, dust).own.iter().all(|o| o.was.is_none()), "nothing is changed any more");
}

#[test]
fn a_particle_alone_has_one_track_with_its_curves() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("alone");
    let mut app = opened(&dir);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dust = go(&mut app, DUST);
    assert_eq!(front(&app, app.front_page()), Some(Front::Alone(dust)));
    frames(&mut h, &mut app, 4);
    assert!(h.scene.find("tools-effect>###effect-within").is_ok(), "an effect to see it in");
    assert!(h.scene.find("tools-effect>##effect-add").is_err(), "there is nothing to add to it");
}
