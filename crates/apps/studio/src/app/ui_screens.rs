//! The UI Screens tool's state, no UI toolkit: the screen picked (one of
//! ours by name and state, or a retail screen by tag), its page driven
//! live by pad presses ([`boot::ui_kit::page::Live`]), the picture drawn
//! from the editor's disc (or the synthetic source without one), the
//! widgets' rectangles and the layout checks' findings, and the export.
//! docs/extensions/game/ui-builder.md, docs/apps/studio/editor.md.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use boot::ui_kit::animation::{AnimatedView, Phase};
use boot::ui_kit::input::Input;
use boot::ui_kit::layout::Rules;
use boot::ui_kit::page::Live;
use boot::ui_kit::preview::{self, Canvas, Disc};
use boot::ui_kit::screens;
use boot::ui_kit::spec::ScreenSpec;
use boot::ui_kit::view::{Backing, Kind, View, Widget};

pub mod browse;
pub mod check;
pub mod gallery;

pub use browse::{Browse, Root};
pub use gallery::Gallery;
pub mod edit;
pub mod ingame;
pub mod menu;
pub mod scene;
mod level;
mod scene_stage;

/// What the tool shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// One of our screens ([`screens::NAMES`]) in a named state.
    Native { screen: String, state: String },
    /// A retail screen of `mainmenu.map` or of the in-game map
    /// ([`ingame`]), by tag name, as the disc has it, in its plain sample
    /// state or the sample variant `sample` names
    /// (`boot::ui_kit::preview::retail_sample::for_screen_variant`).
    Retail { tag: String, sample: Option<String> },
}

impl Pick {
    /// Retail screen `tag` in its plain sample state.
    pub fn retail(tag: impl Into<String>) -> Pick {
        Pick::Retail {
            tag: tag.into(),
            sample: None,
        }
    }
}

/// One finding of the kit's checks, with the widgets it names.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub text: String,
    pub ids: Vec<String>,
}

/// The picture of the current pick and what was found in it.
pub struct Shot {
    pub canvas: Canvas,
    /// The view (none for a retail screen: only its picture is drawn).
    pub view: Option<View>,
    /// The checks' findings (`boot::ui_kit::findings::of_state`).
    pub findings: Vec<Finding>,
    /// A retail screen's widgets (with the map's moves), for the editing;
    /// none for ours (`view` has them) or without the disc.
    pub retail_view: Option<View>,
    /// Checks the source could not run (the art checks without a disc).
    pub skipped: Vec<String>,
    /// The rules the view was held to (safe and reserved areas).
    pub rules: Rules,
    /// Drawn from the disc, else the synthetic source.
    pub from_disc: bool,
    /// Bumped on every redraw, for the texture.
    pub rev: u64,
}

/// Inputs to the package's appended slots, in the same order as the build.
/// Recheck them once per source sync, never once per screen or widget.
#[derive(PartialEq, Eq)]
struct PackageArt {
    dir: PathBuf,
    files: Vec<Option<(SystemTime, u64)>>,
}

impl PackageArt {
    fn read(dir: PathBuf) -> Self {
        let files = boot::ui_art::ALL
            .into_iter()
            .filter(|art| art.retail_images.is_some())
            .flat_map(|art| art.ids)
            .map(|id| {
                let info = std::fs::metadata(dir.join(format!("{id}.png"))).ok()?;
                Some((info.modified().ok()?, info.len()))
            })
            .collect();
        Self { dir, files }
    }
}

/// The tool's state.
pub struct UiScreens {
    pub pick: Option<Pick>,
    /// The title and rows a picker screen is shown with, set just before
    /// the pick that uses them (`ui.pick`'s `title` and `rows`) and
    /// consumed by it.
    pub offer: Option<(String, Vec<String>)>,
    live: Option<Box<dyn Live>>,
    /// The disc opened for `disc_path`, shared by all preview consumers.
    disc: Option<Disc>,
    package_art: Option<PackageArt>,
    /// Why the disc did not open, once per path.
    disc_error: Option<String>,
    disc_path: Option<PathBuf>,
    shot: Option<Shot>,
    /// The pick with no edit, once it was asked for.
    before: Option<(edit::ours::Docs, Shot)>,
    rev: u64,
    animation: Phase,
    /// The last press and what the page did with it.
    pub last: Option<String>,
    /// Our screen at a moment of opening or closing, drawn for the picture
    /// at rest of this number.
    posed: Option<(u64, Phase, Shot)>,
    /// The folder asked for, and the pictures of the screens.
    pub gallery: Gallery,
    /// The selection and the edits (docs/extensions/game/ui-builder.md "Editing in
    /// the editor").
    pub edit: edit::UiEdit,
    /// Screens made in this session (`ui.screen.new`): doc-only pages (a
    /// floating menu or a card row) that [`screens::NAMES`] does not list.
    pub made: Vec<String>,
    /// The retail screen shown's model scenes, preloads and background,
    /// read once per screen ([`menu::Extras`]).
    menu: Option<menu::Extras>,
    /// The 3D parts of a retail screen's picture.
    pub scene: scene::SceneView,
    /// The map of the screens a level shows over the game.
    ingame: ingame::InGame,
}

impl Default for UiScreens {
    fn default() -> Self {
        UiScreens {
            pick: None,
            offer: None,
            live: None,
            disc: None,
            package_art: None,
            disc_error: None,
            disc_path: None,
            shot: None,
            before: None,
            rev: 0,
            animation: Phase::Rest,
            last: None,
            posed: None,
            gallery: Gallery::default(),
            edit: edit::UiEdit::default(),
            made: Vec::new(),
            menu: None,
            scene: scene::SceneView::default(),
            ingame: ingame::InGame::default(),
        }
    }
}

impl UiScreens {
    /// Our screens and the ones made in this session, with their states.
    pub fn all(&self) -> Vec<(String, Vec<String>)> {
        let mut all: Vec<(String, Vec<String>)> =
            Self::tree().into_iter().map(|(n, s)| (n.to_owned(), s)).collect();
        for n in &self.made {
            if all.iter().any(|(a, _)| a == n) {
                continue;
            }
            let states = screens::live(n).map(|l| l.state_names()).unwrap_or_default();
            all.push((n.clone(), states));
        }
        all
    }

    /// Our screens and their states, in order.
    pub fn tree() -> Vec<(&'static str, Vec<String>)> {
        screens::NAMES
            .iter()
            .map(|n| {
                let states = screens::live(n)
                    .map(|l| l.state_names())
                    .unwrap_or_default();
                (*n, states)
            })
            .collect()
    }

    /// The disc image the pictures come from (`None`: the synthetic
    /// source). Set from the editor's open source; a change redraws.
    pub fn set_disc(&mut self, path: Option<&Path>) {
        let path = path.map(Path::to_path_buf);
        if path == self.disc_path {
            self.sync_package_art();
            return;
        }
        self.disc_path = path;
        self.disc = None;
        self.disc_error = None;
        self.package_art = None;
        self.menu = None;
        self.scene.new_disc();
        self.ingame.new_disc();
        self.gallery.new_disc();
        self.before = None;
        self.redraw();
    }

    /// The retail screens of the disc's `mainmenu.map` and the ones only
    /// the in-game map has, sorted (empty without a disc).
    pub fn retail(&mut self) -> Vec<String> {
        let mut all = self.disc().map(Disc::retail_screens).unwrap_or_default();
        if !all.is_empty() {
            all.extend(self.ingame_screens());
            all.sort();
        }
        all
    }

    /// Whether the pictures come from the disc.
    pub fn has_disc(&mut self) -> bool {
        self.disc().is_some()
    }

    /// Why the disc did not open, when it didn't.
    pub fn disc_error(&self) -> Option<&str> {
        self.disc_error.as_deref()
    }

    /// The gallery, preview and content checks all use this disc. Overlay
    /// the checkout's PNGs at their built indices before any of them draw.
    fn sync_package_art(&mut self) {
        let Some(disc) = &self.disc else { return };
        let current = self.edit.ours.art_dir().map(PackageArt::read);
        if self.package_art != current {
            disc.replace_package_art(current.as_ref().map(|art| art.dir.as_path()));
            self.package_art = current;
            self.gallery.new_disc();
            self.before = None;
            self.redraw();
        }
    }

    fn disc(&mut self) -> Option<&Disc> {
        if self.disc.is_none() && self.disc_error.is_none() {
            match Disc::open(self.disc_path.as_deref()?) {
                Ok(d) => {
                    self.disc = Some(d);
                    self.sync_package_art();
                }
                Err(e) => self.disc_error = Some(format!("{e:#}")),
            }
        }
        self.disc.as_ref()
    }

    /// Shows `pick`: a native screen's page goes to its state.
    pub fn select(&mut self, pick: Pick) -> Result<()> {
        match &pick {
            Pick::Native { screen, state } => {
                let offered = self.offer.take();
                let mut live = offered
                    .and_then(|(title, rows)| screens::live_offer(screen, &title, &rows))
                    .or_else(|| screens::live(screen))
                    .with_context(|| format!("no screen {screen:?}"))?;
                if !live.go(state) {
                    bail!("{screen} has no state {state:?}");
                }
                self.live = Some(live);
            }
            Pick::Retail { .. } => self.live = None,
        }
        self.pick = Some(pick);
        self.gallery.at = None;
        self.animation = Phase::Rest;
        self.last = None;
        self.before = None;
        self.redraw();
        Ok(())
    }

    /// A pad press on the page shown: what it did. `None` for a retail
    /// screen (nothing to step).
    pub fn press(&mut self, input: Input) -> Option<String> {
        let live = self.live.as_mut()?;
        let effect = live.press(input);
        let line = format!("{input:?}: {effect}");
        self.last = Some(line.clone());
        self.before = None;
        self.redraw();
        Some(line)
    }

    /// The page's summary line.
    pub fn summary(&self) -> Option<String> {
        self.live.as_ref().map(|l| l.summary())
    }

    /// The states the screen shown can be in, and which of them it is in.
    /// A retail screen's are its samples, the first (`None`) the disc's own.
    pub fn states(&self) -> (Vec<Option<String>>, usize) {
        let (all, on): (Vec<Option<String>>, _) = match &self.pick {
            Some(Pick::Native { state, .. }) => {
                let all = self.live.as_ref().map(|l| l.state_names()).unwrap_or_default();
                (all.into_iter().map(Some).collect(), Some(state.clone()))
            }
            Some(Pick::Retail { tag, sample }) => {
                let all = preview::retail_sample::variants(tag).unwrap_or_default();
                (std::iter::once(None).chain(all.into_iter().map(|v| Some(v.to_owned()))).collect(), sample.clone())
            }
            None => (Vec::new(), None),
        };
        let at = all.iter().position(|s| *s == on).unwrap_or(0);
        (all, at)
    }

    /// The folder `pick` is in (none for a screen made in this session).
    pub fn home_of(&mut self, pick: &Pick) -> Option<Browse> {
        let (root, folder) = match pick {
            Pick::Native { screen, .. } => (Root::Ours, browse::ours_tree().tree.folder_of(screen)),
            Pick::Retail { tag, .. } => (Root::Retail, self.retail_tree()?.tree.folder_of(tag)),
        };
        Some(Browse { root, folder: folder? })
    }

    /// The spec shown, for a native screen.
    /// The page's spec as its screen doc presents it: the doc in scope
    /// ([`edit::ours::with_docs`]: the edits), else the reloaded or baked
    /// one, laid over what the Rust builds, so an edit shows on every
    /// screen of ours, whether its runtime reads the doc yet or not.
    pub fn spec(&self) -> Option<ScreenSpec> {
        let spec = self.live.as_ref()?.spec();
        let Some(Pick::Native { screen, .. }) = &self.pick else {
            return Some(spec);
        };
        Some(presented(screen, spec))
    }

    pub fn animation(&self) -> Phase {
        self.animation
    }

    pub fn set_animation(&mut self, phase: Phase) {
        if self.animation != phase && self.live.is_some() {
            self.animation = phase;
            self.redraw();
        }
    }

    fn redraw(&mut self) {
        self.shot = None;
    }

    /// The bitmap and image widget `id` of the screen shown draws, read
    /// through the disc: the slot a generated picture goes into.
    pub fn widget_bitmap(&mut self, id: &str) -> Option<(String, usize)> {
        let w = self.edit_widget(id).ok()?;
        let boot::ui_kit::view::Kind::Art { art, .. } = &w.kind else {
            return None;
        };
        let (name, image) = self.shown_disc()?.art_bitmap(art)?;
        Some((name, usize::try_from(image).ok()?))
    }

    /// Draws `rgba` (`width` by `height`) for image `image` of the
    /// bitmap at `bitmap` in every picture from now on, or the package
    /// or disc pixels again with `None`: a generated picture previewed in
    /// place. False when the disc has no such bitmap.
    pub fn show_image(
        &mut self,
        bitmap: &str,
        image: usize,
        rgba: Option<(u32, u32, Vec<u8>)>,
    ) -> bool {
        let Ok(index) = i16::try_from(image) else {
            return false;
        };
        let Some(disc) = self.shown_disc() else {
            return false;
        };
        let img = rgba.map(|(width, height, rgba)| preview::Image {
            width,
            height,
            rgba,
        });
        let shown = disc.set_image(bitmap, index, img);
        if shown {
            self.gallery.new_disc();
            self.redraw();
        }
        shown
    }

    /// The picture of the pick, drawn when it changed.
    pub fn shot(&mut self) -> Option<&Shot> {
        if let Some(changed) = self.edit.ours.poll() {
            self.sync_package_art();
            if changed {
                self.before = None;
                self.redraw();
            }
        }
        if self.shot.is_none() {
            let pick = self.pick.clone()?;
            self.rev += 1;
            let shot = match pick {
                Pick::Native { state, .. } => self.draw_native(&state),
                Pick::Retail { tag, sample } => self.draw_retail(&tag, sample.as_deref()),
            };
            match shot {
                Ok(s) => self.shot = Some(s),
                Err(e) => {
                    self.last = Some(format!("draw failed: {e:#}"));
                    return None;
                }
            }
        }
        self.shot.as_ref()
    }

    /// Our screen as it is at `phase` of opening or closing. [`Self::shot`]
    /// stays as it is. A retail screen has no other picture than that.
    pub fn posed(&mut self, phase: Phase) -> Option<&Shot> {
        let of = self.shot()?.rev;
        let Some(Pick::Native { state, .. }) = self.pick.clone().filter(|_| phase != self.animation) else {
            return self.shot();
        };
        if self.posed.as_ref().is_none_or(|(at, was, _)| (*at, *was) != (of, phase)) {
            let resting = std::mem::replace(&mut self.animation, phase);
            self.rev += 1;
            let drawn = self.draw_native(&state);
            self.animation = resting;
            match drawn {
                Ok(shot) => self.posed = Some((of, phase, shot)),
                Err(e) => {
                    self.last = Some(format!("draw failed: {e:#}"));
                    self.posed = None;
                }
            }
        }
        self.posed.as_ref().map(|(_, _, shot)| shot)
    }

    /// The picture of the pick with no edit: ours as its file has it, a
    /// retail screen as the disc has it.
    pub fn before(&mut self) -> Option<&Shot> {
        let files = self.edit.ours.unedited();
        if self.before.as_ref().is_none_or(|(of, _)| of != files) {
            let files = files.clone();
            self.rev += 1;
            let shot = match self.pick.clone()? {
                Pick::Native { state, .. } => edit::ours::with_docs(&files, || self.draw_native_with(&state)),
                Pick::Retail { tag, sample } => self.draw_retail_with(&tag, sample.as_deref(), &preview::RetailEdits::default()),
            };
            self.before = shot.ok().map(|shot| (files, shot));
        }
        self.before.as_ref().map(|(_, shot)| shot)
    }

    /// The background of a screen of ours alone: what is under it, and its
    /// art that reaches both edges, which the game draws across the whole
    /// window (`render_aspect`, `is_background`). Nothing for a dialog,
    /// which has another screen under it, nor for one of the game's menus,
    /// whose background is not among its widgets.
    pub fn background(&mut self) -> Option<Canvas> {
        let view = self.shot()?.view.as_ref()?;
        if view.underlay.is_some() || matches!(view.backing, Backing::Over(_)) {
            return None;
        }
        let view = view.clone();
        let from = match self.disc() {
            Some(d) => preview::From::Disc(d),
            None => preview::From::Synthetic,
        };
        let reaches = |w: &Widget| {
            let [x, _, wide, _] = w.pixels();
            matches!(w.kind, Kind::Art { .. }) && x <= 1 && x + wide >= 639
        };
        Some(preview::render_view_where(&view, from.source(), &reaches, false))
    }

    /// Our screen, drawn with the edited docs ([`edit::ours::with_docs`]):
    /// the preview and the checks see the edits.
    fn draw_native(&mut self, state: &str) -> Result<Shot> {
        if let Some(Pick::Native { screen, .. }) = &self.pick {
            let screen = screen.clone();
            self.edit
                .ours
                .doc(&screen)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        let docs = self.shown_docs();
        edit::ours::with_docs(&docs, || self.draw_native_with(state))
    }

    fn draw_native_with(&mut self, state: &str) -> Result<Shot> {
        let spec = self.spec().context("no page")?;
        let rev = self.rev;
        let phase = self.animation;
        let disc = self.disc();
        let from = match disc {
            Some(d) => preview::From::Disc(d),
            None => preview::From::Synthetic,
        };
        let src = from.source();
        let view = from.view(&spec, state)?;
        let rules = Rules::for_spec(&spec);
        // Every check's findings, as `h2 ui preview` prints them
        // (`boot::ui_kit::findings`).
        let report = boot::ui_kit::findings::of_state(&from, &spec, &view)?;
        let findings: Vec<Finding> = report
            .findings
            .iter()
            .map(|f| Finding {
                text: f.to_string(),
                ids: f.ids.clone(),
            })
            .collect();
        let view = if phase == Phase::Rest {
            view
        } else {
            let mut animated = AnimatedView::new(view, spec.animation, spec.dialog.is_some());
            animated.seek(phase);
            animated.into_view()
        };
        Ok(Shot {
            canvas: preview::render_view(&view, src),
            view: Some(view),
            retail_view: None,
            findings,
            skipped: report.skipped.iter().map(|s| s.to_string()).collect(),
            rules,
            from_disc: disc.is_some(),
            rev,
        })
    }

    /// A retail screen as the disc has it, with the edits of the map's
    /// tag document ([`edit::retail`], [`edit::retail_tag`]): widgets
    /// moved, blocks hidden or copied, string IDs set.
    fn draw_retail(&mut self, tag: &str, sample: Option<&str>) -> Result<Shot> {
        let edits = self.edit.retail_edits(tag);
        self.draw_retail_with(tag, sample, &edits)
    }

    fn draw_retail_with(&mut self, tag: &str, sample: Option<&str>, edits: &preview::RetailEdits) -> Result<Shot> {
        let rev = self.rev;
        let scene = self.scene_pictures();
        let d = self.disc_of(tag).context("retail screens need the disc")?;
        let r = edit::retail_pick(tag, sample);
        let canvas = match &scene {
            Some(scene) => d.render_retail_scene(&r, edits, scene)?,
            None => d.render_retail_edited(&r, edits)?,
        };
        let retail_view = Some(d.retail_view_edited(&r, edits)?);
        Ok(Shot {
            canvas,
            view: None,
            retail_view,
            findings: Vec::new(),
            skipped: Vec::new(),
            rules: Rules::default(),
            from_disc: true,
            rev,
        })
    }

    /// The topmost widget at UI pixel `px` (640 by 480, top left origin).
    pub fn widget_at(&mut self, px: [f32; 2]) -> Option<String> {
        let view = self.shot()?.view.as_ref()?;
        view.widgets
            .iter()
            .rev()
            .filter(|w| w.alpha != 0)
            .find(|w| {
                let [x, y, wd, h] = w.pixels().map(|v| v as f32);
                px[0] >= x && px[0] < x + wd && px[1] >= y && px[1] < y + h
            })
            .map(|w| w.id.clone())
    }

    /// Widget `id`'s JSON, as the rects file has it.
    pub fn widget_json(&mut self, id: &str) -> Option<String> {
        let view = self.shot()?.view.as_ref()?;
        let json = view.json();
        let w = json["widgets"]
            .as_array()?
            .iter()
            .find(|w| w["id"] == id)?
            .clone();
        serde_json::to_string_pretty(&w).ok()
    }

    /// Writes the pick's PNG and JSON (`<screen>-<state>`), and the sheet
    /// of every screen in every state, into `dir`. Never into a Git
    /// checkout: what is drawn from the disc stays out of repositories.
    pub fn export(&mut self, dir: &Path) -> Result<Vec<PathBuf>> {
        if let Some(repo) = git_checkout(dir) {
            bail!(
                "{} is inside the Git checkout {}; pick a folder outside it",
                dir.display(),
                repo.display()
            );
        }
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        let stem = match self.pick.clone().context("nothing picked")? {
            Pick::Native { screen, state } => {
                let pressed = if self.last.is_some() { "-pressed" } else { "" };
                let stem = format!("{screen}-{state}{pressed}");
                if self.animation == Phase::Rest {
                    stem
                } else {
                    format!("{stem}-{}", self.animation)
                }
            }
            Pick::Retail { tag, .. } => tag.replace(['\\', '/'], "_"),
        };
        let phase = self.animation;
        let mut written = Vec::new();
        let shot = self.shot().context("nothing drawn")?;
        let png = dir.join(format!("{stem}.png"));
        shot.canvas.write_png(&png)?;
        written.push(png);
        if let Some(v) = &shot.view {
            let json = dir.join(format!("{stem}.json"));
            let mut data = v.json();
            if phase != Phase::Rest {
                data["animation"] = serde_json::to_value(phase)?;
            }
            std::fs::write(&json, serde_json::to_string_pretty(&data)?)?;
            written.push(json);
        }
        let from = match self.disc() {
            Some(d) => preview::From::Disc(d),
            None => preview::From::Synthetic,
        };
        written.push(preview::write_sheet(&from, dir)?);
        Ok(written)
    }
}

/// Screen `screen`'s `spec` as its screen doc presents it: the doc in
/// scope ([`edit::ours::with_docs`]: the edits), else the reloaded or
/// baked one, laid over what the Rust builds ([`UiScreens::spec`]).
pub fn presented(screen: &str, spec: ScreenSpec) -> ScreenSpec {
    match boot::ui_kit::data::screen(screen) {
        Some(doc) => boot::ui_kit::data::present(&spec, &doc, boot::ui_kit::data::design())
            .map_err(|e| eprintln!("ui screens: {screen}: {e}"))
            .unwrap_or(spec),
        None => spec,
    }
}

/// The Git checkout `dir` is in (it, or a folder above it, holds `.git`).
pub fn git_checkout(dir: &Path) -> Option<PathBuf> {
    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(dir)
    };
    abs.ancestors()
        .find(|a| a.join(".git").exists())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native(screen: &str, state: &str) -> Pick {
        Pick::Native {
            screen: screen.into(),
            state: state.into(),
        }
    }

    /// A moment of opening is a drawing of its own, and is made once.
    #[test]
    fn a_moment_leaves_the_picture_at_rest_alone() {
        let mut s = UiScreens::default();
        s.select(native("signin-code", "code")).unwrap();
        let title_alpha = |shot: &Shot| shot.view.as_ref().unwrap().widget("title").unwrap().alpha;
        let rest = s.shot().unwrap().rev;
        assert_eq!(s.posed(Phase::Rest).unwrap().rev, rest);
        let gone = s.posed(Phase::Out(14)).unwrap();
        assert_eq!(title_alpha(gone), 0);
        let rev = gone.rev;
        assert_eq!(s.posed(Phase::Out(14)).unwrap().rev, rev, "drawn once");
        assert_eq!((s.shot().unwrap().rev, s.animation()), (rest, Phase::Rest));
        assert_eq!(title_alpha(s.shot().unwrap()), 255);
    }

    #[test]
    fn a_screen_says_its_states_and_its_folder() {
        let mut s = UiScreens::default();
        assert_eq!(s.states(), (vec![], 0));
        let pick = native("signin-code", "code-wrong");
        s.select(pick.clone()).unwrap();
        let (all, on) = s.states();
        assert_eq!(all[on].as_deref(), Some("code-wrong"));
        assert!(Browse::root(Root::Ours).holds(&s.home_of(&pick).unwrap()));
        assert_eq!(s.home_of(&Pick::retail(r"ui\x")), None, "no disc is open");
    }

    /// The tree lists every screen of ours with its states.
    #[test]
    fn the_tree_has_every_screen_and_state() {
        let t = UiScreens::tree();
        assert_eq!(t.len(), screens::NAMES.len());
        let signin = t.iter().find(|(n, _)| *n == "signin-code").unwrap();
        assert!(signin.1.contains(&"code-wrong".to_string()));
        assert!(t.iter().all(|(_, s)| !s.is_empty()));
    }

    /// Without a disc a native screen draws from the synthetic source,
    /// with its widgets, and the art checks are reported as skipped.
    #[test]
    fn a_screen_draws_without_a_disc() {
        let mut s = UiScreens::default();
        s.select(native("skulls", "focus-0")).unwrap();
        let shot = s.shot().unwrap();
        assert!(!shot.from_disc);
        assert_eq!([shot.canvas.width, shot.canvas.height], [640, 480]);
        assert!(!shot.view.as_ref().unwrap().widgets.is_empty());
        assert!(!shot.skipped.is_empty());
        assert!(s.select(native("skulls", "nope")).is_err());
        assert!(s.select(native("nope", "focus-0")).is_err());
    }

    #[test]
    fn transition_samples_keep_the_resting_layout_findings() {
        let mut s = UiScreens::default();
        s.select(native("signin-code", "code")).unwrap();
        let findings = s.shot().unwrap().findings.clone();
        let title_alpha = |shot: &Shot| shot.view.as_ref().unwrap().widget("title").unwrap().alpha;

        s.set_animation(Phase::In(6));
        let moving = s.shot().unwrap();
        assert_eq!(moving.findings, findings);
        assert!(title_alpha(moving) < 255 && title_alpha(moving) > 0);
        s.set_animation(Phase::Out(14));
        assert_eq!(title_alpha(s.shot().unwrap()), 0);

        s.select(native("signin-code", "code")).unwrap();
        assert_eq!(s.animation(), Phase::Rest);
        assert_eq!(title_alpha(s.shot().unwrap()), 255);
    }

    /// Pad presses step the page and redraw; the summary follows.
    #[test]
    fn presses_step_the_page() {
        let mut s = UiScreens::default();
        s.select(native("signin-code", "code")).unwrap();
        let rev = s.shot().unwrap().rev;
        assert_eq!(s.press(Input::Up).as_deref(), Some("Up: Redraw"));
        assert_eq!(
            s.summary().as_deref(),
            Some("Sign in as Chief | [1] 0 0 - 0 0 0 | -")
        );
        assert!(s.shot().unwrap().rev > rev, "redrawn");
        s.select(native("skulls", "focus-0")).unwrap();
        assert_eq!(s.press(Input::Down).as_deref(), Some("Down: Focus(1)"));
        assert_eq!(s.spec().unwrap().focus, 1);
    }

    /// The widget under a point, and its JSON.
    #[test]
    fn hovering_finds_the_widget_and_its_json() {
        let mut s = UiScreens::default();
        s.select(native("signin-code", "code")).unwrap();
        let title = {
            let v = s.shot().unwrap().view.as_ref().unwrap();
            v.widgets.iter().find(|w| w.id == "title").unwrap().pixels()
        };
        let at = [title[0] as f32 + 2.0, title[1] as f32 + 2.0];
        let id = s.widget_at(at).unwrap();
        let json = s.widget_json(&id).unwrap();
        assert!(json.contains(&format!("\"id\": \"{id}\"")), "{json}");
        assert!(s.widget_at([-5.0, -5.0]).is_none());
    }

    /// The findings name their widgets; the sign-in dialog has none.
    #[test]
    fn findings_come_with_their_widgets() {
        let mut s = UiScreens::default();
        s.select(native("signin-code", "code")).unwrap();
        let shot = s.shot().unwrap();
        assert_eq!(shot.findings, vec![]);
        assert!(shot.view.as_ref().unwrap().widget("cell.0.art").is_some());
        let issue = boot::ui_kit::layout::Issue::Fit { id: "row.0".into() };
        assert_eq!(issue.ids(), ["row.0"]);
    }

    /// Export writes the picture, its JSON and the sheet, and refuses a
    /// folder inside a Git checkout.
    #[test]
    fn export_writes_outside_git_only() {
        let mut s = UiScreens::default();
        s.select(native("account", "focus-1")).unwrap();
        let dir = std::env::temp_dir().join(format!("h2studio-ui-{}", std::process::id()));
        let written = s.export(&dir).unwrap();
        let names: Vec<String> = written
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["account-focus-1.png", "account-focus-1.json", "sheet.png"]
        );
        assert!(dir.join("skulls-focus-0.png").exists(), "the sheet's tiles");
        std::fs::remove_dir_all(&dir).unwrap();
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui-out");
        let e = s.export(&here).unwrap_err().to_string();
        assert!(e.contains("Git checkout"), "{e}");
        assert!(!here.exists());
    }

    const SETTINGS_ICONS: [(&str, &str); 4] = [
        ("browser.filters", "icon-filters"),
        ("clankers", "icon-clankers"),
        ("firefight", "icon-firefight"),
        ("h1-options", "icon-halo1"),
    ];

    #[test]
    fn settings_icons_use_the_checkout_package_slots() {
        let mut s = UiScreens::default();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        s.edit.ours.set_checkout(Some(root));
        let dir = s.edit.ours.art_dir().unwrap();
        for (screen, icon) in SETTINGS_ICONS {
            let index = boot::ui_art::MP_GAMES2.image(icon).unwrap();
            let (w, h, _) = boot::campaign_cards::read_png(&dir.join(format!("{icon}.png"))).unwrap();
            assert_eq!((w, h), (40, 40));
            s.select(native(screen, "focus-0")).unwrap();
            let w = s.edit_widget("art.0").unwrap();
            let boot::ui_kit::view::Kind::Art { art, .. } = w.kind else { panic!("{screen}") };
            assert_eq!(art, boot::ui_kit::dialog::quick_icon(index as u16).art, "{screen}");
        }
    }

    /// The disc supplies retail images and fonts. All focus states of
    /// the four dialogs use the package icon, even before a screen opens.
    #[test]
    #[ignore = "needs the owner's disc image (H2_DISC)"]
    fn with_the_disc() {
        let iso = std::env::var_os("H2_DISC")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso")
            });
        let mut s = UiScreens::default();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        s.edit.ours.set_checkout(Some(root));
        s.set_disc(Some(&iso));
        assert!(s.has_disc(), "{:?}", s.disc_error());
        let missing = |s: &mut UiScreens, screen: &str, state: &str| {
            s.check_state(screen, state).unwrap().findings.iter().any(|f| {
                f.kind == "missing_content" && f.ids.iter().any(|id| id == "art.0")
            })
        };
        for (screen, icon) in SETTINGS_ICONS {
            let states = screens::live(screen).unwrap().state_names();
            assert!(!states.is_empty());
            for state in states {
                assert!(!missing(&mut s, screen, &state), "{screen}/{state}");
            }
            s.select(native(screen, "focus-0")).unwrap();
            let (bitmap, index) = s.widget_bitmap("art.0").unwrap();
            let art = boot::ui_kit::dialog::quick_icon(index as u16).art;
            let dir = s.edit.ours.art_dir().unwrap();
            let (_, _, expected) = boot::campaign_cards::read_png(&dir.join(format!("{icon}.png"))).unwrap();
            assert_eq!(s.disc().unwrap().art(&art).unwrap().rgba, expected);
            assert!(s.show_image(&bitmap, index, Some((1, 1, vec![0; 4]))));
            assert_eq!(s.disc().unwrap().art(&art).unwrap().width, 1);
            assert!(s.show_image(&bitmap, index, None));
            assert_eq!(s.disc().unwrap().art(&art).unwrap().rgba, expected);
        }
        // Losing the package must expose the real missing image, including
        // when the same disc and its decoded image cache are reused.
        s.edit.ours.set_checkout(None);
        s.set_disc(Some(&iso));
        assert!(missing(&mut s, "browser.filters", "focus-0"));
        s.select(native("skulls", "focus-0")).unwrap();
        let shot = s.shot().unwrap();
        assert!(shot.from_disc && shot.skipped.is_empty());
        let retail = s.retail();
        let main = retail
            .iter()
            .find(|n| n.ends_with("main_menu"))
            .cloned()
            .unwrap_or_else(|| retail[0].clone());
        s.select(Pick::retail(main)).unwrap();
        assert!(s.shot().unwrap().view.is_none());
        assert!(s.press(Input::A).is_none(), "nothing to step");
    }
}
