//! The Graphics page's settings (docs/engine/native-render/post/graphics-options.md, "The
//! rows" and "The preset"): the Defs of the rows, the preset kept
//! equal to what the rows below it make, and the names the renderer's
//! options are read from (`render_glue::render_options`). The Lighting row
//! also sets the renderer's shadows and lightmaps
//! (`native_render::options::RenderOptions::set_lighting`); none of them
//! is a setting of its own.
//!
//! Every row is render-only: `Scope::View`, `Tier::User`, `Apply::Live`,
//! default Retail (or Off) but for the few that say why they start on. Its variable is its lock, as LOD Distance's
//! is. `content/ui/settings/graphics.yaml` lists the rows and the values
//! each offers ([`page`]); Video's Graphics row opens a screen of ours with
//! those rows ([`crate::video_screen`]). No `Def` names a `Menu`, since
//! the page lists its rows from that file.
//!
//! **The preset** is derived, never chosen apart from its rows: a change to
//! a row sets the preset to what the rows now are (Retail, Enhanced, or
//! Custom when they match neither), and choosing Retail or Enhanced
//! writes every row. [`install`] wires both ways over the store, so the
//! file, `h2 settings get` and the page agree. `H2_GRAPHICS` locks the
//! preset and runs the rows with its values (`Store::force`).

use std::sync::{Arc, LazyLock, Weak};

use settings::{Apply, Choice, Def, Kind, Scope, Store, Tier, Value};

use crate::ui_kit::inject::settings::SettingsDoc;

const fn choice(value: i64, name: &'static str, label: &'static str) -> Choice {
    Choice { value, name, label }
}

/// The `Def` of a Graphics row with these choices and its variable.
macro_rules! row {
    ($key:literal, $label:literal, $help:literal, $env:literal, $parse:expr, [$($c:expr),+ $(,)?]) => {
        row!($key, $label, $help, $env, $parse, [$($c),+], &[])
    };
    ($key:literal, $label:literal, $help:literal, $env:literal, $parse:expr, [$($c:expr),+ $(,)?], $aliases:expr) => {
        Def {
            key: $key,
            label: $label,
            help: $help,
            kind: Kind::Choice(&[$($c),+]),
            default: Value::Int(0),
            env: Some($env),
            flag: None,
            aliases: $aliases,
            parse_env: $parse,
            apply: Apply::Live,
            scope: Scope::View,
            tier: Tier::User,
            menu: None,
        }
    };
}

pub static PRESET: Def = row!(
    "graphics.preset",
    "Graphics",
    "Retail is the game as it shipped. Enhanced turns on the sharper rows below. Custom shows \
     when a row below matches neither; changing a row sets it to Custom.",
    "H2_GRAPHICS",
    None,
    [choice(0, "retail", "Retail"), choice(1, "enhanced", "Enhanced"), choice(2, "custom", "Custom")]
);

/// Lighting: one row for the level's light, its lamps and its shadows
/// (docs/engine/native-render/post/graphics-options.md,
/// "Lighting"). Retail by default until our lightmaps match retail up close.
pub static LIGHTING: Def = row!(
    "graphics.lighting",
    "Lighting",
    "Retail is the game as it shipped: its own lightmaps, lights and shadows. Evolve lights the level \
     live from its sky, the sun with its moving shadow and the lamps, with no baked light, for \
     a small cost a frame.",
    "H2_LIGHTING",
    Some(lighting_env),
    [choice(0, "retail", "Retail"), choice(2, "dynamic", "Evolve")],
    LIGHTING_ALIASES
);

/// The names of the removed Evolved value: a file (or `H2_LIGHTING`) that
/// says `evolved` or `vibey` runs Dynamic, and the row's next save writes
/// `dynamic`.
const LIGHTING_ALIASES: &[(&str, Value)] = &[("evolved", Value::Int(2)), ("vibey", Value::Int(2))];

pub static REFLECTIONS: Def = row!(
    "graphics.reflections",
    "Reflections",
    "Planar draws the world and objects in the ocean's mirror: 1 to 3 ms more on ocean views. Full also \
     traces the screen for shiny materials: 1 to 2.5 ms more (estimates).",
    "H2_REFLECTIONS",
    None,
    [choice(0, "retail", "Retail"), choice(1, "planar", "Planar"), choice(2, "full", "Full")]
);

/// Anti-Aliasing starts on Edge (SMAA 1x): the sharper picture is the
/// game the player gets unasked; Off draws as the game did.
pub static ANTI_ALIASING: Def = Def {
    default: Value::Int(1),
    ..row!(
        "graphics.anti_aliasing",
        "Anti-Aliasing",
        "Edge smooths jagged edges with one pass before the HUD: about 0.5 ms a frame at 4x (an estimate).",
        "H2_AA",
        None,
        [choice(0, "off", "Off"), choice(1, "edge", "Edge")]
    )
};

/// Texture Filtering starts at 16x, on the world and on objects.
pub static TEXTURE_FILTERING: Def = Def {
    default: Value::Int(3),
    ..row!(
        "graphics.texture_filtering",
        "Texture Filtering",
        "Keeps textures sharp at a slant. 4x, 8x and 16x cost 0.3 to 1 ms a frame at 4x (an estimate).",
        "H2_ANISO",
        None,
        [
            choice(0, "retail", "Retail"),
            choice(1, "4x", "4x"),
            choice(2, "8x", "8x"),
            choice(3, "16x", "16x"),
        ]
    )
};

/// Glamour is the one row that defaults to On: it is an enhancement over
/// retail that the player gets unasked, and Off is the retail look. The
/// Retail preset writes Off, the Enhanced preset On.
pub static GLAMOUR: Def = Def {
    default: Value::Int(1),
    ..row!(
        "graphics.glamour",
        "Glamour",
        "On blooms bright highlights, adds a glare around the sun, softens the brightest whites and \
         lifts contrast and colour a little: about 0.5 ms a frame at 4x, per eye in a headset \
         (an estimate). Off is the game as it shipped.",
        "H2_GLAMOUR",
        None,
        [choice(0, "off", "Off"), choice(1, "on", "On")]
    )
};

/// Clouds: a sky's own clouds as a layer of air, marched in place of the
/// painted ones (docs/engine/native-render/post/clouds.md); Off draws the
/// painted ones whole. Fast marches the layer at a third of the picture
/// each way, and draws a level's mist with fewer cells. On by default and
/// in both presets; Lighting Retail draws the painted clouds whatever the
/// row says.
pub static CLOUDS: Def = Def {
    default: Value::Int(1),
    ..row!(
        "graphics.clouds",
        "Clouds",
        "On gives the sky's own clouds depth under Evolve lighting, in the same places and colours: \
         about 2 to 3 ms a frame at 4K, per eye in a headset (an estimate). Fast draws them and \
         ground mist a little softer for about a third less. Off keeps the painted clouds.",
        "H2_CLOUDS",
        None,
        [choice(0, "off", "Off"), choice(1, "on", "On"), choice(2, "fast", "Fast")]
    )
};

/// Sun Glare: the glare around the sun that Glamour adds, as a row of its
/// own. On by default; it has no effect with Glamour Off.
pub static SUN_GLARE: Def = Def {
    default: Value::Int(1),
    ..row!(
        "graphics.sun_glare",
        "Sun Glare",
        "On adds a warm glare around the sun when it is in view, with Glamour on: about 0.1 ms a frame \
         at 4x (an estimate). Off leaves the sun as the game drew it.",
        "H2_SUN_GLARE",
        None,
        [choice(0, "off", "Off"), choice(1, "on", "On")]
    )
};

/// Lightmap Filtering: Bicubic reads the world's lightmap with four
/// bilinear taps, the same colours without the texel blocks. On by default.
pub static LIGHTMAP_FILTERING: Def = Def {
    default: Value::Int(1),
    ..row!(
        "graphics.lightmap_filtering",
        "Lightmap Filtering",
        "Bicubic smooths the world's baked light so it shows no blocks up close: about 0.2 ms a frame \
         at 4x (an estimate). Retail is the game's own filter.",
        "H2_LIGHTMAP",
        None,
        [choice(0, "retail", "Retail"), choice(1, "bicubic", "Bicubic")]
    )
};

/// Sharpen: a mild luma-only sharpen in Glamour's composite. On by default;
/// it has no effect with Glamour Off.
pub static SHARPEN: Def = Def {
    default: Value::Int(1),
    ..row!(
        "graphics.sharpen",
        "Sharpen",
        "On sharpens fine detail a little, on brightness only, with Glamour on: about 0.1 ms a frame at \
         4x (an estimate). Off leaves the picture as it is.",
        "H2_SHARPEN",
        None,
        [choice(0, "off", "Off"), choice(1, "on", "On")]
    )
};

/// Soft Particles: a particle fades over a share of its own radius as it
/// nears the surface behind it, instead of a hard cut where it meets the
/// floor or a wall, and glass in front of it hides it as a wall does
/// (docs/engine/native-render/objects/native-particles.md, "Soft particles"
/// and "Surfaces in front"). Halo 2 retail had neither. On by default.
pub static SOFT_PARTICLES: Def = Def {
    default: Value::Int(1),
    ..row!(
        "graphics.soft_particles",
        "Soft Particles",
        "On fades smoke and sparks where they meet the floor or a wall, with no hard edge, and glass in \
         front of them hides them: about 0.1 ms a frame (an estimate). Off is the game's own hard cut.",
        "H2_SOFT_PARTICLES",
        None,
        [choice(0, "off", "Off"), choice(1, "on", "On")]
    )
};

/// VR Resolution: the headset eye's size as a percentage of the headset's
/// recommended per-eye size (a Quest 3's 2064x2208), and with it the stream's
/// bitrate (`frame_types::vr_resolution`, docs/extensions/game/vr-head-look.md,
/// "Resolution"). Not one of the preset's rows: it costs pixels on the
/// headset and the encoder, not a look, so the presets leave it.
pub static VR_RESOLUTION: Def = Def {
    default: Value::Int(frame_types::vr_resolution::DEFAULT as i64),
    ..row!(
        "graphics.vr_resolution",
        "VR Resolution",
        "How many pixels each eye of the headset stream has, against the headset's own recommended size. \
         Lower is lighter on the Mac and the Wi-Fi; 125 is the default. Live.",
        "H2_VR_RESOLUTION",
        None,
        [choice(50, "50", "50%"), choice(75, "75", "75%"), choice(100, "100", "100%"), choice(125, "125", "125%")]
    )
};

/// `H2_LIGHTING` also takes the relight review values
/// (docs/engine/native-render/lighting/relighting-review.md): launch values with no row, read
/// by `native_render::lighting`; here they leave the row at Retail. `dynamic` is a row value.
fn lighting_env(text: &str) -> Result<Value, String> {
    let t = text.trim();
    // The relight review values are launch values with no row
    // (native_render reads them): the row stays at Retail.
    if ["relight-on", "relight-off"].iter().any(|v| t.eq_ignore_ascii_case(v)) {
        return Ok(Value::Int(0));
    }
    LIGHTING.parse(t)
}

/// The rows below the preset, in the page's order: each is the field of
/// `native_render::options::RenderOptions` it feeds
/// (`native_render::options::ROW_FIELDS`) and its `Def`.
pub static ROWS: [(&str, &Def); 10] = [
    ("lighting", &LIGHTING),
    ("reflections", &REFLECTIONS),
    ("anti_aliasing", &ANTI_ALIASING),
    ("texture_filtering", &TEXTURE_FILTERING),
    ("glamour", &GLAMOUR),
    ("clouds", &CLOUDS),
    ("sun_glare", &SUN_GLARE),
    ("lightmap_filtering", &LIGHTMAP_FILTERING),
    ("sharpen", &SHARPEN),
    ("soft_particles", &SOFT_PARTICLES),
];

/// Every Graphics setting, the preset first (for `setting_defs::ALL`).
pub static DEFS: [&Def; 12] = [
    &PRESET,
    &LIGHTING,
    &REFLECTIONS,
    &ANTI_ALIASING,
    &TEXTURE_FILTERING,
    &GLAMOUR,
    &CLOUDS,
    &SUN_GLARE,
    &LIGHTMAP_FILTERING,
    &SHARPEN,
    &SOFT_PARTICLES,
    &VR_RESOLUTION,
];

/// The Graphics page's file, `settings/graphics.yaml` of the `ui` package:
/// its rows in order, each with the values whose stage is built
/// (docs/engine/native-render/post/graphics-options.md, "Menu, schema and
/// variables").
fn page_file() -> &'static str {
    crate::ui_kit::data::docs::page("graphics")
}

/// A row of the Graphics page: its setting and the values the page offers
/// (the `Def` holds every value, so a variable or `h2 settings set` can
/// name one whose stage is not built).
#[derive(Clone, Copy, Debug)]
pub struct PageRow {
    pub def: &'static Def,
    pub offered: &'static [i64],
}

/// The Graphics page's rows, in the file's order, the preset first. An
/// error names what the file got wrong.
pub fn page() -> Result<&'static [PageRow], String> {
    static PAGE: LazyLock<Result<Vec<PageRow>, String>> = LazyLock::new(|| page_of(page_file()));
    PAGE.as_deref().map_err(Clone::clone)
}

fn page_of(text: &str) -> Result<Vec<PageRow>, String> {
    let doc = SettingsDoc::parse("graphics", text)?;
    doc.settings
        .iter()
        .map(|s| {
            let def = s
                .feed
                .strip_prefix("store.")
                .and_then(|key| DEFS.iter().copied().find(|d| d.key == key))
                .ok_or_else(|| format!("graphics.yaml: {}: {:?} is not a Graphics setting", s.key, s.feed))?;
            let offered: Vec<i64> = s.options.iter().map(|o| i64::from(o.value)).collect();
            if let Some(bad) = offered.iter().find(|v| def.check(Value::Int(**v)).is_err()) {
                return Err(format!("graphics.yaml: {}: {bad} is not a value of {}", s.key, def.key));
            }
            Ok(PageRow { def, offered: offered.leak() })
        })
        .collect()
}

/// The rows' values under each preset, in [`ROWS`] order
/// (`native_render::options::RenderOptions::default` and `ENHANCED`):
/// Enhanced is Lighting Dynamic, Edge, 16x, Glamour, Sun Glare, Bicubic
/// Sharpen and Soft Particles, with Reflections Retail. Clouds is On in
/// both: Lighting Retail draws the painted clouds whatever it says, so
/// raising Lighting alone gives the clouds their depth.
pub const RETAIL: [i64; 10] = [0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
pub const ENHANCED: [i64; 10] = [2, 0, 1, 3, 1, 1, 1, 1, 1, 1];

/// The preset's value for rows holding `values`.
pub fn preset_of(values: [i64; 10]) -> i64 {
    if values == RETAIL {
        0
    } else if values == ENHANCED {
        1
    } else {
        2
    }
}

/// The values the rows show now.
fn shown(store: &Store) -> Option<[i64; 10]> {
    let mut out = [0; 10];
    for (slot, (_, def)) in out.iter_mut().zip(ROWS) {
        *slot = store.state(def.key)?.shown.as_int()?;
    }
    Some(out)
}

/// The preset, set to what the rows are.
fn sync(store: &Store) {
    if let Some(values) = shown(store) {
        let _ = store.set(PRESET.key, Value::Int(preset_of(values)));
    }
}

/// Choosing Retail or Enhanced writes every row; Custom changes none.
fn choose(store: &Store, preset: i64) {
    let values = match preset {
        0 => RETAIL,
        1 => ENHANCED,
        _ => return,
    };
    for ((_, def), v) in ROWS.iter().zip(values) {
        let _ = store.set(def.key, Value::Int(v));
    }
}

/// Keeps the preset and the rows equal, over `store`, from now on. A preset
/// locked by `H2_GRAPHICS` runs its rows' values (a row with a variable of
/// its own keeps it).
pub fn install(store: &Arc<Store>) {
    if let Some(st) = store.state(PRESET.key)
        && st.locked
        && let Some(values) = match st.value.as_int() {
            Some(0) => Some(RETAIL),
            Some(1) => Some(ENHANCED),
            _ => None,
        }
    {
        for ((_, def), v) in ROWS.iter().zip(values) {
            if store.state(def.key).is_some_and(|s| !s.locked) {
                let _ = store.force(def.key, Value::Int(v), "H2_GRAPHICS");
            }
        }
    }
    sync(store);
    let weak: Weak<Store> = Arc::downgrade(store);
    for (_, def) in ROWS {
        let weak = weak.clone();
        store.on_change(def.key, move |_| {
            if let Some(store) = weak.upgrade() {
                sync(&store);
            }
        });
    }
    store.on_change(PRESET.key, move |v| {
        if let (Some(store), Some(preset)) = (weak.upgrade(), v.as_int()) {
            choose(&store, preset);
            sync(&store);
        }
    });
}

/// The name of the choice of `def` holding `value`.
pub fn choice_name(def: &Def, value: i64) -> Option<&'static str> {
    match &def.kind {
        Kind::Choice(choices) => choices.iter().find(|c| c.value == value).map(|c| c.name),
        _ => None,
    }
}

/// The name of `value`, or of the row's default when `value` is none of
/// its values: a value the game does not know runs as the default
/// (docs/engine/native-render/post/graphics-options.md, "Known values").
pub fn name_or_default(def: &Def, value: i64) -> &'static str {
    choice_name(def, value)
        .or_else(|| def.default.as_int().and_then(|d| choice_name(def, d)))
        .expect("a row's default is one of its values")
}

/// Each row's field and the name of the value `store` holds, for
/// `RenderOptions::apply`.
pub fn names(store: &Store) -> Result<[(&'static str, &'static str); 10], String> {
    let mut out = [("", ""); 10];
    for (slot, (field, def)) in out.iter_mut().zip(ROWS) {
        let value = store
            .get(def.key)
            .and_then(Value::as_int)
            .ok_or_else(|| format!("{}: not in the store", def.key))?;
        let name = choice_name(def, value).ok_or_else(|| format!("{}: {value} is not one of its values", def.key))?;
        *slot = (field, name);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Arc<Store> {
        let s = Arc::new(Store::defaults(&crate::setting_defs::defs()));
        install(&s);
        s
    }

    fn with_env(vars: &'static [(&'static str, &'static str)]) -> (Arc<Store>, Vec<settings::Problem>) {
        let env = move |k: &str| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned());
        let (s, problems) = Store::load(&crate::setting_defs::defs(), None, &env, &[]);
        let s = Arc::new(s);
        install(&s);
        (s, problems)
    }

    fn get(s: &Store, def: &Def) -> i64 {
        s.get(def.key).unwrap().as_int().unwrap()
    }

    #[test]
    fn every_row_defaults_to_its_player_value_and_is_render_only() {
        let s = store();
        for def in DEFS {
            // Glamour, Clouds and the crisp set (Anti-Aliasing Edge, Texture Filtering 16x, Sun Glare,
            // Lightmap Filtering Bicubic, Sharpen, Soft Particles) default to On; VR Resolution
            // is a size, 125 percent, and a row of its own. The rest, Lighting too, are Retail
            // (or Off).
            let default = match def.key {
                k if k == TEXTURE_FILTERING.key => 3,
                k if [GLAMOUR.key, CLOUDS.key, ANTI_ALIASING.key, SUN_GLARE.key, LIGHTMAP_FILTERING.key, SHARPEN.key, SOFT_PARTICLES.key]
                    .contains(&k) =>
                {
                    1
                }
                k if k == VR_RESOLUTION.key => 125,
                _ => 0,
            };
            assert_eq!(def.default, Value::Int(default), "{}", def.key);
            assert_eq!((def.scope, def.tier, def.apply), (Scope::View, Tier::User, Apply::Live), "{}", def.key);
            assert!(def.env.is_some() && def.menu.is_none(), "{}", def.key);
            if def.key == LIGHTING.key {
                // Dynamic has no measured frame time yet.
                assert!(def.help.contains("cost a frame"), "{} names its cost", def.key);
            } else if def.key != PRESET.key && def.key != VR_RESOLUTION.key {
                assert!(def.help.contains("ms"), "{} names its cost", def.key);
            }
            // The preset reads Custom: the crisp set is on with the rest at Retail.
            assert_eq!(get(&s, def), if def.key == PRESET.key { 2 } else { default });
        }
        assert_eq!(
            DEFS.map(|d| d.env.unwrap()),
            ["H2_GRAPHICS", "H2_LIGHTING", "H2_REFLECTIONS", "H2_AA", "H2_ANISO", "H2_GLAMOUR", "H2_CLOUDS", "H2_SUN_GLARE", "H2_LIGHTMAP", "H2_SHARPEN", "H2_SOFT_PARTICLES", "H2_VR_RESOLUTION"]
        );
        assert_eq!(names(&s).unwrap()[0], ("lighting", "retail"));
        // The knobs the Lighting row drives are no settings.
        for key in ["graphics.shadows", "graphics.lightmaps"] {
            assert!(crate::setting_defs::ALL.iter().all(|d| d.key != key), "{key}");
        }
    }

    /// The page offers the Reflections values whose stage is built:
    /// Retail, Planar (`native_render::frame_graph::mirror`) and Full
    /// (`native_render::frame_graph::reflections`).
    #[test]
    fn the_page_offers_planar_and_full() {
        let page = page_file();
        let offered = |label: &str| page.lines().any(|l| l.trim_start().starts_with("- {") && l.contains(&format!("label: \"{label}\"")));
        assert_eq!(choice_name(&REFLECTIONS, 1), Some("planar"));
        assert!(offered("Planar"));
        assert_eq!(choice_name(&REFLECTIONS, 2), Some("full"));
        assert!(offered("Full"));
    }

    /// The page's rows are the settings, the preset first, each
    /// offering the file's values under the `Def`'s own labels.
    #[test]
    fn the_page_lists_every_setting_with_the_values_it_offers() {
        let rows = page().unwrap();
        assert_eq!(rows.iter().map(|r| r.def.key).collect::<Vec<_>>(), DEFS.map(|d| d.key));
        let offered = |def: &Def| rows.iter().find(|r| r.def.key == def.key).unwrap().offered;
        assert_eq!(offered(&PRESET), [0, 1, 2], "Retail, Enhanced and Custom");
        assert_eq!(offered(&LIGHTING), [0, 2], "Retail and Evolve");
        assert_eq!(offered(&REFLECTIONS), [0, 1, 2], "Retail, Planar and Full");
        assert_eq!(offered(&TEXTURE_FILTERING), [0, 1, 2, 3]);
        assert_eq!(offered(&CLOUDS), [0, 1, 2], "Off, On and Fast");
        assert_eq!(offered(&SUN_GLARE), [0, 1], "Off and On");
        assert_eq!(offered(&LIGHTMAP_FILTERING), [0, 1], "Retail and Bicubic");
        assert_eq!(offered(&SHARPEN), [0, 1], "Off and On");
        assert_eq!(offered(&SOFT_PARTICLES), [0, 1], "Off and On");
        assert_eq!(offered(&VR_RESOLUTION), [50, 75, 100, 125]);
        let doc = SettingsDoc::parse("graphics", page_file()).unwrap();
        for (row, s) in rows.iter().zip(&doc.settings) {
            for o in &s.options {
                assert_eq!(row.def.label(Value::Int(o.value.into())), o.label, "{}", row.def.key);
            }
        }
        assert!(page_of(&page_file().replace("store.graphics.reflections", "store.graphics.fog")).unwrap_err().contains("not a Graphics setting"));
        assert!(page_of(&page_file().replace("{ value: 1, label: \"Planar\" }", "{ value: 9, label: \"Planar\" }")).unwrap_err().contains("9 is not a value"));
    }

    #[test]
    fn a_row_change_makes_the_preset_custom_and_back() {
        let s = store();
        // A fresh store has the crisp set on, which neither preset holds with the rest at Retail.
        assert_eq!(get(&s, &PRESET), 2, "custom: the crisp set is on by default");
        s.set(PRESET.key, Value::Int(0)).unwrap();
        assert_eq!(get(&s, &PRESET), 0, "retail with every row Retail");
        s.set(LIGHTING.key, Value::Int(2)).unwrap();
        assert_eq!(get(&s, &PRESET), 2, "custom");
        s.set(LIGHTING.key, Value::Int(0)).unwrap();
        assert_eq!(get(&s, &PRESET), 0, "retail again");
    }

    #[test]
    fn choosing_a_preset_writes_every_row() {
        let s = store();
        s.set(PRESET.key, Value::Int(1)).unwrap();
        let values: Vec<i64> = ROWS.iter().map(|(_, d)| get(&s, d)).collect();
        assert_eq!(values, ENHANCED);
        assert_eq!(get(&s, &PRESET), 1);
        s.set(PRESET.key, Value::Int(0)).unwrap();
        let values: Vec<i64> = ROWS.iter().map(|(_, d)| get(&s, d)).collect();
        assert_eq!(values, RETAIL);
        // Custom changes no row and the preset reads what the rows are.
        s.set(PRESET.key, Value::Int(2)).unwrap();
        assert_eq!(get(&s, &PRESET), 0);
    }

    #[test]
    fn a_variable_locks_its_row_and_a_bad_one_is_refused_by_name() {
        let (s, problems) = with_env(&[("H2_REFLECTIONS", "full"), ("H2_AA", "sideways")]);
        assert_eq!(get(&s, &REFLECTIONS), 2);
        assert!(s.state(REFLECTIONS.key).unwrap().locked);
        assert_eq!(get(&s, &ANTI_ALIASING), 1, "the bad one is ignored: Edge, the row's default");
        assert!(problems.iter().any(|p| p.message.contains("H2_AA")), "{problems:?}");
        assert_eq!(get(&s, &PRESET), 2, "a locked row the presets do not hold");
    }

    #[test]
    fn the_relight_values_leave_the_lighting_row_at_retail() {
        let (s, problems) = with_env(&[("H2_LIGHTING", "relight-on")]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(get(&s, &LIGHTING), 0);
        const OLD: [(&str, &[(&str, &str)]); 2] = [("evolved", &[("H2_LIGHTING", "evolved")]), ("vibey", &[("H2_LIGHTING", "vibey")])];
        for (old, env) in OLD {
            let (s, problems) = with_env(env);
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(get(&s, &LIGHTING), 2, "{old}, a removed name, reads as Dynamic");
        }
    }

    #[test]
    fn dynamic_is_a_row_value() {
        let (s, problems) = with_env(&[("H2_LIGHTING", "dynamic")]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(get(&s, &LIGHTING), 2);
    }

    /// A value the game does not offer runs the setting at its default,
    /// from the file (which keeps it, for a build that offers it), the
    /// environment and a set. Full is an offered value (slice 8).
    #[test]
    fn an_unknown_reflections_value_runs_as_retail() {
        let dir = std::env::temp_dir().join(format!("h2-gfx-unknown-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        std::fs::write(&path, "[graphics]\nreflections = \"mirror\"\nlighting = \"evolved\"\n").unwrap();
        let (s, problems) = Store::load(&crate::setting_defs::defs(), Some(&path), &|_| None, &[]);
        assert_eq!(get(&s, &REFLECTIONS), 0);
        assert_eq!(get(&s, &LIGHTING), 2, "a removed name reads as Dynamic");
        assert!(problems.iter().any(|p| p.message.contains("graphics.reflections") || p.message.contains("reset to the default")), "{problems:?}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("reflections = \"mirror\""), "kept for a build that offers it: {text}");
        std::fs::write(&path, "[graphics]\nreflections = \"full\"\n").unwrap();
        let (s, problems) = Store::load(&crate::setting_defs::defs(), Some(&path), &|_| None, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(get(&s, &REFLECTIONS), 2, "Full is offered");
        let _ = std::fs::remove_dir_all(&dir);

        let env = |k: &str| (k == "H2_REFLECTIONS").then(|| "mirror".to_owned());
        let (s, problems) = Store::load(&crate::setting_defs::defs(), None, &env, &[]);
        assert_eq!(get(&s, &REFLECTIONS), 0);
        assert!(problems.iter().any(|p| p.message.contains("H2_REFLECTIONS")), "{problems:?}");

        let s = store();
        let out = s.set(REFLECTIONS.key, Value::Int(3)).unwrap();
        assert_eq!(get(&s, &REFLECTIONS), 0);
        assert!(out.reset.is_some_and(|m| m.contains("graphics.reflections") && m.contains("retail")));
    }

    /// The Defs hold exactly the values the page offers, so a press (or the
    /// picker) can never land on one that is not offered.
    #[test]
    fn every_row_holds_only_the_values_the_page_offers_and_steps_among_them() {
        for row in page().unwrap() {
            let held: Vec<i64> = row.def.values().iter().filter_map(|v| v.as_int()).collect();
            assert_eq!(held, row.offered, "{}", row.def.key);
            let mut v = row.def.default;
            for _ in 0..held.len() * 2 {
                v = row.def.next(v);
                assert!(row.offered.contains(&v.as_int().unwrap()), "{}", row.def.key);
            }
        }
    }

    /// The player's raised rows survive a load, a build that does not know
    /// one of them, and a save of another row; a file from before the
    /// Evolved removal runs Dynamic, and the rows the Lighting row took in
    /// (Shadows, Lightmaps, Ambient Occlusion) are read as nothing (Ambient Occlusion is gone).
    #[test]
    fn raised_rows_survive_a_build_that_does_not_know_them() {
        let dir = std::env::temp_dir().join(format!("h2-gfx-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        let load = || {
            let (s, problems) = Store::load(&crate::setting_defs::defs(), Some(&path), &|_| None, &[]);
            let s = Arc::new(s);
            install(&s);
            (s, problems)
        };
        // A removed name of Lighting, the retired rows, and a value of a later build.
        std::fs::write(
            &path,
            "[graphics]\nlighting = \"vibey\"\nshadows = \"ultra\"\nlightmaps = \"rebaked\"\n\
             reflections = \"mirror\"\ntexture_filtering = \"16x\"\n",
        )
        .unwrap();
        let (s, problems) = load();
        assert_eq!(get(&s, &LIGHTING), 2, "vibey is Dynamic");
        assert_eq!(get(&s, &TEXTURE_FILTERING), 3);
        assert_eq!(get(&s, &REFLECTIONS), 0, "runs as Retail here");
        assert_eq!(problems.len(), 1, "only the unknown value, not the retired rows: {problems:?}");
        assert_eq!(get(&s, &PRESET), 1, "Dynamic with the other defaults is Enhanced");
        // Turning Sharpen off takes the preset to Custom and preserves the other rows.
        s.set(SHARPEN.key, Value::Int(0)).unwrap();
        let t: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        let g = &t["graphics"];
        assert_eq!(g["lighting"].as_str(), Some("vibey"));
        assert_eq!(g["reflections"].as_str(), Some("mirror"));
        assert_eq!(g["texture_filtering"].as_str(), Some("16x"));
        assert_eq!(g["sharpen"].as_str(), Some("off"));
        assert_eq!(g["preset"].as_str(), Some("custom"));
        // The next run reads every row back, and the renderer gets them.
        let (s, _) = load();
        let values: Vec<i64> = ROWS.iter().map(|(_, d)| get(&s, d)).collect();
        assert_eq!(values, [2, 0, 1, 3, 1, 1, 1, 1, 0, 1]);
        let names = names(&s).unwrap();
        assert_eq!(names[0], ("lighting", "dynamic"));
        assert_eq!(names[8], ("sharpen", "off"));
        // Choosing Retail on the row writes it over the kept value.
        s.set(REFLECTIONS.key, Value::Int(0)).unwrap();
        let t: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(t["graphics"]["reflections"].as_str(), Some("retail"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_value_names_as_the_rows_default() {
        assert_eq!(name_or_default(&REFLECTIONS, 7), "retail");
        assert_eq!(name_or_default(&REFLECTIONS, 2), "full");
        assert_eq!(name_or_default(&REFLECTIONS, 1), "planar");
        assert_eq!(name_or_default(&LIGHTING, -4), "retail");
    }

    #[test]
    fn dynamic_lighting_is_the_rows_third_value() {
        assert_eq!(lighting_env("dynamic"), Ok(Value::Int(2)));
        assert_eq!(lighting_env("Dynamic"), Ok(Value::Int(2)));
        assert!(LIGHTING.check(Value::Int(2)).is_ok(), "Dynamic is a value of the row");
        assert_eq!(lighting_env("relight-on"), Ok(Value::Int(0)), "the relight review values keep no row");
    }

    #[test]
    fn a_locked_preset_runs_its_rows() {
        let (s, problems) = with_env(&[("H2_GRAPHICS", "enhanced")]);
        assert!(problems.is_empty(), "{problems:?}");
        let values: Vec<i64> = ROWS.iter().map(|(_, d)| get(&s, d)).collect();
        assert_eq!(values, ENHANCED);
        assert_eq!(get(&s, &PRESET), 1);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_rows_and_presets_are_the_renderers_options() {
        use native_render::options::{Preset, ROW_FIELDS, RenderOptions};
        assert_eq!(ROWS.map(|(f, _)| f), ROW_FIELDS);
        let apply = |values: [i64; 10]| {
            let mut o = RenderOptions::default();
            for ((field, def), v) in ROWS.iter().zip(values) {
                o.apply(field, choice_name(def, v).unwrap()).unwrap();
            }
            o
        };
        assert_eq!(apply(RETAIL), RenderOptions::default());
        assert_eq!(apply(ENHANCED), RenderOptions::ENHANCED);
        assert_eq!(Preset::of(&apply(ENHANCED)), Preset::Enhanced);
        // Every value of every row is a name the options parse back to itself.
        for (field, def) in ROWS {
            let Kind::Choice(choices) = &def.kind else { panic!("{}", def.key) };
            for c in choices.iter() {
                let mut o = RenderOptions::default();
                o.apply(field, c.name).unwrap();
                assert_eq!(o.name_of(field), Some(c.name), "{}", def.key);
            }
        }
        // The store's names read into options, the Lighting row's knobs too.
        let s = store();
        s.set(LIGHTING.key, Value::Int(2)).unwrap();
        let mut o = RenderOptions::default();
        for (field, name) in names(&s).unwrap() {
            o.apply(field, name).unwrap();
        }
        assert_eq!(o.shadows, native_render::options::Shadows::Ultra);
        assert_eq!(o.lightmaps, native_render::options::Lightmaps::Retail);
    }
}
