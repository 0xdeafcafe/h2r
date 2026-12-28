//! Preview light choices and the floor samples of the open level
//! (docs/apps/studio/level-lights.md, "The light of an object's picture").

use std::sync::Arc;

use game_render::native_objects_glue::host::{FloorTexels, LightRules};
use scenario_edit::native_view::NativeLoad;
use serde_json::{Value, json};
use tags::object::Context;

use super::App;
use super::art_reads::SCENERY;
use super::object_light::{DAYLIGHT, LightKey, STUDIO};
use super::pose_background::Backdrop;
use super::pose_level::stage_way;
use super::pose_spots::{Spot, SpotKind, level_spots};
use crate::viewport::level::Loading;

/// A sandy floor in the open on a clear late morning, the sun high to the
/// left of where an object faces. The numbers are ours, chosen by eye in the
/// units the game keeps a floor in: no level of the game holds them.
const MORNING: FloorTexels = FloorTexels { page: [0.80, 0.76, 0.70], base: [0.45, 0.42, 0.36], way: [0.338, -0.338, 0.578] };

/// How far over a spot the floor under it is looked for: a starting
/// location lies on the floor, or a little in it.
const OVER: f32 = 0.25;

/// A start that gives less than this much of the light the level's best
/// spot does is in the shade.
const SHADE: f32 = 0.5;

/// How long a picture that is read back waits for the level's lights.
const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// A light an object can stand in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Light {
    pub name: String,
    /// What spot of the level it is of; none for the built-in choices.
    pub kind: Option<SpotKind>,
    /// The floor there. Its way is from an object that faces +x.
    floor: Option<FloorTexels>,
    /// How bright the level's own rules make an object there; none where
    /// they were not read, which [`own`] never picks.
    pub bright: Option<f32>,
}

/// How bright `rules` make an object over `floor`: all its light, as the eye
/// weighs the colours.
fn bright(rules: &LightRules, floor: &FloorTexels) -> f32 {
    let light = rules.over(floor, SCENERY).light;
    let whole = |c: usize| light.ambient[c] + light.primary[c] + light.secondary[c];
    0.299 * whole(0) + 0.587 * whole(1) + 0.114 * whole(2)
}

/// The light of the level itself among `all`: its first start, or the
/// brightest start or camera point when that start is in the shade.
fn own(all: &[Light]) -> Option<&Light> {
    let given = || all.iter().filter(|l| matches!(l.kind, Some(SpotKind::Start | SpotKind::Camera)) && l.bright.is_some());
    let best = given().fold(None, |best: Option<&Light>, l| match best {
        Some(b) if b.bright >= l.bright => Some(b),
        _ => Some(l),
    })?;
    let first = given().find(|l| l.kind == Some(SpotKind::Start));
    Some(first.filter(|l| l.bright >= best.bright.map(|b| b * SHADE)).unwrap_or(best))
}

impl Light {
    fn studio() -> Self {
        Self { name: STUDIO.to_owned(), kind: None, floor: None, bright: None }
    }

    fn daylight() -> Self {
        Self { name: DAYLIGHT.to_owned(), kind: None, floor: Some(MORNING), bright: None }
    }

    pub(crate) fn key(&self, brightness: f32, flat: bool) -> LightKey {
        if flat {
            return LightKey::Flat;
        }
        self.floor.map_or_else(|| LightKey::studio(brightness), |floor| LightKey::floor(floor, brightness))
    }

    /// The light of `spot` among `loads`, by `rules` where they are read;
    /// none where no floor is under it.
    fn of(spot: &Spot, loads: &[NativeLoad], rules: Option<&LightRules>) -> Option<Self> {
        let [x, y, z] = spot.position;
        let floor = NativeLoad::level_floor(loads, [x, y, z + OVER])?;
        let floor = FloorTexels { page: floor.page, base: floor.base, way: stage_way(floor.way, spot.facing) };
        let bright = rules.map(|rules| bright(rules, &floor));
        Some(Self { name: spot.name.clone(), kind: Some(spot.kind), floor: Some(floor), bright })
    }

    pub(crate) fn json(&self) -> Value {
        let kind = self.kind.map_or(if self.floor.is_some() { "daylight" } else { "studio" }, SpotKind::name);
        json!({
            "name": self.name, "kind": kind,
            "page": self.floor.map(|floor| floor.page),
            "base": self.floor.map(|floor| floor.base),
            "way": self.floor.map(|floor| floor.way),
            "bright": self.bright
        })
    }
}

/// The lights the open level has.
#[derive(Default)]
pub(crate) struct ObjectLights {
    /// The level read, by [`scenario_edit::Session::world_rev`].
    level: Option<(u64, Loading<Vec<Light>>)>,
    /// Where the World view looked, in which level, and the light there.
    world: Option<(u64, Spot, Option<Light>)>,
}

impl ObjectLights {
    /// The level's lights, or why it has none.
    fn level(&self) -> Result<Vec<Light>, &str> {
        match &self.level {
            Some((_, Loading::Done(Ok(lights)))) => Ok(scenario_edit::render::lock(lights).clone()),
            Some((_, Loading::Done(Err(why)))) => Err(why),
            Some((_, Loading::Waiting(_))) => Err("its lightmaps are being read"),
            None => Err("no level is open"),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Reads the open level's lights when they are not in. A picture calls
    /// it each time it is asked for.
    pub(crate) fn follow_object_lights(&mut self) {
        if !self.session.is_open() {
            (self.object_lights.level, self.object_lights.world) = (None, None);
            return;
        }
        let now = self.session.world_rev();
        self.follow_world_light(now);
        if self.object_lights.level.as_ref().is_none_or(|(of, _)| *of != now) {
            let read = match self.read_object_lights() {
                Ok(read) if self.aside() => Loading::start(read),
                Ok(read) => Loading::Done(read().map(|lights| Arc::new(std::sync::Mutex::new(lights)))),
                Err(why) => Loading::Done(Err(why)),
            };
            self.object_lights.level = Some((now, read));
        }
        if let Some((_, level)) = &mut self.object_lights.level
            && level.poll().is_none()
        {
            crate::perf::keep_drawing("object lights");
        }
    }

    /// The same, here and now, for a picture that is read back: at most
    /// [`WAIT`] for a read that is on its way.
    pub(crate) fn wait_object_lights(&mut self) {
        self.follow_object_lights();
        let until = std::time::Instant::now() + WAIT;
        while let Some((_, level)) = &mut self.object_lights.level
            && level.poll().is_none()
            && std::time::Instant::now() < until
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// What the read of the level's lights takes of the app, and the read.
    fn read_object_lights(&self) -> Result<impl FnOnce() -> Result<Vec<Light>, String> + Send + 'static, String> {
        let map = self.level_map()?;
        let saved = super::disc::open_map_name(self).map(|name| self.pose_map_spots_saved(name)).unwrap_or_default();
        let held = self.session.native_loaded().then(|| self.session.native_world().cloned()).flatten();
        let palette = self.session.scene_palette.clone();
        Ok(move || {
            let (mut map, mut files) = map.open()?;
            let rules = Context::read(&mut map).map_err(|e| e.to_string());
            let rules = rules.and_then(|tags| LightRules::of(&mut map, &tags)).unwrap_or_default();
            let spots = level_spots(&mut map).into_iter().chain(saved);
            let read;
            let loads = match &held {
                Some(loads) => loads.as_slice(),
                None => {
                    let (loads, errors) = scenario_edit::native_view::read_all_with_palette(&mut map, &mut files, palette.as_ref());
                    if let Some((bsp, why)) = errors.first().filter(|_| loads.is_empty()) {
                        return Err(format!("BSP {bsp}: {why}"));
                    }
                    read = loads;
                    read.as_slice()
                }
            };
            Ok(spots.filter_map(|spot| Light::of(&spot, loads, Some(&rules))).collect())
        })
    }

    /// The light of where the World view looks, once the World has drawn the
    /// level.
    fn follow_world_light(&mut self, level: u64) {
        let looks = || {
            let loads = self.session.native_loaded().then(|| self.session.native_world())??;
            Some((self.pose_world_spot(super::disc::open_map_name(self)?).ok()?, loads))
        };
        let Some((spot, loads)) = looks() else {
            self.object_lights.world = None;
            return;
        };
        if !matches!(&self.object_lights.world, Some((of, at, _)) if *of == level && *at == spot) {
            let light = Light::of(&spot, loads, None);
            self.object_lights.world = Some((level, spot, light));
        }
    }

    /// Every light an object can stand in, with the built-in choices first.
    pub(crate) fn object_light_choices(&self) -> Vec<Light> {
        let mut lights = vec![Light::studio(), Light::daylight()];
        lights.extend(self.object_lights.world.as_ref().and_then(|(.., light)| light.clone()));
        lights.extend(self.object_lights.level().unwrap_or_default());
        lights
    }

    pub(crate) fn object_light(&self) -> Light {
        self.object_light_for(self.model_view.backdrop, self.preview_light.picked.as_deref())
    }

    /// The named choice when available, else the backdrop's own light.
    pub(crate) fn object_light_for(&self, backdrop: Backdrop, picked: Option<&str>) -> Light {
        choose(backdrop, picked, &self.object_light_choices())
    }

    pub(crate) fn light_key(&self) -> LightKey {
        self.preview_light_key(self.model_view.backdrop, !self.lit(), super::object_light::DEFAULT_BRIGHTNESS)
    }

    pub(crate) fn preview_light_key(&self, backdrop: Backdrop, flat: bool, metered: f32) -> LightKey {
        if flat {
            return LightKey::Flat;
        }
        self.object_light_for(backdrop, self.preview_light.picked.as_deref()).key(self.preview_light.brightness.resolve(metered), false)
    }

    pub(crate) fn preview_light_needs_level(&self, backdrop: Backdrop, picked: Option<&str>) -> bool {
        picked.map_or(backdrop == Backdrop::Level, |name| {
            !name.eq_ignore_ascii_case(STUDIO) && !name.eq_ignore_ascii_case(DAYLIGHT)
        })
    }

    /// Looks up a light by name without changing the window's choice.
    pub(crate) fn named_object_light(&self, name: &str) -> Result<Light, String> {
        let all = self.object_light_choices();
        all.iter().find(|l| l.name.eq_ignore_ascii_case(name)).cloned().ok_or_else(|| {
            let names: Vec<_> = all.iter().map(|l| l.name.as_str()).collect();
            let why = self.object_lights_wait().map(|why| format!(" ({why})")).unwrap_or_default();
            format!("no light is called {name:?}: one of {}{why}", names.join(", "))
        })
    }

    /// None restores the default of each backdrop.
    pub(crate) fn pick_object_light(&mut self, name: Option<&str>) -> Result<(), String> {
        self.preview_light.picked = name.map(|name| self.named_object_light(name).map(|light| light.name)).transpose()?;
        Ok(())
    }

    /// Puts the pictures in the next light of the list, or the one before.
    pub(crate) fn step_object_light(&mut self, back: bool) {
        let all = self.object_light_choices();
        let now = self.object_light().name;
        let on = all.iter().position(|l| l.name == now).unwrap_or(0);
        let to = (on + if back { all.len() - 1 } else { 1 }) % all.len();
        self.preview_light.picked = Some(all[to].name.clone());
    }

    /// Why the level gives no light yet, for a tip.
    pub(crate) fn object_lights_wait(&self) -> Option<&str> {
        self.object_lights.level().err()
    }
}

fn choose(backdrop: Backdrop, picked: Option<&str>, all: &[Light]) -> Light {
    let named = picked.and_then(|name| all.iter().find(|l| l.name.eq_ignore_ascii_case(name)));
    named.cloned().unwrap_or_else(|| match backdrop {
        Backdrop::Level => own(all).cloned().unwrap_or_else(Light::daylight),
        Backdrop::Grid | Backdrop::Plain => Light::studio(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, kind: SpotKind, bright: f32) -> Light {
        Light { name: name.to_owned(), kind: Some(kind), floor: Some(MORNING), bright: Some(bright) }
    }

    /// The first start is the level's light until it is in the shade: then
    /// the best-lit start or camera point is. A spot that was saved, and
    /// where the World looks, are picked by hand alone.
    #[test]
    fn a_dark_start_gives_way_to_the_best_lit_spot() {
        let mut all = vec![
            Light::daylight(),
            Light { bright: None, ..at("From the World view", SpotKind::World, 0.0) },
            at("Start 1", SpotKind::Start, 0.5),
            at("Start 2", SpotKind::Start, 0.7),
            at("opening", SpotKind::Camera, 0.9),
            at("mine", SpotKind::Saved, 4.0),
        ];
        let name = |all: &[Light]| own(all).map(|l| l.name.clone());
        assert_eq!(name(&all).as_deref(), Some("Start 1"));
        all[2].bright = Some(0.1);
        assert_eq!(name(&all).as_deref(), Some("opening"));
        all[4].bright = Some(0.2);
        assert_eq!(name(&all).as_deref(), Some("Start 2"));
        assert_eq!(name(&all[..2]), None, "a level with neither is in daylight");
    }

    /// More light on the floor makes an object brighter.
    #[test]
    fn a_brighter_floor_lights_more() {
        let rules = LightRules::default();
        let dark = FloorTexels { page: MORNING.page.map(|v| v * 0.1), ..MORNING };
        assert!(bright(&rules, &dark) < SHADE * bright(&rules, &MORNING));
    }

    /// With no level open an object is in daylight, from above, and never so
    /// bright that its colours are lost.
    #[test]
    fn the_unpicked_light_depends_on_the_backdrop() {
        let mut app = App::new();
        app.follow_object_lights();
        assert_eq!(app.object_light().name, STUDIO);
        assert_eq!(app.object_light_choices().len(), 2);
        let all = [Light::studio(), Light::daylight(), at("Start 1", SpotKind::Start, 0.6)];
        assert_eq!(choose(Backdrop::Level, None, &all).name, "Start 1");
        assert_eq!(choose(Backdrop::Level, None, &all[..2]).name, DAYLIGHT);
        assert_eq!(choose(Backdrop::Grid, None, &all).name, STUDIO);
        assert_eq!(choose(Backdrop::Plain, None, &all).name, STUDIO);
        assert_eq!(choose(Backdrop::Level, Some("studio"), &all).name, STUDIO);
        assert_eq!(choose(Backdrop::Plain, Some("start 1"), &all).name, "Start 1");
        assert_eq!(app.object_lights_wait(), Some("no level is open"));
        let lit = LightRules::default().over(&MORNING, 1);
        assert!(lit.light.primary_direction[2] < -0.5, "{lit:?}");
        let whole = |c: usize| lit.light.ambient[c] + lit.light.primary[c] + lit.light.secondary[c];
        assert!((0..3).all(|c| (0.4..1.0).contains(&whole(c))), "{lit:?}");
    }

    #[test]
    fn brightness_changes_a_floor_light_and_only_keys_lit_pictures() {
        let camera = scenario_edit::geometry::Camera::default();
        let rules = LightRules::default();
        let resolve = |key: LightKey| key.resolve(&camera, |floor| rules.over(floor, SCENERY));
        let daylight = Light::daylight();
        let standard = resolve(daylight.key(100.0, false));
        let doubled = resolve(daylight.key(200.0, false));
        assert_eq!(doubled.light.ambient, standard.light.ambient.map(|v| v * 2.0));
        assert_eq!(doubled.light.primary, standard.light.primary.map(|v| v * 2.0));
        assert_eq!(doubled.light.secondary, standard.light.secondary.map(|v| v * 2.0));
        assert_eq!(doubled.light.primary_direction, standard.light.primary_direction);
        assert_eq!(doubled.cast, standard.cast);
        assert_ne!(daylight.key(100.0, false), daylight.key(200.0, false));
        assert_ne!(Light::studio().key(100.0, false), daylight.key(100.0, false));
        assert_eq!(Light::studio().key(100.0, true), daylight.key(200.0, true));
    }

    /// A light the level does not have is refused by the names there are, and
    /// the one picked stays.
    #[test]
    fn a_light_is_picked_by_its_name() {
        let mut app = App::new();
        app.pick_object_light(Some("daylight")).unwrap();
        assert_eq!(app.preview_light.picked.as_deref(), Some(DAYLIGHT));
        let why = app.pick_object_light(Some("Start 9")).unwrap_err();
        assert!(why.contains(DAYLIGHT) && why.contains("no level is open"), "{why}");
        assert_eq!(app.preview_light.picked.as_deref(), Some(DAYLIGHT));
        app.pick_object_light(None).unwrap();
        assert_eq!(app.preview_light.picked, None);
    }

    /// The key goes round the list both ways, from the light the pictures
    /// are in whether or not it was picked.
    #[test]
    fn the_key_goes_round_the_lights() {
        let mut app = App::new();
        let world = Light { bright: None, ..at("From the World view", SpotKind::World, 0.0) };
        let spot = Spot { name: world.name.clone(), kind: SpotKind::World, position: [0.0; 3], facing: 0.0 };
        app.object_lights.world = Some((0, spot, Some(world)));
        assert_eq!(app.object_light().name, STUDIO);
        for want in [DAYLIGHT, "From the World view", STUDIO] {
            app.step_object_light(false);
            assert_eq!(app.object_light().name, want);
        }
        app.step_object_light(true);
        assert_eq!(app.object_light().name, "From the World view");
    }
}
