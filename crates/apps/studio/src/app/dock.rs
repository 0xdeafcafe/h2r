//! Panel names, regions and saved window settings for the layout API.
//! The live panes and their positions are in [`super::panes`]. The shell
//! arranges them for every document, including a read-only reference.
//! Window lists the page's actual panes. The compatibility panel IDs here
//! remain available to `layout.get` and saved sessions.
use serde_json::{Value, json};

use super::frame::Drawer;
use super::level_tab::LevelTab;

/// A named panel in the layout API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Panel {
    /// The level's viewport (the Scenario home).
    World,
    /// The Library, a pane beside the page.
    Library,
    /// The inspector ID in saved layouts.
    Inspector,
    Outliner,
    Environment,
    Lighting,
    Geometry,
    Encounters,
    Firefight,
    Siege,
    Playtest,
    Scripts,
    Cinematics,
    Console,
    Problems,
    Jobs,
    Patches,
    /// The work agents left for the owner's verdict.
    Review,
}

impl Panel {
    pub const ALL: [Panel; 18] = [
        Panel::World,
        Panel::Library,
        Panel::Inspector,
        Panel::Outliner,
        Panel::Environment,
        Panel::Lighting,
        Panel::Geometry,
        Panel::Encounters,
        Panel::Firefight,
        Panel::Siege,
        Panel::Playtest,
        Panel::Scripts,
        Panel::Cinematics,
        Panel::Console,
        Panel::Problems,
        Panel::Jobs,
        Panel::Patches,
        Panel::Review,
    ];

    /// The id `layout.get` uses.
    pub fn id(self) -> &'static str {
        match self {
            Panel::World => "world",
            Panel::Library => "library",
            Panel::Inspector => "inspector",
            Panel::Console => "console",
            Panel::Problems => "problems",
            Panel::Jobs => "jobs",
            Panel::Patches => "patches",
            Panel::Review => "review",
            other => other.tool().map_or("", LevelTab::id),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Panel::World => "World",
            Panel::Library => "Library",
            Panel::Inspector => "Inspector",
            Panel::Console => "Console",
            Panel::Problems => "Problems",
            Panel::Jobs => "Output",
            Panel::Patches => "Changes",
            Panel::Review => "Review",
            other => other.tool().map_or("", LevelTab::label),
        }
    }

    pub fn parse(id: &str) -> Option<Panel> {
        let id = id.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|p| p.id() == id).or(match id.as_str() {
            "bench" | "properties" => Some(Panel::Inspector),
            "scenario-tags" | "scenario tags" | "map-tags" | "tags-home" | "repository" | "tags" => Some(Panel::Library),
            "scenario" | "viewport" => Some(Panel::World),
            _ => None,
        })
    }

    /// The Map home's tool this panel is.
    pub fn tool(self) -> Option<LevelTab> {
        Some(match self {
            Panel::Outliner => LevelTab::Outliner,
            Panel::Environment => LevelTab::Environment,
            Panel::Lighting => LevelTab::Lighting,
            Panel::Geometry => LevelTab::Geometry,
            Panel::Encounters => LevelTab::Encounters,
            Panel::Firefight => LevelTab::Firefight,
            Panel::Siege => LevelTab::Siege,
            Panel::Playtest => LevelTab::Playtest,
            Panel::Scripts => LevelTab::Scripts,
            Panel::Cinematics => LevelTab::Cinematics,
            _ => return None,
        })
    }

    /// The region the panel always sits in.
    pub fn region(self) -> Region {
        match self {
            Panel::World => Region::Main,
            Panel::Library => Region::Library,
            Panel::Console | Panel::Problems | Panel::Jobs | Panel::Patches | Panel::Review => Region::Drawer,
            _ => Region::Side,
        }
    }

    /// Whether the panel may be hidden. The main region never is: it is the
    /// page in front, the level's picture and the game's loading and
    /// recovery screen (docs/apps/studio/frame-world.md, "World never
    /// closes").
    pub fn closable(self) -> bool {
        !matches!(self.region(), Region::Main | Region::Library)
    }

    /// The window's own pane this panel is.
    pub fn drawer(self) -> Option<Drawer> {
        match self {
            Panel::Console => Some(Drawer::Console),
            Panel::Problems => Some(Drawer::Problems),
            Panel::Jobs => Some(Drawer::Jobs),
            Panel::Patches => Some(Drawer::Patches),
            Panel::Review => Some(Drawer::Review),
            _ => None,
        }
    }

    pub fn of_drawer(d: Drawer) -> Panel {
        match d {
            Drawer::Console => Panel::Console,
            Drawer::Problems => Panel::Problems,
            Drawer::Jobs => Panel::Jobs,
            Drawer::Patches => Panel::Patches,
            Drawer::Review => Panel::Review,
        }
    }
}

/// A part of the window the panels sit in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Region {
    /// The Library, which the shell places as a pane of the page.
    Library,
    /// The page in front: the World.
    Main,
    /// Inspector and level-tool IDs of saved layouts.
    Side,
    /// The window's own panes at the foot, which `ui::shell` places.
    Drawer,
}

const LIBRARY: [Panel; 1] = [Panel::Library];
const MAIN: [Panel; 1] = [Panel::World];
const SIDE: [Panel; 11] = [
    Panel::Inspector,
    Panel::Outliner,
    Panel::Environment,
    Panel::Lighting,
    Panel::Geometry,
    Panel::Encounters,
    Panel::Firefight,
    Panel::Siege,
    Panel::Playtest,
    Panel::Scripts,
    Panel::Cinematics,
];
const DRAWERS: [Panel; 5] = [Panel::Console, Panel::Problems, Panel::Jobs, Panel::Patches, Panel::Review];

impl Region {
    pub const ALL: [Region; 4] = [Region::Library, Region::Main, Region::Side, Region::Drawer];

    pub fn id(self) -> &'static str {
        match self {
            Region::Library => "library",
            Region::Main => "main",
            Region::Side => "side",
            Region::Drawer => "drawer",
        }
    }

    /// The panel IDs of a region in layout order.
    pub fn panels(self) -> &'static [Panel] {
        match self {
            Region::Library => &LIBRARY,
            Region::Main => &MAIN,
            Region::Side => &SIDE,
            Region::Drawer => &DRAWERS,
        }
    }
}

/// A rectangle of the window, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Area {
        Area { x, y, w, h }
    }
}

/// The window edge the side panel sits at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    Left,
    #[default]
    Right,
}

impl Side {
    pub fn parse(id: &str) -> Option<Side> {
        match id.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Side::Left),
            "right" => Some(Side::Right),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
        }
    }
}

/// Settings round-tripped by layout.get, layout.set and saved sessions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dock {
    pub side: Side,
    /// The saved side_open setting from layout.set.
    pub side_hidden: bool,
    /// The saved side_width setting from layout.set.
    pub side_width: Option<f32>,
}

impl Dock {
    /// The side panel shows.
    pub fn side_open(&self) -> bool {
        !self.side_hidden
    }

    /// Put the side panel at the other edge of the window.
    pub fn mirror_main(&mut self) {
        self.side = match self.side {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        };
    }

    /// Save a finite, positive width supplied through layout.set.
    pub fn set_side_width(&mut self, points: f32) {
        if points.is_finite() && points > 0.0 {
            self.side_width = Some(points.round());
        }
    }

    /// Clear the saved width.
    pub fn follow_window(&mut self) {
        self.side_width = None;
    }

    pub fn snapshot(&self) -> Value {
        json!({
            "side": self.side.id(),
            "side_hidden": self.side_hidden,
            "side_width": self.side_width,
        })
    }

    /// The layout a snapshot kept. Anything else, a layout kept before the
    /// regions were fixed (a tree of splits and floating panels) among
    /// them, gives the default: nothing to refuse, nothing carried over.
    pub fn restore(value: &Value) -> Dock {
        let Some(side) = value["side"].as_str().and_then(Side::parse) else {
            return Dock::default();
        };
        Dock {
            side,
            side_hidden: value["side_hidden"].as_bool().unwrap_or(false),
            side_width: value["side_width"].as_f64().map(|w| w as f32).filter(|w| w.is_finite() && *w > 0.0),
        }
    }
}

impl super::App {
    /// The repository workspace has no level.
    pub fn on_repository(&self) -> bool {
        !(self.session.is_open() || self.session.reference().is_some() || self.loaded_halo1().is_some())
    }

    /// Whether `panel` is open: the main region always is, a side panel
    /// while the side panel shows, one of the window's own while it is the
    /// one docked at the foot.
    pub fn panel_open(&self, panel: Panel) -> bool {
        match panel.region() {
            Region::Library => self.library_open(),
            Region::Main => true,
            Region::Side => self.frame.dock.side_open(),
            Region::Drawer => self.frame.drawer.is_some() && self.frame.drawer == panel.drawer(),
        }
    }

    /// Both workspaces back to the default layout, every pane back where it
    /// starts, the widths back to what the window gives them and the tag
    /// page's side panel open (View → Layout → Reset layout). The lock
    /// stays.
    pub fn reset_layout(&mut self) {
        self.frame.panes.reset();
        self.frame.dock = Default::default();
        self.frame.library = Default::default();
        self.frame.widths = Default::default();
        self.frame.aside_folded = false;
        self.frame.world_beside = None;
        super::bench_share::reset(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_ids_read_back() {
        for p in Panel::ALL {
            assert_eq!(Panel::parse(p.id()), Some(p), "{}", p.label());
            assert!(!p.label().is_empty());
        }
        assert_eq!(Panel::parse("Outliner"), Some(Panel::Outliner));
        assert_eq!(Panel::parse("nope"), None);
    }

    #[test]
    fn every_panel_sits_in_one_region() {
        let mut all: Vec<Panel> = Region::ALL.into_iter().flat_map(|r| r.panels().iter().copied()).collect();
        all.sort();
        assert_eq!(all, Panel::ALL.to_vec());
        for r in Region::ALL {
            assert!(r.panels().iter().all(|p| p.region() == r), "{}", r.id());
        }
        assert_eq!(Panel::Inspector.region(), Region::Side);
        assert_eq!(Panel::Library.region(), Region::Library, "the Library has a region of its own");
        assert_eq!(Panel::Review.region(), Region::Drawer, "Review is one of the window's own");
        assert_eq!(Panel::parse("imports"), None, "the conversions are on the Games page, not in a panel");
    }

    #[test]
    fn the_main_region_never_hides() {
        assert!(!Panel::World.closable() && !Panel::Library.closable());
        assert!(Panel::Inspector.closable() && Panel::Outliner.closable() && Panel::Console.closable());
    }

    #[test]
    fn a_saved_layout_restores_as_it_was() {
        let dock = Dock { side: Side::Left, side_hidden: true, side_width: Some(410.0) };
        assert_eq!(Dock::restore(&dock.snapshot()), dock);
        assert_eq!(Dock::restore(&Dock::default().snapshot()), Dock::default());
    }

    #[test]
    fn a_layout_kept_before_the_regions_were_fixed_gives_the_default() {
        // A tree of splits with a floating panel, as the session kept it.
        let old = json!({
            "root": {
                "axis": "down", "ratio": 0.64, "auto": "drawer", "pinned": false,
                "a": {"axis": "across", "ratio": 0.3, "auto": null, "pinned": true,
                      "a": {"tabs": ["library", "world"], "active": "library"},
                      "b": {"tabs": ["inspector", "outliner"], "active": "inspector"}},
                "b": {"tabs": ["imports"], "active": "imports"}
            },
            "floats": [{"panel": "geometry", "rect": [30.0, 40.0, 320.0, 480.0]}],
            "closed": ["console", "world"]
        });
        assert_eq!(Dock::restore(&old), Dock::default());
        for junk in [json!(null), json!(7), json!({"side": "middle"}), json!({"side": 3})] {
            assert_eq!(Dock::restore(&junk), Dock::default(), "{junk}");
        }
        let bad_width = Dock::restore(&json!({"side": "left", "side_width": -4.0}));
        assert_eq!(bad_width, Dock { side: Side::Left, ..Dock::default() });
    }

    /// Each of the window's own panes is a panel too, for `layout.set` and
    /// `shell.panel`.
    #[test]
    fn every_pane_at_the_foot_is_a_panel() {
        for d in Drawer::ALL {
            assert_eq!(Panel::of_drawer(d).region(), Region::Drawer);
            assert_eq!(Panel::of_drawer(d).drawer(), Some(d));
        }
    }
}
