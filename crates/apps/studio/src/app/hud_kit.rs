//! The HUDs packages draw over the game's, as the kit has them
//! (docs/tools/hud-kit/hud-kit.md): their files, what a piece copies of
//! the game's, a new piece's lines, and one drawn at a state. `hud.kit.*`
//! (`api::hud_kit`) and the HUD and menu screen both work on these.
//!
//! What a piece copies is read from the kit's own map
//! ([`hud_kit::Source::synthetic`]): its widgets are invented, with the
//! placement of retail's, so nothing here needs the disc.

use std::path::{Path, PathBuf};

#[cfg(not(feature = "native"))]
use hostfs::PathExt;
use hostfs as fs;
use hud_edit::Mode;
use hud_kit::model::{Anchor, Art, Hud, HudRef, Origin, Value as Cell, Values};
use hud_kit::{Describe, Source, data, layout::Profile, pieces, preview, views};
use map::{FourCC, TagQuery};

use super::App;
use super::package_hud::NewPiece;

/// What the name of a HUD's file ends with.
const ENDS: &str = ".hud.yaml";

/// Why something was not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// What was asked for is not there.
    Params(String),
    Refused(String),
    Failed(String),
}

impl Why {
    pub fn words(self) -> String {
        match self {
            Self::Params(words) | Self::Refused(words) | Self::Failed(words) => words,
        }
    }
}

fn failed(e: impl std::fmt::Display) -> Why {
    Why::Failed(e.to_string())
}

pub fn checkout(app: &App) -> Result<PathBuf, Why> {
    let none = "no checkout: the editor was not started inside a checkout with content/ui/package.toml";
    app.ui_screens.edit.ours.package_checkout().ok_or_else(|| Why::Refused(none.into()))
}

/// A kit HUD's file.
pub struct File {
    pub package: String,
    pub path: PathBuf,
    pub text: String,
}

/// Every `content/<package>/huds/*.hud.yaml` of the checkout, by path.
#[cfg(feature = "native")]
pub fn files(checkout: &Path) -> Vec<File> {
    let mut out = Vec::new();
    let mut packages: Vec<PathBuf> = fs::read_dir(checkout.join("content"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    packages.sort();
    for dir in packages {
        let package = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
        let mut found: Vec<PathBuf> = fs::read_dir(dir.join("huds"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(ENDS))
            .collect();
        found.sort();
        for path in found {
            if let Ok(text) = fs::read_to_string(&path) {
                out.push(File { package: package.clone(), path, text });
            }
        }
    }
    out
}

/// The ones ick comes with, each as the page keeps it once it was changed.
#[cfg(not(feature = "native"))]
pub fn files(checkout: &Path) -> Vec<File> {
    let file = |(name, text): &(&str, &str)| {
        let package = home_of(name);
        let path = checkout.join("content").join(package).join("huds").join(format!("{name}{ENDS}"));
        let text = fs::read_to_string(&path).unwrap_or_else(|_| (*text).to_owned());
        File { package: package.to_owned(), path, text }
    };
    data::BUILTIN.iter().map(file).collect()
}

/// The package that has the HUD `name` ick comes with.
#[cfg(any(not(feature = "native"), test))]
fn home_of(name: &str) -> &'static str {
    match name {
        "superbounce" | "superbounce-readout" | "pill-block" => "superbounce",
        "forge" | "forge-readout" => "forge",
        "theater" => "core",
        _ => "modes",
    }
}

/// Writes the file of a HUD. The page keeps none that is as ick comes with
/// it.
pub fn write(path: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(not(feature = "native"))]
    {
        let stem = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(ENDS));
        if data::BUILTIN.iter().any(|(name, own)| Some(*name) == stem && *own == text) {
            return if path.fs_exists() { fs::remove_file(path) } else { Ok(()) };
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
    }
    fs::write(path, text)
}

/// Every HUD that can be read, by its package and its name.
pub fn names(app: &App) -> Vec<(String, &'static str)> {
    let all = checkout(app).map(|c| files(&c)).unwrap_or_default();
    all.into_iter().filter_map(|f| Some((f.package, data::parse(&f.text).ok()?.name))).collect()
}

/// The file of the HUD `name`: by its `name:`, else by its file stem.
pub fn find(checkout: &Path, name: &str) -> Result<File, Why> {
    let all = files(checkout);
    let by_name = |f: &File| data::parse(&f.text).is_ok_and(|h| h.name == name);
    let by_stem = |f: &File| {
        f.path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.strip_suffix(ENDS) == Some(name))
    };
    let position = all.iter().position(by_name).or_else(|| all.iter().position(by_stem));
    match position {
        Some(i) => Ok(all.into_iter().nth(i).expect("found")),
        None => Err(Why::Params(
            format!(
                "no kit HUD {name:?} in the checkout ({})",
                all.iter()
                    .filter_map(|f| data::parse(&f.text).ok().map(|h| h.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

const ANCHORS: [(Anchor, &str); 5] = [
    (Anchor::TopRight, "top-right"),
    (Anchor::TopLeft, "top-left"),
    (Anchor::BottomLeft, "bottom-left"),
    (Anchor::BottomRight, "bottom-right"),
    (Anchor::Centre, "centre"),
];

pub fn anchor_name(a: Anchor) -> &'static str {
    ANCHORS.iter().find(|(x, _)| *x == a).map_or("?", |(_, n)| n)
}

fn anchor_of(code: u16) -> &'static str {
    ANCHORS.iter().find(|(x, _)| *x as u16 == code).map_or("?", |(_, n)| n)
}

/// One departure of an element from its template.
#[derive(Clone, Debug, PartialEq)]
pub struct Departure {
    pub element: String,
    pub field: &'static str,
    pub kit: String,
    pub template: String,
}

/// Where each element of `hud` departs from the retail widget its art
/// copies: the anchor and the registration (a place measured from a grenade
/// row's pill has no anchor of its own, so only its registration counts).
/// Elements whose art is not a retail widget have no template.
pub fn departures(src: &mut Source, hud: &Hud) -> Vec<Departure> {
    let mut out = Vec::new();
    let mut read: Vec<(HudRef, Option<hud_edit::model::Hud>)> = Vec::new();
    for e in &hud.elements {
        let Some(Art::Widget { hud: href, name }) = e.kind.art() else {
            continue;
        };
        if !read.iter().any(|(r, _)| *r == href) {
            let id = match &href {
                HudRef::Player => Some(src.player),
                HudRef::Named(n) => src
                    .map
                    .tag(TagQuery::NameInGroup(n, FourCC(*b"nhdt")))
                    .ok()
                    .filter(|t| t.location.is_some())
                    .map(|t| t.id),
            };
            let hud_read = id.and_then(|id| hud_edit::model::read(&mut src.map, id).ok());
            read.push((href.clone(), hud_read));
        }
        let retail = read.iter().find(|(r, _)| *r == href).and_then(|(_, h)| h.as_ref());
        let Some(w) = retail.and_then(|h| {
            h.widgets
                .iter()
                .find(|w| w.key.kind == hud_edit::WidgetKind::Bitmap && w.name == name)
        }) else {
            continue;
        };
        if e.at.origin == Origin::Anchor && e.at.anchor as u16 != w.anchor() {
            out.push(Departure {
                element: e.id.to_owned(),
                field: "at.anchor",
                kit: anchor_name(e.at.anchor).to_owned(),
                template: anchor_of(w.anchor()).to_owned(),
            });
        }
        let theirs = w.registration(Mode::Full);
        let ours = e.at.registration;
        if (ours[0] - theirs[0]).abs() > 1e-3 || (ours[1] - theirs[1]).abs() > 1e-3 {
            out.push(Departure {
                element: e.id.to_owned(),
                field: "at.registration",
                kit: format!("[{}, {}]", ours[0], ours[1]),
                template: format!("[{}, {}]", theirs[0], theirs[1]),
            });
        }
    }
    out
}

/// The package, the path and the text of the kit HUD `name` (a name or a
/// file stem) in the checkout.
pub fn found(app: &App, name: &str) -> Result<(String, PathBuf, String), String> {
    let checkout = checkout(app).map_err(Why::words)?;
    find(&checkout, name).map(|f| (f.package, f.path, f.text)).map_err(Why::words)
}

/// [`departures`] from the kit's own map.
pub fn departed(hud: &Hud) -> Vec<Departure> {
    Source::synthetic().map(|mut src| departures(&mut src, hud)).unwrap_or_default()
}

/// The pictures of `from` an element's art can copy, by their widgets' names.
pub fn widgets_of(from: &HudRef) -> Vec<String> {
    let Ok(mut src) = Source::synthetic() else { return Vec::new() };
    let id = match from {
        HudRef::Player => Some(src.player),
        HudRef::Named(n) => src.map.tag(TagQuery::NameInGroup(n, FourCC(*b"nhdt"))).ok().map(|t| t.id),
    };
    let read = id.and_then(|id| hud_edit::model::read(&mut src.map, id).ok());
    let widgets = read.into_iter().flat_map(|h| h.widgets);
    widgets.filter(|w| w.key.kind == hud_edit::WidgetKind::Bitmap && !w.name.is_empty()).map(|w| w.name).collect()
}

/// A picture of the game's that a new element can be like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    /// Its HUD's tag, empty for the player's.
    pub hud: String,
    pub widget: String,
    /// It fills with a value.
    pub meter: bool,
}

/// Every picture of the kit's own map, the player's HUD first.
pub fn templates() -> Vec<Template> {
    let Ok(mut src) = Source::synthetic() else { return Vec::new() };
    let tags = src.map.tags().to_vec();
    let mut huds: Vec<_> = tags.iter().filter(|t| t.group == FourCC(*b"nhdt") && t.location.is_some()).collect();
    huds.sort_by_key(|t| t.id != src.player);
    let meter = |shader: Option<map::TagId>| {
        let name = shader.and_then(|id| tags.iter().find(|t| t.id == id)).and_then(|t| t.name.as_deref());
        name.is_some_and(|name| name.ends_with("_meter"))
    };
    let mut out = Vec::new();
    for tag in huds {
        let hud = if tag.id == src.player { String::new() } else { tag.name.clone().unwrap_or_default() };
        let Ok(read) = hud_edit::model::read(&mut src.map, tag.id) else { continue };
        let pictures = read.widgets.iter().filter(|w| w.key.kind == hud_edit::WidgetKind::Bitmap && !w.name.is_empty());
        out.extend(pictures.map(|w| Template { hud: hud.clone(), widget: w.name.clone(), meter: meter(w.shader()) }));
    }
    out
}

fn description(name: &str) -> Option<Box<dyn Describe>> {
    if name == views::superbounce_all::NAME {
        Some(Box::new(views::superbounce_all::All))
    } else {
        views::find(name)
    }
}

/// What the file and the code of a registered HUD do not both have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fed {
    /// The elements no state gives a value.
    pub waits: Vec<String>,
    /// The ids a state gives a value and no element has.
    pub lost: Vec<String>,
}

/// Nothing is known of a HUD that is not registered.
pub fn fed(hud: &Hud) -> Fed {
    let Some(states) = description(hud.name).map(|d| d.states()) else { return Fed::default() };
    let given: std::collections::BTreeSet<&str> = states.iter().flat_map(|(_, values)| values.0.iter().map(|(id, _)| *id)).collect();
    Fed {
        waits: hud.elements.iter().filter(|e| !given.contains(e.id)).map(|e| e.id.to_owned()).collect(),
        lost: given.into_iter().filter(|id| hud.element(id).is_none()).map(str::to_owned).collect(),
    }
}

/// The names of the states `hud.kit.render` draws for `hud`.
pub fn state_names(hud: &Hud) -> Vec<String> {
    match description(hud.name) {
        Some(d) => d.states().into_iter().map(|(n, _)| n.to_owned()).collect(),
        None => vec!["shown".to_owned()],
    }
}

/// A channel is placed by the game: the zeros only say it is in every shape
/// of the screen.
const EVERY_SHAPE: &str = "  at: {anchor: top-left, full: [0, 0], half: [0, 0], quarter: [0, 0]}\n";

/// The elements that copy none of the game's, by the name `hud.kit.new`
/// has for each, and what it is in words.
pub const PLAIN: [(&str, &str); 7] = [
    ("text", "Words"),
    ("message", "Message"),
    ("prompt", "Prompt"),
    ("banner", "Banner"),
    ("training", "Training box"),
    ("navpoint", "Navpoint"),
    ("bar", "The game's bar"),
];

/// The lines of a new element of a file named `id`.
pub fn piece_of(what: &NewPiece, id: &str) -> Result<String, Why> {
    let id = pieces::quoted(id);
    match what {
        NewPiece::Plain("text") => Ok(format!(
            "- id: {id}\n  kind: text\n  font: hud\n  justify: start\n  longest: \"New words\"\n  at: {{anchor: top-left, full: [160, 120], half: [160, 60], quarter: [60, 60]}}\n"
        )),
        NewPiece::Plain("bar") => Ok(format!(
            "- id: {id}\n  kind: meter\n  art: {{type: strip-meter}}\n  at: {{anchor: top-left, full: [160, 120], half: [160, 60], quarter: [60, 60]}}\n"
        )),
        NewPiece::Plain(kind) if PLAIN.iter().any(|(name, _)| name == kind) => {
            let longest = if *kind == "navpoint" { "999" } else { "New words" };
            Ok(format!("- id: {id}\n  kind: {kind}\n  longest: \"{longest}\"\n{EVERY_SHAPE}"))
        }
        NewPiece::Plain(kind) => Err(Why::Params(format!("kind: no {kind:?}"))),
        NewPiece::Like { hud, widget, meter } => like(&id, hud, widget, *meter),
    }
}

/// An element with the art, the anchor, the offsets and the registration of
/// the retail widget `widget` of `hud`.
fn like(id: &str, hud: &str, widget: &str, meter: bool) -> Result<String, Why> {
    let mut src = Source::synthetic().map_err(failed)?;
    let tag = if hud.is_empty() {
        src.player
    } else {
        src.map
            .tag(TagQuery::NameInGroup(hud, FourCC(*b"nhdt")))
            .ok()
            .filter(|t| t.location.is_some())
            .map(|t| t.id)
            .ok_or_else(|| Why::Refused(format!("template: no HUD {hud:?} in the kit's map")))?
    };
    let retail = hud_edit::model::read(&mut src.map, tag).map_err(failed)?;
    let pictures = || retail.widgets.iter().filter(|w| w.key.kind == hud_edit::WidgetKind::Bitmap);
    let w = pictures().find(|w| w.name == widget).ok_or_else(|| {
        let all = pictures().map(|w| w.name.as_str()).collect::<Vec<_>>().join(", ");
        Why::Refused(format!("template: no bitmap widget {widget:?} in {} ({all})", retail.name))
    })?;
    let from = if hud.is_empty() { String::new() } else { format!("hud: {}, ", pieces::quoted(hud)) };
    let at = |m: Mode| {
        let (x, y) = w.offset(m);
        format!("[{x}, {y}]")
    };
    let [across, down] = w.registration(Mode::Full);
    Ok(format!(
        "- id: {id}\n  kind: {}\n  art: {{type: widget, {from}name: {}}}\n  at: {{anchor: {}, full: {}, half: {}, quarter: {}, registration: [{across:?}, {down:?}]}}\n",
        if meter { "meter" } else { "icon" },
        pieces::quoted(widget),
        anchor_of(w.anchor()),
        at(Mode::Full),
        at(Mode::Half),
        at(Mode::Quarter),
    ))
}

/// The values of one state: the registered HUD's (the same name), then a
/// value for each element it gives none, at its longest text and full.
fn values_of(hud: &Hud, state: Option<&str>) -> Result<(String, Values, bool), Why> {
    let registered = description(hud.name);
    let (name, mut values, monitor) = match &registered {
        Some(d) => {
            let states = d.states();
            let (n, v) = match state {
                Some(want) => states
                    .into_iter()
                    .find(|(n, _)| *n == want)
                    .ok_or_else(|| Why::Params(format!("state {want:?}: one of {}", state_names(hud).join(", "))))?,
                None => states.into_iter().next().ok_or_else(|| Why::Failed("the HUD has no state".into()))?,
            };
            (n.to_owned(), v, d.monitor())
        }
        None => {
            if state.is_some_and(|s| s != "shown") {
                return Err(Why::Params("state: this HUD has one, shown".into()));
            }
            ("shown".to_owned(), Values::default(), false)
        }
    };
    for e in &hud.elements {
        if values.get(e.id).is_none() {
            let v = match e.kind.longest() {
                Some(t) => Cell::text(t),
                None => Cell::fill(1.0),
            };
            values.set(e.id, v);
        }
    }
    Ok((name, values, monitor))
}

/// A HUD of a package as `hud.kit.render` draws it.
pub struct Drawing {
    pub shot: preview::Shot,
    /// It as the layout places it.
    pub hud: Hud,
    pub state: String,
}

/// Draw `hud` at one of its states, its first when none is named.
pub fn shoot(app: &App, hud: &Hud, profile: Profile, mode: Mode, state: Option<&str>) -> Result<Drawing, Why> {
    shoot_all(app, hud, profile, &[mode], state).map(|mut all| all.remove(0))
}

/// [`shoot`] in each shape of the screen of `modes`.
pub fn shoot_all(app: &App, hud: &Hud, profile: Profile, modes: &[Mode], state: Option<&str>) -> Result<Vec<Drawing>, Why> {
    let (state, values, monitor) = values_of(hud, state)?;
    let hud = profile.adapt(hud);
    let world = description(hud.name).map(|d| d.world(&state)).unwrap_or_default();
    let mut src = Source::synthetic().map_err(failed)?;
    let templates = src.templates(&hud);
    let missing = templates.missing(&hud);
    if !missing.is_empty() {
        return Err(Why::Refused(format!("the kit's map lacks: {}", missing.join("; "))));
    }
    let compiled = hud_kit::compile::compile(&hud, &templates).map_err(failed)?;
    let mut one = |src: &mut Source, mode: &Mode| -> Result<Drawing, Why> {
        let st = preview::retail_states(*mode, src.words).remove(0);
        let shot = preview::shot_with_layout(src, &hud, &compiled, monitor, &state, &values, &world, &st, Some(profile))
            .map_err(|e| failed(format!("{e:#}")))?;
        Ok(Drawing { shot, hud: hud.clone(), state: state.clone() })
    };
    // Keep the kit map, but use the open map's glyphs when available.
    fonts::with(app, &mut src, |src| modes.iter().map(|mode| one(src, mode)).collect())
}

/// The fonts a HUD of a package is drawn with: the open map's, else the
/// disc's.
#[cfg(feature = "native")]
mod fonts {
    use hud_edit::render::Fonts;

    use super::{App, Source};

    impl App {
        /// Whether there is a disc to have them of.
        pub(crate) fn kit_fonts(&self) -> bool {
            self.source().is_some()
        }
    }

    pub(super) fn with<T>(app: &App, src: &mut Source, draw: impl FnOnce(&mut Source) -> T) -> T {
        if let Some(source) = app.hud.session.as_ref().map(|s| &s.source).or_else(|| app.session.source()) {
            src.fonts = Fonts::find(&source.path, source.region.is_some());
        } else if let Some(editor_core::MapSource::Disc(disc)) = app.source() {
            src.fonts = Fonts::find(disc.path(), true);
        }
        draw(src)
    }
}

#[cfg(not(feature = "native"))]
pub(super) use fonts::{Held as KitFonts, of as fonts_of};
/// The same of the open map's disc, read once and lent to each drawing.
#[cfg(not(feature = "native"))]
mod fonts {
    use std::cell::RefCell;

    use h2_web::on_demand::DiscBytes;
    use h2_web::scenario::maps_path;
    use hud_edit::render::Fonts;

    use super::{App, Source};

    /// The fonts of the disc of `bytes`.
    pub fn of(bytes: &DiscBytes) -> Option<Fonts> {
        Fonts::from_files(|name| hostfs::read(maps_path(bytes.named(&format!("fonts/{name}"))?)).ok())
    }

    /// The disc they are of, and none when it has none.
    #[derive(Default)]
    pub struct Held(RefCell<Option<(DiscBytes, Option<Fonts>)>>);

    impl App {
        /// Whether they are here. The first calls bring them.
        pub(crate) fn kit_fonts(&self) -> bool {
            let mut held = self.kit_fonts.0.borrow_mut();
            let Some(bytes) = self.reads_from() else {
                *held = None;
                return false;
            };
            if held.as_ref().is_none_or(|(of, _)| !of.is(&bytes)) {
                *held = None;
                let found = match self.disc().read(("the fonts of HUDs", 0), || Ok(of(&bytes))) {
                    Ok(found) => found,
                    Err(_) => return false,
                };
                *held = Some((bytes, found));
            }
            held.as_ref().is_some_and(|(_, fonts)| fonts.is_some())
        }
    }

    pub(super) fn with<T>(app: &App, src: &mut Source, draw: impl FnOnce(&mut Source) -> T) -> T {
        if !app.kit_fonts() {
            return draw(src);
        }
        let lend = |src: &mut Source| {
            if let Some((_, fonts)) = app.kit_fonts.0.borrow_mut().as_mut() {
                std::mem::swap(fonts, &mut src.fonts);
            }
        };
        lend(src);
        let drawn = draw(src);
        lend(src);
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hud_ick_comes_with_is_in_the_package_the_page_says() {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content");
        for (name, _) in data::BUILTIN {
            let path = content.join(home_of(name)).join("huds").join(format!("{name}{ENDS}"));
            assert!(path.is_file(), "{}", path.display());
        }
    }
}
