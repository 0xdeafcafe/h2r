//! The dock (docs/apps/studio/frame.md, "Docking"): the window's four
//! fixed regions and the panels each one holds.
//!
//! ```text
//! +-------+---------------------+-+--------------+
//! | library| main: World        ||| side:        |
//! | the tag|                    ||| Inspector    |
//! | sidebar|                    ||| or a tool    |
//! +-------+---------------------+-+--------------+
//! | drawer: Console, Problems, Jobs, Pending       |
//! | edits or Review                                |
//! +------------------------------------------------+
//! ```
//!
//! A panel's region is fixed ([`Panel::region`]): nothing floats, nothing
//! is dragged from one region to another, and there are no layout presets.
//! What changes is the side panel's edge (left or right), whether it is
//! hidden, and where the two dividers sit. [`Dock::place`] turns that into
//! rectangles (`ui::frame::docking`); `layout.set`, View → Layout and Panels, and a
//! drag of a divider all change the same [`Dock`], and the session keeps it
//! ([`Dock::snapshot`], [`Dock::restore`]).
use serde_json::{Value, json};

use super::frame::Drawer;
use super::level_tab::LevelTab;

/// One panel of the window: a place its own content draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Panel {
    /// The level's viewport (the Scenario home).
    World,
    /// The tag library: the sidebar at the window's left edge.
    Library,
    /// The editor of what is in front: a tag's, a placement's, a package's.
    Bench,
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
        Panel::Bench,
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

    /// The id `layout.get` and View → Panels use.
    pub fn id(self) -> &'static str {
        match self {
            Panel::World => "world",
            Panel::Library => "library",
            Panel::Bench => "inspector",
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
            Panel::Library => "Tags",
            Panel::Bench => "Inspector",
            Panel::Console => "Console",
            Panel::Problems => "Problems",
            Panel::Jobs => "Jobs",
            Panel::Patches => "Game sync",
            Panel::Review => "Review",
            other => other.tool().map_or("", LevelTab::label),
        }
    }

    pub fn parse(id: &str) -> Option<Panel> {
        let id = id.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|p| p.id() == id).or(match id.as_str() {
            "bench" | "properties" => Some(Panel::Bench),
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

    pub fn of_tool(tab: LevelTab) -> Panel {
        Self::ALL.into_iter().find(|p| p.tool() == Some(tab)).unwrap_or(Panel::Outliner)
    }

    /// The drawer tab this panel is.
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

/// One of the window's three fixed regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Region {
    /// The tag library sidebar, at the window's left edge beside every page.
    Library,
    /// The page in front: the World.
    Main,
    /// The Inspector, or a World tool with the rail of their icons.
    Side,
    /// The drawer under both: one of its six panels, chosen by the footer row.
    Drawer,
}

const LIBRARY: [Panel; 1] = [Panel::Library];
const MAIN: [Panel; 1] = [Panel::World];
const SIDE: [Panel; 11] = [
    Panel::Bench,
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

    /// The panels the region holds, in the rail's and the menu's order.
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

/// The way a divider runs between two regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side: a vertical divider.
    Across,
    /// One over the other: a horizontal divider.
    Down,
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

/// The two dividers: between the main region and the side panel, and
/// over the drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// Between the tag library sidebar and the page.
    Library,
    Side,
    Drawer,
}

impl Cut {
    pub fn id(self) -> &'static str {
        match self {
            Cut::Library => "library",
            Cut::Side => "side",
            Cut::Drawer => "drawer",
        }
    }
}

/// The gap between two regions: the hairline of the frame's rule fill.
pub const GAP: f32 = 1.0;
/// The least a region keeps when a divider is dragged, points.
pub const SIDE_MIN: f32 = 120.0;
/// The hit width of a divider, points.
pub const DIVIDER_W: f32 = 7.0;

/// A region as the last [`Dock::place`] gave it room.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    pub region: Region,
    pub rect: Area,
    /// The region's panels that can show now, in rail order (the drawer's
    /// one in front only).
    pub panels: Vec<Panel>,
    pub active: Panel,
}

/// A divider between two regions, as the last [`Dock::place`] cut it.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub cut: Cut,
    pub axis: Axis,
    /// The rectangle the two regions share.
    pub parent: Area,
    /// The hit area, centred on the gap.
    pub rect: Area,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub leaves: Vec<Leaf>,
    pub dividers: Vec<Divider>,
}

/// One workspace's layout: where the side panel sits, whether it shows,
/// and its width when a drag pinned it. The drawer's panel and height are
/// the frame's (`Frame::drawer`, `Widths::drawer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dock {
    pub side: Side,
    /// The side panel is hidden (reversible: View → Layout's and Panels' rows,
    /// `layout.set {side_open}`, or choosing a World tool).
    pub side_hidden: bool,
    /// The side panel's width a divider drag pinned, points; `None`
    /// follows the window (`app::bench_share`).
    pub side_width: Option<f32>,
}

/// A size between `least` and what leaves `least` for the other side of
/// `total`, rounded.
fn bounded(size: f32, total: f32) -> f32 {
    let least = SIDE_MIN.min(total * 0.4).max(1.0);
    size.clamp(least, (total - least).max(least)).round()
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

    /// The side panel's width set by hand: a drag, or `layout.set
    /// {side_width}`. Kept finite and positive; [`Dock::place`] bounds it.
    pub fn set_side_width(&mut self, points: f32) {
        if points.is_finite() && points > 0.0 {
            self.side_width = Some(points.round());
        }
    }

    /// The side panel's width follows the window again (`chain.layout
    /// {here}`, the backtick key, a double click on the divider).
    pub fn follow_window(&mut self) {
        self.side_width = None;
    }

    /// The regions' rectangles in `area`. `vis` says which panels have
    /// something to draw now (a region with none takes no room); `front`
    /// names the panel each region wants in front (the drawer shows only
    /// when it names one); `main_share` is the main region's share of the
    /// width while the side panel follows the window; `drawer_h` is the
    /// drawer's height; `library_w` is the width of the tag library sidebar
    /// (0 for none), which takes the left of everything above the drawer.
    pub fn place(
        &self,
        area: Area,
        vis: &dyn Fn(Panel) -> bool,
        front: &dyn Fn(Region) -> Option<Panel>,
        main_share: f32,
        drawer_h: f32,
        library_w: f32,
    ) -> Placed {
        let region = |region: Region| -> Option<(Vec<Panel>, Panel)> {
            if region == Region::Side && self.side_hidden {
                return None;
            }
            let panels: Vec<Panel> = region.panels().iter().copied().filter(|p| vis(*p)).collect();
            let want = front(region).filter(|p| panels.contains(p));
            match region {
                Region::Drawer => want.map(|p| (vec![p], p)),
                _ => {
                    let active = want.or_else(|| panels.first().copied())?;
                    Some((panels, active))
                }
            }
        };
        let (main, side, drawer) = (region(Region::Main), region(Region::Side), region(Region::Drawer));
        let mut out = Placed::default();
        let mut top = area;
        let mut drawer_leaf = None;
        if let Some((panels, active)) = drawer {
            if main.is_none() && side.is_none() {
                drawer_leaf = Some(Leaf { region: Region::Drawer, rect: area, panels, active });
                top = Area::new(area.x, area.y, area.w, 0.0);
            } else {
                let total = area.h - GAP;
                let h = bounded(drawer_h, total);
                let above = total - h;
                top = Area::new(area.x, area.y, area.w, above);
                out.dividers.push(Divider {
                    cut: Cut::Drawer,
                    axis: Axis::Down,
                    parent: area,
                    rect: Area::new(area.x, area.y + above + GAP * 0.5 - DIVIDER_W * 0.5, area.w, DIVIDER_W),
                });
                let rect = Area::new(area.x, area.y + above + GAP, area.w, h);
                drawer_leaf = Some(Leaf { region: Region::Drawer, rect, panels, active });
            }
        }
        if library_w > 0.0 && top.w > library_w + GAP {
            let rect = Area::new(top.x, top.y, library_w, top.h);
            out.leaves.push(Leaf { region: Region::Library, rect, panels: vec![Panel::Library], active: Panel::Library });
            if library_w > super::frame::LibraryState::STRIP {
                out.dividers.push(Divider {
                    cut: Cut::Library,
                    axis: Axis::Across,
                    parent: top,
                    rect: Area::new(top.x + library_w + GAP * 0.5 - DIVIDER_W * 0.5, top.y, DIVIDER_W, top.h),
                });
            }
            top = Area::new(top.x + library_w + GAP, top.y, top.w - library_w - GAP, top.h);
        }
        match (main, side) {
            (Some((mp, ma)), Some((sp, sa))) => {
                let total = top.w - GAP;
                let w = bounded(self.side_width.unwrap_or(total * (1.0 - main_share)), total);
                let main_w = total - w;
                let (main_x, side_x, cut_x) = match self.side {
                    Side::Right => (top.x, top.x + main_w + GAP, top.x + main_w),
                    Side::Left => (top.x + w + GAP, top.x, top.x + w),
                };
                out.dividers.push(Divider {
                    cut: Cut::Side,
                    axis: Axis::Across,
                    parent: top,
                    rect: Area::new(cut_x + GAP * 0.5 - DIVIDER_W * 0.5, top.y, DIVIDER_W, top.h),
                });
                out.leaves.push(Leaf { region: Region::Main, rect: Area::new(main_x, top.y, main_w, top.h), panels: mp, active: ma });
                out.leaves.push(Leaf { region: Region::Side, rect: Area::new(side_x, top.y, w, top.h), panels: sp, active: sa });
            }
            (Some((panels, active)), None) => out.leaves.push(Leaf { region: Region::Main, rect: top, panels, active }),
            (None, Some((panels, active))) => out.leaves.push(Leaf { region: Region::Side, rect: top, panels, active }),
            (None, None) => {}
        }
        out.leaves.extend(drawer_leaf);
        out
    }

    // --- keeping ---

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
    /// No level is open to show: the page has no viewport, and what it
    /// shows draws in the Bench.
    pub fn on_repository(&self) -> bool {
        !(self.session.is_open() || self.session.reference().is_some() || self.loaded_halo1().is_some())
    }

    /// Whether `panel` is open: the main region always is, a side panel
    /// while the side panel shows, a drawer panel while the drawer shows it.
    pub fn panel_open(&self, panel: Panel) -> bool {
        match panel.region() {
            Region::Library => self.frame.library.showing(),
            Region::Main => true,
            Region::Side => self.frame.dock.side_open(),
            Region::Drawer => self.frame.drawer.is_some() && self.frame.drawer == panel.drawer(),
        }
    }

    /// Both workspaces back to the default layout, the widths back to what
    /// the window gives them and the tag page's side panel open (View →
    /// Layout → Reset layout). The lock stays.
    pub fn reset_layout(&mut self) {
        self.frame.dock = Default::default();
        self.frame.library = Default::default();
        self.frame.widths = Default::default();
        self.frame.aside_folded = false;
        self.frame.world_beside = None;
        super::bench_share::reset(self);
    }

    /// A View → Panels row. A side panel shows the side panel (a tool also
    /// becomes the World's tool), or hides it when it is already showing
    /// that panel; a drawer panel opens or closes the drawer on it. The
    /// main region's panels do not hide.
    pub fn toggle_panel(&mut self, panel: Panel) {
        match panel.region() {
            Region::Library => {
                if self.frame.library.showing() {
                    self.frame.library.fold();
                } else {
                    let beside = self.library_beside();
                    self.frame.library.show_beside(beside);
                }
            }
            Region::Main => {}
            Region::Side => {
                let picks_tool = panel.tool().is_some_and(|tab| self.level_tab() != Some(tab));
                let dock = &mut self.frame.dock;
                if dock.side_hidden || picks_tool {
                    dock.side_hidden = false;
                    if let Some(tab) = panel.tool() {
                        self.choose_level_tab(tab);
                    }
                } else {
                    dock.side_hidden = true;
                }
            }
            Region::Drawer => {
                if self.panel_open(panel) {
                    self.frame.drawer = None;
                } else {
                    self.frame.drawer = panel.drawer();
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "dock_tests.rs"]
mod tests;
