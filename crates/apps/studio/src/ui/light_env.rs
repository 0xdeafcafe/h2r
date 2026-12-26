//! The Environment tool's day (docs/apps/studio/light-lens.md, "The day"
//! and "Sun"): the day as a bar of sky with the sun on its arc, the times
//! of day and the cloud covers as tiles, and the Sun section (the ball,
//! the yaw and pitch dials, the strength, the sweep and the sun's
//! elevation over the day). The clock also accepts a time or a preset by name.
//! The state and the store are `app::environment`'s, the cloud cover
//! `app::clouds`'s: each control here calls the setter the viewport's
//! time bar calls.
mod clusters;

mod exposure;
mod night;

use timeline::host_clock::Instant;

use dear_imgui_rs::Ui;
use native_render::sun_cycle;
use sky_light::environment::EnvDoc;

use super::controls::{self, Dial, HeadAction, Mark, PageHead, Thumb, ToolItem, ViewState, WriteChip};
use crate::app::App;
use crate::app::clouds;
use crate::app::environment::{self as env, CycleKind, SunAt};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, ButtonKind, ValueBar};

/// Keep a typed time stable while a day cycle runs or a frame redraws.
#[derive(Default)]
pub(super) struct Clock {
    map: Option<String>,
    value: String,
    editing: bool,
}

impl Clock {
    fn draw(&mut self, ui: &Ui, app: &mut App, hour: f32, scripted: bool) {
        let map = app.pairing.environment.map.clone();
        if self.map != map || !self.editing {
            self.value = env::clock(hour);
            self.map = map;
        }
        let mut step = 0;
        let entered;
        {
            let _off = theme::off_if(ui, scripted, "The scenario's script sets the sun");
            ui.set_next_item_width(72.);
            entered = ui.input_text("##day-clock", &mut self.value)
                .enter_returns_true(true).auto_select_all(true).build();
            self.editing = ui.is_item_active() && !entered;
            ui.set_item_tooltip("Type 18:30, 6pm or sunset and press Return");
            for (id, label, delta) in [("earlier", "−15m", -15), ("later", "+15m", 15)] {
                ui.same_line();
                if controls::ghost(ui, label, id) { step = delta; }
            }
        }
        let showing = app.pairing.engine.lighting_shown();
        let other = super::light::other_lighting(showing);
        let label = format!("Compare with {}", other.label());
        if ui.content_region_avail()[0] > 290. { ui.same_line(); }
        if controls::action(ui, &label, "env-compare") {
            env::compare(app, other == crate::play::engine::Lighting::Retail);
        }
        ui.set_item_tooltip(format!(
            "Show this view under {}: {}. The time, the sun and the cycle stay as they are",
            other.label(),
            super::light::lighting_words(other),
        ));
        if entered || step != 0 {
            let value = if entered { env::hour_of(&self.value) } else { Some(offset_time(hour, step)) };
            let result = match value {
                Some(h) => env::set_hour(app, h).err(),
                None => Some("Enter a clock time such as 18:30 or a preset such as dusk".into()),
            };
            app.pairing.environment.said = result;
        }
    }
}

fn offset_time(hour: f32, minutes: i32) -> f32 {
    (hour + minutes as f32 / 60.).rem_euclid(24.)
}

/// The sky bar's height and the widest it grows.
const DAY_HEIGHT: f32 = 56.0;
const WIDTH_MAX: f32 = 520.0;
/// A preset tile's picture.
const TILE: [f32; 2] = [64.0, 40.0];
/// The ball's size.
const BALL: f32 = 96.0;
/// The elevation graph's height.
const PATH_HEIGHT: f32 = 44.0;

/// The narrowest and widest a preset tile grows, and the gap between tiles
/// (`controls::thumbnail_grid`'s). A tile's picture keeps [`TILE`]'s shape.
const TILE_MIN: f32 = 64.0;
const TILE_MAX: f32 = 96.0;
const TILE_GAP: f32 = 6.0;

/// The columns `n` tiles `w` wide take in `avail`, so that their rows
/// are even: five at most three a row are 3 and 2, never 4 and 1.
fn even_columns(n: usize, avail: f32, w: f32) -> usize {
    let fit = (((avail + TILE_GAP) / (w + TILE_GAP)).floor() as usize).max(1);
    let n = n.max(1);
    n.div_ceil(n.div_ceil(fit))
}

/// The tile width the time and the cloud rows share in `avail`: the
/// longest row (`most` tiles) spread over its even columns, so both rows
/// line up under the sky bar, [`TILE_MIN`] to [`TILE_MAX`].
fn tile_width(most: usize, avail: f32) -> f32 {
    let cols = even_columns(most, avail, TILE_MIN);
    ((avail - TILE_GAP * (cols - 1) as f32) / cols as f32).floor().clamp(TILE_MIN, TILE_MAX)
}

/// The width the preset rows lay out in: the sky bar's.
fn rows_width(ui: &Ui) -> f32 {
    ui.content_region_avail()[0].clamp(160.0, WIDTH_MAX)
}

/// Preset tiles `w` wide in even rows (each row its own grid, so none
/// wraps to leave one tile alone). The index clicked.
fn preset_rows(
    ui: &Ui,
    tiles: &[Thumb],
    selected: Option<usize>,
    w: f32,
    mut picture: impl FnMut(&theme::Paint, usize, [f32; 2], [f32; 2]),
) -> Option<usize> {
    let size = [w, (w * TILE[1] / TILE[0]).round()];
    let cols = even_columns(tiles.len(), rows_width(ui), w);
    let mut picked = None;
    for (r, row) in tiles.chunks(cols).enumerate() {
        let first = r * cols;
        let on = selected.and_then(|s| s.checked_sub(first)).filter(|s| *s < row.len());
        if let Some(i) = controls::thumbnail_grid(ui, row, on, size, |dl, i, a, b| picture(dl, first + i, a, b)) {
            picked = Some(first + i);
        }
    }
    picked
}

/// The cloud covers offered as tiles: a name and the share of sky.
pub(super) const COVERS: [(&str, f32); 4] = [("Clear", 0.0), ("Scattered", 0.3), ("Broken", 0.6), ("Overcast", 1.0)];

/// The cycle speeds' short names, in `env::SPEEDS`' order.
const SPEED_NAMES: [&str; 5] = ["1 min", "6 min", "24 min", "2 h", "Real"];

/// Which of `presets` stands at `value`, within `slack`.
pub(super) fn preset_at(presets: &[(&str, f32)], value: f32, slack: f32) -> Option<usize> {
    presets.iter().position(|(_, v)| (*v - value).abs() <= slack)
}

/// Keep what a setter said, when it said something.
fn say(app: &mut App, said: Option<String>) {
    if said.is_some() {
        app.pairing.environment.said = said;
    }
}

/// The day: the sky bar (drag the sun along the day) and the times of
/// day as tiles. With no map it says why and draws nothing else.
pub(super) fn day(ui: &Ui, app: &mut App, clock: &mut Clock) {
    if let Err(why) = env::ensure(app) {
        theme::empty_inline(ui, theme::icon::MAP, "No scenario open", &why, None);
        return;
    }
    let kind = app.pairing.environment.draft.kind;
    let scripted = kind == CycleKind::Scripted;
    let hour = app.pairing.environment.hour_now(Instant::now());
    let cover = clouds::cover(app).map_or(0.3, |(c, _)| c);
    let draft = &app.pairing.environment.draft;
    let own = kind == CycleKind::Static && draft.hour.is_none() && draft.sun.is_none();
    let custom = draft.sun.is_some();
    let width = ui.content_region_avail()[0].clamp(160.0, WIDTH_MAX);

    let mut said = None;
    clock.draw(ui, app, hour, scripted);
    let picked = {
        let _off = theme::off_if(ui, scripted, "The scenario's script sets the sun");
        let mut time = (hour / 24.0).clamp(0.0, 1.0);
        if controls::sky_bar(ui, "env-time", &mut time, [width, DAY_HEIGHT]) {
            said = env::set_hour(app, time * 24.0).err();
        }
        let mut tiles: Vec<Thumb> = env::PRESETS
            .iter()
            .map(|(name, h)| {
                Thumb::new(format!("env-preset-{}", name.to_lowercase()), *name, format!("{name}: the sun at {}", env::clock(*h)))
            })
            .collect();
        tiles.push(Thumb::new("env-preset-own", "Sky's own", "The sky's own sun, as retail draws it"));
        let selected = if own {
            Some(env::PRESETS.len())
        } else if kind == CycleKind::Static && !custom {
            preset_at(&env::PRESETS, hour, 0.01)
        } else {
            None
        };
        let w = tile_width(tiles.len().max(COVERS.len()), rows_width(ui));
        preset_rows(ui, &tiles, selected, w, |dl, i, a, b| match env::PRESETS.get(i) {
            Some((_, h)) => controls::sky_thumb(dl, a, b, h / 24.0, cover),
            None => {
                controls::sky_thumb(dl, a, b, 0.5, cover);
                let centre = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
                controls::paint_mark(ui, dl, Mark::Font(theme::icon::SPARKLES), centre, theme::TEXT);
            }
        })
    };
    if let Some(i) = picked {
        said = match env::PRESETS.get(i) {
            Some((_, h)) => env::set_hour(app, *h).err(),
            None => sky_own(app),
        };
    }
    if scripted {
        controls::note(ui, "The map's script moves the sun", None);
    }
    say(app, said);
}

/// The sky's own sun, as retail draws it: a static sun at no hour.
fn sky_own(app: &mut App) -> Option<String> {
    if app.pairing.environment.draft.kind == CycleKind::Cycle
        && let Err(why) = env::set_playing(app, false)
    {
        return Some(why);
    }
    crate::app::environment_undo::note_draft(app);
    let draft = &mut app.pairing.environment.draft;
    draft.hour = None;
    draft.sun = None;
    env::apply(app).err()
}

/// The cloud covers as tiles, each the sky now under that much cloud.
pub(super) fn cloud_presets(ui: &Ui, app: &mut App) {
    if env::ensure(app).is_err() {
        return;
    }
    let hour = app.pairing.environment.hour_now(Instant::now());
    let cover = clouds::cover(app).map(|(c, _)| c);
    let tiles: Vec<Thumb> = COVERS
        .iter()
        .map(|(name, c)| {
            Thumb::new(format!("env-cover-{}", name.to_lowercase()), *name, format!("{name}: {:.0}% of the sky is cloud", c * 100.0))
        })
        .collect();
    let selected = cover.and_then(|c| preset_at(&COVERS, c, 0.05));
    let w = tile_width((env::PRESETS.len() + 1).max(COVERS.len()), rows_width(ui));
    let picked = preset_rows(ui, &tiles, selected, w, |dl, i, a, b| {
        controls::sky_thumb(dl, a, b, hour / 24.0, COVERS[i.min(COVERS.len() - 1)].1);
    });
    if let Some(i) = picked {
        let said = clouds::set_cover(app, Some(COVERS[i].1), true).err();
        say(app, said);
    }
}

/// The sun's `[yaw, pitch]` now, degrees: the preview's when the map's
/// world reads, else the day path's at this hour or the dragged sun's.
fn sun_angles(app: &mut App, now: Instant) -> [f32; 2] {
    if let Some(p) = env::preview_now(app, now) {
        return env::angles_of(p.to_sun);
    }
    match app.pairing.environment.sun_at(now) {
        SunAt::Angles(a) => a,
        SunAt::Hour(h) => {
            let p = sun_cycle::pose(h);
            [p.yaw, p.pitch]
        }
        SunAt::Own => app.pairing.engine.sun.tag.unwrap_or([0.0, 45.0]),
    }
}

/// The Sun section: the ball to drag the sun round, its yaw and pitch as
/// dials, its strength, the sweep and its speed, and the sun's elevation
/// over the day, which scrubs the hour.
pub(super) fn sun(ui: &Ui, app: &mut App) {
    if env::ensure(app).is_err() {
        return;
    }
    let now = Instant::now();
    let kind = app.pairing.environment.draft.kind;
    if kind == CycleKind::Scripted {
        theme::empty_inline(
            ui,
            theme::icon::SCROLL,
            "The script moves the sun",
            "This scenario's script sets the time of day, so the sun is not set here.",
            None,
        );
        return;
    }
    let [mut yaw, mut pitch] = sun_angles(app, now);
    let mut strength = app.pairing.environment.draft.strength;
    let mut playing = app.pairing.environment.playing();
    let custom = app.pairing.environment.draft.sun.is_some();
    let period = app.pairing.environment.draft.period_minutes;
    let mut speed = env::SPEEDS.iter().position(|(_, m)| (*m - period).abs() < 1e-3).unwrap_or(usize::MAX);
    let hour = app.pairing.environment.hour_now(now);

    let mut moved = controls::direction_ball(ui, "env-sun-ball", &mut yaw, &mut pitch, BALL, -90.0);
    let mut said = None;
    let (mut set_strength, mut set_playing, mut set_speed, mut reset) = (false, false, false, false);
    ui.same_line();
    ui.group(|| {
        let turn = Dial { label: "Yaw", lo: 0.0, hi: 360.0, unit: "\u{b0}", decimals: 0, compass: true };
        moved |= controls::dial(ui, "env-sun-yaw", &mut yaw, turn);
        ui.same_line();
        let tilt = Dial { label: "Pitch", lo: -90.0, hi: 90.0, unit: "\u{b0}", decimals: 0, compass: false };
        moved |= controls::dial(ui, "env-sun-pitch", &mut pitch, tilt);
        if custom {
            ui.same_line();
            let back = ToolItem::new(Mark::Font(theme::icon::UNDO), "env-sun-reset", "Back to the day's path at this hour");
            reset = controls::icon_tool(ui, &back);
        }
        let bar = ValueBar { label: "Strength", lo: 0.0, hi: crate::play::sun::SCALE_MAX, decimals: 2, unit: "\u{d7}" };
        set_strength = controls::value_bar(ui, "env-strength", &mut strength, 150.0, bar);
        ui.set_item_tooltip("The sun's strength by day (1: the sky's); night fades it to 0");
    });
    // The sweep and its speeds under the ball and dials, as wide as the
    // day's curve under them; a speed menu when the tabs do not fit.
    let width = ui.content_region_avail()[0].clamp(160.0, WIDTH_MAX);
    let left = ui.cursor_screen_pos()[0];
    set_playing = controls::icon_toggle(ui, Mark::Drawn(ToolGlyph::Sweep), "env-sweep", "Run the day round and round", &mut playing);
    ui.same_line();
    let room = left + width - ui.cursor_screen_pos()[0];
    if let Some(i) = controls::choice(ui, "Speed", &SPEED_NAMES, "env-speed", speed, room) {
        speed = i;
        set_speed = true;
    }
    ui.set_item_tooltip("Real minutes one whole day lasts while the sweep runs");
    if moved {
        said = env::set_sun(app, yaw, pitch).err();
    }
    if reset {
        said = env::reset_sun(app).err();
    }
    if set_strength {
        said = env::set_strength(app, strength).err();
    }
    if set_playing {
        said = env::set_playing(app, playing).err();
    }
    if set_speed && let Some((_, minutes)) = env::SPEEDS.get(speed) {
        said = env::set_speed(app, *minutes).err();
    }

    // The sun's elevation over the day; a drag along it scrubs the hour.
    let heights: Vec<f32> = (0..=48).map(|i| sun_cycle::pose(i as f32 * 0.5).pitch).collect();
    if let Some(at) = controls::mini_curve(ui, "env-sun-path", &heights, [width, PATH_HEIGHT], Some(hour / 24.0)) {
        said = env::set_hour(app, at * 24.0).err();
    }
    ui.set_item_tooltip("The sun's height over the day: drag along it to scrub the hour");
    say(app, said);
}

/// Where the open map's environment is written and how much of it is not
/// yet: the write chip's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EnvWrite {
    /// The file, as the chip names it: `environment/<map>.json`.
    pub file: String,
    /// The draft's values its file does not hold yet ([`unsaved`]), and
    /// the fields of each cloud or world draft over its source.
    pub unsaved: usize,
    /// Each cloud or world draft over its source: what and its package,
    /// and the source file Save writes it into.
    pub sources: Vec<(String, String)>,
}

/// The values that differ between two docs' JSON, leaf by leaf: a key one
/// side lacks counts once, and a list (the 3D sky's bodies and edits)
/// counts once however much of it changed.
fn changed_values(a: &serde_json::Value, b: &serde_json::Value) -> usize {
    use serde_json::Value;
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let only_y = y.keys().filter(|k| !x.contains_key(*k));
            x.keys()
                .chain(only_y)
                .map(|k| changed_values(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null)))
                .sum()
        }
        _ => usize::from(a != b),
    }
}

/// The draft's values not in its file (none saved: the game's own), from
/// the docs themselves as `EnvState::dirty` compares them, the clouds left
/// out (they are the `clds` tag's): 0 exactly when nothing is unsaved.
pub(super) fn unsaved(draft: &EnvDoc, saved: Option<&EnvDoc>) -> usize {
    let timed = |d: &EnvDoc| EnvDoc { clouds: Default::default(), ..d.clone() };
    let base = saved.cloned().unwrap_or_default();
    let (a, b) = (timed(draft), timed(&base));
    if a.same_file(&b) { 0 } else { changed_values(&a.json(), &b.json()).max(1) }
}

/// The last two parts of `place`: `environment/<map>.json`.
pub(super) fn short_file(place: &str) -> String {
    let parts: Vec<&str> = place.rsplit(['/', '\\']).take(2).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// Where the open map's environment goes and what is unsaved; `None` with
/// no map. The count holds the time of day's values and each cloud or
/// world draft over its source (`EnvState::cloud_draft`,
/// `EnvState::world_source_draft`), which `sources` names with the file
/// each saves into.
pub(super) fn env_write(app: &mut App) -> Option<EnvWrite> {
    let map = env::ensure(app).ok()?;
    let place = env::store(app).place(&map);
    // Read the tags (cached), so a draft counts whichever tab is in front.
    let _ = clouds::find(app);
    let _ = crate::app::world_tag::find(app);
    let state = &app.pairing.environment;
    let timed = if state.dirty() { unsaved(&state.draft, state.saved.as_ref()) } else { 0 };
    let mut sources = Vec::new();
    if let Some(item) = state.cloud_draft() {
        sources.push((format!("clouds \u{b7} {}", item.package()), item.file().display().to_string(), state.draft.clouds.len().max(1)));
    }
    if let (Some(item), Some(now)) = (state.world_source_draft(), state.world_draft) {
        let saved = state.world_tag.as_ref().and_then(|t| t.saved).unwrap_or(now);
        let n = crate::app::world_tag::changed(&saved, &now).len().max(1);
        sources.push((format!("world \u{b7} {}", item.package()), item.file().display().to_string(), n));
    }
    let unsaved = timed + sources.iter().map(|s| s.2).sum::<usize>();
    let sources = sources.into_iter().map(|(what, file, _)| (what, file)).collect();
    Some(EnvWrite { file: short_file(&place), unsaved, sources })
}

/// Saves the time of day and each cloud or world draft
/// (`environment::save_all`); `failed` keeps why one did not, until a
/// save goes through or nothing is left unsaved.
pub(super) fn save_env(app: &mut App, failed: &mut Option<String>) {
    *failed = env::save_all(app).err();
}

/// The tool's header (the data-view kit's, `controls::page_header`): the
/// write chip (the file the environment is kept in, where edits
/// go and how many are unsaved, from the real comparison, a cloud or world
/// draft over its source counted and named under it) and Save, Revert and
/// Reset to game, greyed with the reason. The dock's head names the tool,
/// so the header has no title of its own. A failed save is a Failed band
/// under it with the reason and Save again.
pub(super) fn header(ui: &Ui, app: &mut App, failed: &mut Option<String>) {
    let write = env_write(app);
    if write.as_ref().is_some_and(|w| w.unsaved == 0) {
        *failed = None;
    }
    let unsaved = write.as_ref().map_or(0, |w| w.unsaved);
    let off = (unsaved == 0).then_some("Nothing changed since the last save");
    let reset_off = (!env::overridden(app)).then_some("Everything is the game's own already");
    let actions = [
        HeadAction { text: "Save", id: "env-save", kind: ButtonKind::Primary, off },
        HeadAction { text: "Revert", id: "env-revert", kind: ButtonKind::Secondary, off },
        HeadAction { text: "Reset to game", id: "env-reset-game", kind: ButtonKind::Secondary, off: reset_off },
    ];
    let shown: &[HeadAction<'_>] = if write.is_some() { &actions } else { &[] };
    let head = PageHead {
        glyph: theme::type_glyph::level_tab(crate::app::level_tab::LevelTab::Environment),
        // The dock's head over the panel names the tool.
        title: "",
        kind: "Time, sky and light",
        // The write chip names the file (`environment/<map>.json`): a
        // second, full path beside it only repeated its end.
        path: "",
        write: write.as_ref().map(|w| WriteChip::To { package: &w.file, scope: "This map", unsaved: w.unsaved }),
        actions: shown,
    };
    let mut said = None;
    match controls::page_header(ui, &head) {
        Some(0) => save_env(app, failed),
        Some(1) => said = env::revert_all(app).err(),
        Some(2) => env::reset_to_game(app),
        _ => {}
    }
    // The cloud and world drafts the count holds: Save writes each into
    // its source, beside the time of day's file.
    for (what, file) in write.iter().flat_map(|w| &w.sources) {
        let line = format!("Unsaved {what}: Save writes {file}");
        let room = ui.content_region_avail()[0].max(1.0);
        controls::note(ui, &controls::fit_text(ui, &line, room), Some(theme::WARN));
        ui.set_item_tooltip(&line);
    }
    if let Some(why) = failed.clone()
        && controls::view_state(ui, ViewState::Failed, "The environment was not saved", &why, Some(("Save again", "env-save-again")))
    {
        save_env(app, failed);
    }
    say(app, said);
}

/// The tool's foot: what the last change said, when it said something, and
/// the level's lighting kept current in the background. Whether the
/// environment is saved is the header's write chip alone.
pub(super) fn foot(ui: &Ui, app: &mut App) {
    if env::ensure(app).is_err() {
        return;
    }
    if let Some(line) = app.pairing.environment.said.clone() {
        // A long line ends in an ellipsis; the tooltip holds the whole.
        let room = ui.content_region_avail()[0].max(1.0);
        controls::readout(ui, &controls::fit_text(ui, &line, room), None);
        ui.set_item_tooltip(&line);
    }
    // The level's lighting, kept current in the background (`app::light_bake_auto`).
    if let Some(words) = app.light_bake_words(crate::app::light_bake_auto::now_ms()) {
        controls::note(ui, &words, Some(theme::DIM));
    }
}

/// Per-map settings under World.
pub(super) fn night_controls(ui: &Ui, app: &mut App) {
    exposure::draw(ui, app);
    night::draw(ui, app);
}

/// Under Sun: the shadow coverage, then cluster light
/// (docs/apps/studio/cluster-light.md).
pub(super) fn shadows(ui: &Ui, app: &mut App) {
    shadow_coverage(ui, app);
    clusters::section(ui, app);
}

fn shadow_coverage(ui: &Ui, app: &mut App) {
    let s = &mut app.pairing.environment.shadows;
    s.wanted = true;
    theme::group_header(ui, "Shadow coverage");
    let Some(c) = &s.coverage else {
        ui.text_wrapped(s.note.as_deref().unwrap_or("Waiting for the game's shadow maps"));
        return;
    };
    for (label, centre, half, texel) in [
        ("Level's shadow map", c.centre, c.half, c.texel),
        ("Moving objects' map", c.moving_centre, c.moving_half, c.moving_texel),
    ] {
        controls::note(ui, &coverage_line(label, half, texel), Some(theme::TEXT));
        controls::note(ui, &format!("Centred at   {:.1}   {:.1}   {:.1} world units", centre[0], centre[1], centre[2]), Some(theme::DIM));
    }
    let [x, y, z] = c.to_light;
    controls::note(ui, &format!("Towards the sun   {x:.2}   {y:.2}   {z:.2}"), Some(theme::DIM));
    controls::note(ui, &format!("Fades out   {:.1} to {:.1} world units from the camera", c.fade[0], c.fade[1]), Some(theme::DIM));
    if let Some(r) = &c.redraw {
        controls::note(ui, &format!("Redrawing for a new sun   {} of {} bands", r.bands_done, r.bands), Some(theme::TEXT));
    }
}

/// One shadow map's line: how much of the world it covers and the size of
/// one texel, in world units (`native_render::sun_world::SunCoverage`).
fn coverage_line(label: &str, half: f32, texel: f32) -> String {
    format!("{label}   {:.1} world units across   {texel:.3} world units a texel", 2.0 * half)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minute_steps_cross_midnight() {
        assert_eq!(offset_time(23.75, 15), 0.0);
        assert_eq!(offset_time(0.0, -15), 23.75);
    }

    #[test]
    fn a_tile_is_selected_only_at_its_own_value() {
        assert_eq!(preset_at(&env::PRESETS, 12.0, 0.01), Some(1));
        assert_eq!(preset_at(&env::PRESETS, 12.4, 0.01), None);
        assert_eq!(preset_at(&COVERS, 0.62, 0.05), Some(2));
        assert_eq!(preset_at(&COVERS, 0.45, 0.05), None);
    }

    /// The time and cloud rows share one tile width and wrap evenly: one column
    /// fewer would need another row, and a row never overruns its width.
    #[test]
    fn the_preset_rows_wrap_evenly_at_one_tile_width() {
        let times = env::PRESETS.len() + 1;
        // Wide: the five time tiles fill the bar in one row, at most TILE_MAX.
        let w = tile_width(times, WIDTH_MAX);
        assert_eq!(w, TILE_MAX);
        assert_eq!((even_columns(times, WIDTH_MAX, w), even_columns(COVERS.len(), WIDTH_MAX, w)), (5, 4));
        // Room for four at the smallest: 3 and 2, and the covers 2 and 2.
        let avail = 4.0 * TILE_MIN + 3.0 * TILE_GAP;
        let w = tile_width(times, avail);
        assert_eq!(even_columns(times, avail, w), 3);
        assert_eq!(even_columns(COVERS.len(), avail, w), 2);
        for (n, at) in [(times, avail), (COVERS.len(), avail), (times, 160.0), (times, 300.0), (COVERS.len(), 300.0)] {
            let w = tile_width(times, at);
            let cols = even_columns(n, at, w);
            assert!(cols as f32 * w + (cols - 1) as f32 * TILE_GAP <= at.max(TILE_MIN), "{n} tiles in {at}");
            // Even: one column fewer would need another row.
            assert!((cols - 1) * n.div_ceil(cols) < n, "{n} tiles in {at}: {cols} columns leave a short last row");
        }
        assert_eq!(even_columns(0, 300.0, TILE_MIN), 1);
    }

    #[test]
    fn the_covers_run_clear_to_overcast_and_each_speed_has_a_short_name() {
        assert_eq!((COVERS[0].1, COVERS[COVERS.len() - 1].1), (0.0, 1.0));
        assert!(COVERS.windows(2).all(|w| w[0].1 < w[1].1));
        assert_eq!(SPEED_NAMES.len(), env::SPEEDS.len());
    }

    /// A shadow map's line gives its reach and texel in world units.
    #[test]
    fn a_shadow_maps_line_says_its_units() {
        assert_eq!(
            coverage_line("Level's shadow map", 400.0, 0.4),
            "Level's shadow map   800.0 world units across   0.400 world units a texel"
        );
    }

    /// The write chip's count is the draft's values its file lacks, from
    /// the docs themselves: 0 exactly when they match, the clouds (the
    /// `clds` tag's) left out, and a sun or a list one change each.
    #[test]
    fn the_unsaved_count_compares_the_draft_with_its_file() {
        let saved = EnvDoc::default();
        assert_eq!(unsaved(&saved, Some(&saved)), 0);
        assert_eq!(unsaved(&saved, None), 0, "nothing saved and nothing changed");
        let mut draft = saved.clone();
        draft.clouds.insert("coverage".into(), 0.8);
        assert_eq!(unsaved(&draft, Some(&saved)), 0, "the clouds are the clds tag's");
        draft.hour = Some(18.0);
        draft.strength = 1.5;
        assert_eq!(unsaved(&draft, Some(&saved)), 2);
        draft.sun = Some([90.0, 30.0]);
        assert_eq!(unsaved(&draft, None), 3, "a dragged sun is one change");
        // Saved: the file holds the draft.
        assert_eq!(unsaved(&draft, Some(&draft)), 0);
        let (a, b) = (serde_json::json!({"x": [1, 2], "y": {"z": 1}}), serde_json::json!({"x": [1, 3], "w": 2}));
        assert_eq!(changed_values(&a, &b), 3, "the list once, y.z gone, w new");
    }

    /// The chip names the file by its folder and name; the whole path is
    /// the header's path line, cut in the middle there when long.
    #[test]
    fn the_chip_names_the_environment_file_short() {
        let long = "/Users/someone/Library/Application Support/h2recomp/a/very/long/data/root/environment/05a_deltaapproach.json";
        assert_eq!(short_file(long), "environment/05a_deltaapproach.json");
        assert_eq!(short_file("C:\\data\\environment\\ascension.json"), "environment/ascension.json");
        assert_eq!(short_file("ascension.json"), "ascension.json");
    }
}
