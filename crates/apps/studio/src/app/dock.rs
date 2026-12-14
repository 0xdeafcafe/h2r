//! The dock (docs/apps/studio/frame.md, "Docking"): where each panel of the
//! window sits. A tree of splits whose leaves are groups of panels (the tabs
//! of one place), plus the panels that float as windows of their own. A
//! panel is in the tree or in the floats, never both; a closed panel keeps
//! its place so opening it puts it back.
//!
//! The tree knows nothing of the screen: [`Dock::place`] turns it into
//! rectangles for the panels that can show now (`ui::frame::dock`), and the
//! moves ([`Dock::dock`], [`Dock::float`], [`Dock::close`]) are what a drag
//! of a tab, the tab's menu and `layout.set` all call. A workspace's dock is
//! kept in the session ([`Dock::snapshot`], [`Dock::restore`]).
use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::frame::Drawer;
use super::level_tab::LevelTab;

/// One panel of the window: a place its own content draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Panel {
    /// The level's viewport (the Scenario home).
    World,
    /// The tag tree of every map and package (the Tags home).
    Library,
    /// The editor of what is in front: a tag's, a placement's, a package's.
    Bench,
    Outliner,
    /// The tags the open level holds.
    Tags,
    Environment,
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
    /// The Halo 1 and Halo 3 conversions.
    Imports,
}

impl Panel {
    pub const ALL: [Panel; 18] = [
        Panel::World,
        Panel::Library,
        Panel::Bench,
        Panel::Outliner,
        Panel::Tags,
        Panel::Environment,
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
        Panel::Imports,
    ];

    /// The id `layout.get` and `layout.set` use.
    pub fn id(self) -> &'static str {
        match self {
            Panel::World => "world",
            Panel::Library => "library",
            Panel::Bench => "inspector",
            Panel::Console => "console",
            Panel::Problems => "problems",
            Panel::Jobs => "jobs",
            Panel::Patches => "patches",
            Panel::Imports => "imports",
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
            Panel::Patches => "Pending edits",
            Panel::Imports => "Imports",
            other => other.tool().map_or("", LevelTab::label),
        }
    }

    pub fn parse(id: &str) -> Option<Panel> {
        let id = id.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|p| p.id() == id).or(match id.as_str() {
            "bench" | "properties" => Some(Panel::Bench),
            "scenario-tags" | "scenario tags" | "map-tags" => Some(Panel::Tags),
            "tags-home" | "repository" => Some(Panel::Library),
            "scenario" | "viewport" => Some(Panel::World),
            _ => None,
        })
    }

    /// The Map home's tool this panel is.
    pub fn tool(self) -> Option<LevelTab> {
        Some(match self {
            Panel::Outliner => LevelTab::Outliner,
            Panel::Tags => LevelTab::Tags,
            Panel::Environment => LevelTab::Environment,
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

    /// Whether the panel may be closed. The World never closes: it is the
    /// level's picture and the game's loading and recovery screen
    /// (docs/apps/studio/frame-world.md, "World never closes").
    pub fn closable(self) -> bool {
        self != Panel::World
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
            Panel::Imports => Some(Drawer::Imports),
            _ => None,
        }
    }

    pub fn of_drawer(d: Drawer) -> Panel {
        match d {
            Drawer::Console => Panel::Console,
            Drawer::Problems => Panel::Problems,
            Drawer::Jobs => Panel::Jobs,
            Drawer::Patches => Panel::Patches,
            Drawer::Imports => Panel::Imports,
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

    pub fn contains(self, p: [f32; 2]) -> bool {
        p[0] >= self.x && p[0] < self.x + self.w && p[1] >= self.y && p[1] < self.y + self.h
    }

    fn json(self) -> Value {
        json!([self.x, self.y, self.w, self.h])
    }

    fn from_json(v: &Value) -> Option<Area> {
        let n = |i: usize| v[i].as_f64().map(|n| n as f32).filter(|n| n.is_finite());
        let a = Area::new(n(0)?, n(1)?, n(2)?, n(3)?);
        (a.w >= 1.0 && a.h >= 1.0).then_some(a)
    }
}

/// The way a split lays its two sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side: the first on the left.
    Across,
    /// One over the other: the first on top.
    Down,
}

/// An edge of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub fn parse(id: &str) -> Option<Side> {
        Some(match id {
            "left" => Side::Left,
            "right" => Side::Right,
            "top" | "above" => Side::Top,
            "bottom" | "below" => Side::Bottom,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }
}

/// A split whose share follows the window, as the frame always has: the
/// first side's share of the width against the Bench (`Main`, true when the
/// two sides are swapped), or the drawer's height (`Drawer`). A drag of the
/// divider pins the share it chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auto {
    Main(bool),
    Drawer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Split(Box<Split>),
    Group(Group),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub axis: Axis,
    /// The first side's share, 0 to 1.
    pub ratio: f32,
    pub auto: Option<Auto>,
    pub pinned: bool,
    pub a: Node,
    pub b: Node,
}

/// The panels of one place, as tabs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub panels: Vec<Panel>,
    pub active: usize,
}

/// A panel in a window of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Float {
    pub panel: Panel,
    pub rect: Area,
}

/// Where a dragged panel lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// As a tab beside this panel.
    Tab(Panel),
    /// Split beside this panel, on its side.
    Edge(Panel, Side),
    /// Along an edge of the whole window.
    Window(Side),
}

/// The layouts a workspace starts from, or is put back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Default,
    Mapping,
    Content,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Default, Preset::Mapping, Preset::Content];

    pub fn id(self) -> &'static str {
        match self {
            Preset::Default => "default",
            Preset::Mapping => "mapping",
            Preset::Content => "content",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Preset::Default => "Default",
            Preset::Mapping => "Mapping",
            Preset::Content => "Content",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Preset::Default => "The viewport beside the Inspector and the tools",
            Preset::Mapping => "The viewport large, the Outliner and the scenario's tags at its right",
            Preset::Content => "The tag tree large, the Inspector beside it",
        }
    }

    pub fn parse(id: &str) -> Option<Preset> {
        Self::ALL.into_iter().find(|p| p.id() == id.trim().to_ascii_lowercase())
    }
}

/// The gap between two sides: the hairline of the frame's rule fill.
pub const GAP: f32 = 1.0;
/// The least a side keeps when a divider is dragged, points.
pub const SIDE_MIN: f32 = 120.0;

/// A place a group got this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    /// The way down the tree: false the first side, true the second.
    pub path: Vec<bool>,
    pub rect: Area,
    /// The panels that show here, in tab order.
    pub panels: Vec<Panel>,
    pub active: Panel,
}

/// A divider between two sides, as the last [`Dock::place`] cut it.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub path: Vec<bool>,
    pub axis: Axis,
    /// The split's whole rectangle.
    pub parent: Area,
    /// The hit area, centred on the gap.
    pub rect: Area,
    pub auto: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub leaves: Vec<Leaf>,
    pub dividers: Vec<Divider>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dock {
    pub root: Node,
    pub floats: Vec<Float>,
    pub closed: BTreeSet<Panel>,
}

impl Default for Dock {
    fn default() -> Self {
        Dock::preset(Preset::Default)
    }
}

fn group(panels: &[Panel], active: Panel) -> Node {
    let at = panels.iter().position(|p| *p == active).unwrap_or(0);
    Node::Group(Group { panels: panels.to_vec(), active: at })
}

fn split(axis: Axis, ratio: f32, auto: Option<Auto>, a: Node, b: Node) -> Node {
    Node::Split(Box::new(Split { axis, ratio, auto, pinned: false, a, b }))
}

const TOOLS: [Panel; 10] = [
    Panel::Outliner,
    Panel::Tags,
    Panel::Environment,
    Panel::Geometry,
    Panel::Encounters,
    Panel::Firefight,
    Panel::Siege,
    Panel::Playtest,
    Panel::Scripts,
    Panel::Cinematics,
];
const DRAWERS: [Panel; 5] = [Panel::Console, Panel::Problems, Panel::Jobs, Panel::Patches, Panel::Imports];

fn with_tools(first: &[Panel]) -> Vec<Panel> {
    first.iter().copied().chain(TOOLS).collect()
}

impl Dock {
    pub fn preset(preset: Preset) -> Dock {
        let drawer = group(&DRAWERS, Panel::Console);
        let root = match preset {
            Preset::Default => split(
                Axis::Down,
                0.64,
                Some(Auto::Drawer),
                split(
                    Axis::Across,
                    0.72,
                    Some(Auto::Main(false)),
                    group(&[Panel::World, Panel::Library], Panel::World),
                    group(&with_tools(&[Panel::Bench]), Panel::Bench),
                ),
                drawer,
            ),
            Preset::Mapping => split(
                Axis::Down,
                0.64,
                Some(Auto::Drawer),
                split(
                    Axis::Across,
                    0.66,
                    None,
                    group(&[Panel::World, Panel::Library], Panel::World),
                    split(
                        Axis::Down,
                        0.5,
                        None,
                        group(
                            &[Panel::Outliner, Panel::Bench]
                                .into_iter()
                                .chain(TOOLS.into_iter().filter(|p| !matches!(p, Panel::Outliner | Panel::Tags)))
                                .collect::<Vec<_>>(),
                            Panel::Outliner,
                        ),
                        group(&[Panel::Tags], Panel::Tags),
                    ),
                ),
                drawer,
            ),
            Preset::Content => split(
                Axis::Down,
                0.64,
                Some(Auto::Drawer),
                split(
                    Axis::Across,
                    0.3,
                    None,
                    group(&[Panel::Library, Panel::World], Panel::Library),
                    group(&with_tools(&[Panel::Bench]), Panel::Bench),
                ),
                drawer,
            ),
        };
        let mut dock = Dock { root, floats: Vec::new(), closed: DRAWERS.into_iter().collect() };
        dock.pin_imports();
        dock
    }

    /// Imports owns a full-width footer below the movable workspace. Migrate
    /// missing, tabbed and floating copies without disturbing the other panels.
    fn pin_imports(&mut self) {
        if matches!(&self.root, Node::Split(s) if s.axis == Axis::Down && s.auto == Some(Auto::Drawer)
            && matches!(&s.b, Node::Group(g) if g.panels == [Panel::Imports]))
        {
            return;
        }
        self.forget(Panel::Imports);
        let above = std::mem::replace(&mut self.root, Node::Group(Group::default()));
        self.root = split(Axis::Down, 0.64, Some(Auto::Drawer), above, group(&[Panel::Imports], Panel::Imports));
    }

    // --- reading ---

    /// The way down to the group holding `panel`.
    fn path_of(node: &Node, panel: Panel, path: &mut Vec<bool>) -> bool {
        match node {
            Node::Group(g) => g.panels.contains(&panel),
            Node::Split(s) => {
                path.push(false);
                if Self::path_of(&s.a, panel, path) {
                    return true;
                }
                path.pop();
                path.push(true);
                if Self::path_of(&s.b, panel, path) {
                    return true;
                }
                path.pop();
                false
            }
        }
    }

    fn node_at<'a>(mut node: &'a Node, path: &[bool]) -> Option<&'a Node> {
        for second in path {
            let Node::Split(s) = node else { return None };
            node = if *second { &s.b } else { &s.a };
        }
        Some(node)
    }

    fn node_at_mut<'a>(mut node: &'a mut Node, path: &[bool]) -> Option<&'a mut Node> {
        for second in path {
            let Node::Split(s) = node else { return None };
            node = if *second { &mut s.b } else { &mut s.a };
        }
        Some(node)
    }

    /// The group holding `panel`, if it is docked.
    pub fn group_of(&self, panel: Panel) -> Option<&Group> {
        let mut path = Vec::new();
        if !Self::path_of(&self.root, panel, &mut path) {
            return None;
        }
        match Self::node_at(&self.root, &path)? {
            Node::Group(g) => Some(g),
            Node::Split(_) => None,
        }
    }

    pub fn is_docked(&self, panel: Panel) -> bool {
        self.group_of(panel).is_some()
    }

    pub fn is_floating(&self, panel: Panel) -> bool {
        self.floats.iter().any(|f| f.panel == panel)
    }

    pub fn is_open(&self, panel: Panel) -> bool {
        !panel.closable() || !self.closed.contains(&panel)
    }

    /// Every panel of the tree, in reading order.
    pub fn docked(&self) -> Vec<Panel> {
        fn walk(node: &Node, out: &mut Vec<Panel>) {
            match node {
                Node::Group(g) => out.extend(g.panels.iter().copied()),
                Node::Split(s) => {
                    walk(&s.a, out);
                    walk(&s.b, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    /// The panels sharing a group with `panel` (itself included).
    pub fn neighbours(&self, panel: Panel) -> Vec<Panel> {
        self.group_of(panel).map(|g| g.panels.clone()).unwrap_or_default()
    }

    // --- moving ---

    fn forget(&mut self, panel: Panel) {
        self.floats.retain(|f| f.panel != panel);
        fn cut(node: &mut Node, panel: Panel) {
            match node {
                Node::Group(g) => {
                    if let Some(i) = g.panels.iter().position(|p| *p == panel) {
                        g.panels.remove(i);
                        if i < g.active {
                            g.active -= 1;
                        }
                        g.active = g.active.min(g.panels.len().saturating_sub(1));
                    }
                }
                Node::Split(s) => {
                    cut(&mut s.a, panel);
                    cut(&mut s.b, panel);
                }
            }
        }
        fn empty(node: &Node) -> bool {
            match node {
                Node::Group(g) => g.panels.is_empty(),
                Node::Split(s) => empty(&s.a) && empty(&s.b),
            }
        }
        fn prune(node: &mut Node) {
            if let Node::Split(s) = node {
                prune(&mut s.a);
                prune(&mut s.b);
                let (a, b) = (empty(&s.a), empty(&s.b));
                if a && !b {
                    *node = std::mem::replace(&mut s.b, Node::Group(Group::default()));
                } else if b && !a {
                    *node = std::mem::replace(&mut s.a, Node::Group(Group::default()));
                } else if a && b {
                    *node = Node::Group(Group::default());
                }
            }
        }
        cut(&mut self.root, panel);
        // Leave the footer split in place even if the last workspace panel floats.
        match &mut self.root {
            Node::Split(s) if matches!(&s.b, Node::Group(g) if g.panels == [Panel::Imports]) => prune(&mut s.a),
            root => prune(root),
        }
    }

    /// Put `panel` where `to` says. False when the place is the panel
    /// itself, or a panel that is not docked.
    pub fn dock(&mut self, panel: Panel, to: Drop) -> bool {
        let reference = match to {
            Drop::Tab(p) | Drop::Edge(p, _) => Some(p),
            Drop::Window(_) => None,
        };
        if panel == Panel::Imports || reference == Some(Panel::Imports) {
            return false;
        }
        if let Some(p) = reference
            && (p == panel || !self.is_docked(p))
        {
            return false;
        }
        self.forget(panel);
        self.reveal(panel);
        let fresh = Node::Group(Group { panels: vec![panel], active: 0 });
        match to {
            Drop::Tab(p) => {
                let mut path = Vec::new();
                Self::path_of(&self.root, p, &mut path);
                if let Some(Node::Group(g)) = Self::node_at_mut(&mut self.root, &path) {
                    g.panels.push(panel);
                    g.active = g.panels.len() - 1;
                }
            }
            Drop::Edge(p, side) => {
                let mut path = Vec::new();
                Self::path_of(&self.root, p, &mut path);
                if let Some(slot) = Self::node_at_mut(&mut self.root, &path) {
                    let old = std::mem::replace(slot, Node::Group(Group::default()));
                    *slot = Self::beside(old, fresh, side, 0.5);
                }
            }
            Drop::Window(side) => {
                let workspace = match &mut self.root {
                    Node::Split(s) if matches!(&s.b, Node::Group(g) if g.panels == [Panel::Imports]) => &mut s.a,
                    root => root,
                };
                let old = std::mem::replace(workspace, Node::Group(Group::default()));
                let first = matches!(side, Side::Left | Side::Top);
                // A bar along the edge, a quarter of the window.
                *workspace = Self::beside(old, fresh, side, if first { 0.25 } else { 0.75 });
            }
        }
        true
    }

    fn beside(old: Node, fresh: Node, side: Side, ratio: f32) -> Node {
        let axis = if matches!(side, Side::Left | Side::Right) { Axis::Across } else { Axis::Down };
        let (a, b) = if matches!(side, Side::Left | Side::Top) { (fresh, old) } else { (old, fresh) };
        Node::Split(Box::new(Split { axis, ratio, auto: None, pinned: true, a, b }))
    }

    /// Let `panel` float in a window of its own at `rect`.
    pub fn float(&mut self, panel: Panel, rect: Area) {
        if panel == Panel::Imports {
            return;
        }
        self.forget(panel);
        self.reveal(panel);
        self.floats.push(Float { panel, rect });
    }

    fn reveal(&mut self, panel: Panel) {
        if panel == Panel::Imports {
            self.closed.extend(DRAWERS);
        } else if panel.drawer().is_some() {
            self.close(Panel::Imports);
        }
        self.closed.remove(&panel);
    }

    /// Close `panel`; the World stays open ([`Panel::closable`]).
    pub fn close(&mut self, panel: Panel) {
        if panel.closable() {
            self.closed.insert(panel);
        }
    }

    /// Show `panel` again where it was, and bring its tab forward.
    pub fn open(&mut self, panel: Panel) {
        self.reveal(panel);
        self.activate(panel);
    }

    /// Bring a docked panel's tab forward.
    pub fn activate(&mut self, panel: Panel) {
        let mut path = Vec::new();
        if Self::path_of(&self.root, panel, &mut path)
            && let Some(Node::Group(g)) = Self::node_at_mut(&mut self.root, &path)
            && let Some(i) = g.panels.iter().position(|p| *p == panel)
        {
            g.active = i;
        }
    }

    /// The panel put back among its place in the default layout: a tab
    /// beside the first of its default neighbours still docked, else along
    /// the window's right edge.
    pub fn redock(&mut self, panel: Panel) {
        let home = Dock::preset(Preset::Default);
        let to = home
            .neighbours(panel)
            .into_iter()
            .find(|p| *p != panel && self.is_docked(*p))
            .map_or(Drop::Window(Side::Right), Drop::Tab);
        self.dock(panel, to);
    }

    /// Set the share of the split at `path`: the user's, which holds.
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        if let Some(Node::Split(s)) = Self::node_at_mut(&mut self.root, path)
            && ratio.is_finite()
        {
            s.ratio = ratio.clamp(0.05, 0.95);
            s.pinned = true;
        }
    }

    /// A split back to the share the window gives it.
    pub fn unpin(&mut self, path: &[bool]) {
        if let Some(Node::Split(s)) = Self::node_at_mut(&mut self.root, path) {
            s.pinned = false;
        }
    }

    /// Every split that follows the window follows it again: a share the
    /// window is asked for (`chain.layout {here}`, the backtick key) lets go
    /// of the one a drag pinned.
    pub fn follow_window(&mut self) {
        fn walk(node: &mut Node) {
            if let Node::Split(s) = node {
                if matches!(s.auto, Some(Auto::Main(_))) {
                    s.pinned = false;
                }
                walk(&mut s.a);
                walk(&mut s.b);
            }
        }
        walk(&mut self.root);
    }

    /// Swap the two sides of the main split (the viewport or tag browser
    /// from one edge to the other).
    pub fn mirror_main(&mut self) {
        fn walk(node: &mut Node) -> bool {
            let Node::Split(s) = node else { return false };
            if let Some(Auto::Main(flip)) = s.auto {
                std::mem::swap(&mut s.a, &mut s.b);
                s.ratio = 1.0 - s.ratio;
                s.auto = Some(Auto::Main(!flip));
                return true;
            }
            walk(&mut s.a) || walk(&mut s.b)
        }
        walk(&mut self.root);
    }

    /// The main split has its sides swapped.
    pub fn mirrored(&self) -> bool {
        fn walk(node: &Node) -> Option<bool> {
            let Node::Split(s) = node else { return None };
            match s.auto {
                Some(Auto::Main(flip)) => Some(flip),
                _ => walk(&s.a).or_else(|| walk(&s.b)),
            }
        }
        walk(&self.root).unwrap_or(false)
    }

    /// The drawer tab in front: the first open drawer panel, the active
    /// tab of its group before the others.
    pub fn front_drawer(&self) -> Option<Drawer> {
        let open: Vec<Panel> = DRAWERS.into_iter().filter(|p| self.is_open(*p)).collect();
        open.iter()
            .copied()
            .find(|p| self.group_of(*p).is_some_and(|g| g.panels.get(g.active) == Some(p)))
            .or_else(|| open.first().copied())
            .and_then(Panel::drawer)
    }

    /// The drawer tab `d` is the one in front: open it, and close the
    /// drawer panels that share its group. `None` closes them all.
    pub fn set_drawer(&mut self, d: Option<Drawer>) {
        match d {
            None => DRAWERS.into_iter().for_each(|p| self.close(p)),
            Some(d) => {
                let panel = Panel::of_drawer(d);
                for other in self.neighbours(panel) {
                    if other != panel && other.drawer().is_some() {
                        self.close(other);
                    }
                }
                self.open(panel);
            }
        }
    }

    // --- placing ---

    fn shows(&self, panel: Panel, vis: &dyn Fn(Panel) -> bool) -> bool {
        self.is_open(panel) && vis(panel)
    }

    fn any_shown(&self, node: &Node, vis: &dyn Fn(Panel) -> bool) -> bool {
        match node {
            Node::Group(g) => g.panels.iter().any(|p| self.shows(*p, vis)),
            Node::Split(s) => self.any_shown(&s.a, vis) || self.any_shown(&s.b, vis),
        }
    }

    /// The rectangles of the panels that show (`vis` is what can draw now,
    /// a closed panel never shows) in `area`; `auto` is the share a split
    /// that follows the window takes there.
    pub fn place(&self, area: Area, vis: &dyn Fn(Panel) -> bool, auto: &dyn Fn(Auto, Area) -> f32) -> Placed {
        let mut out = Placed::default();
        self.place_node(&self.root, &mut Vec::new(), area, vis, auto, &mut out);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn place_child(
        &self,
        second: bool,
        node: &Node,
        area: Area,
        path: &mut Vec<bool>,
        vis: &dyn Fn(Panel) -> bool,
        auto: &dyn Fn(Auto, Area) -> f32,
        out: &mut Placed,
    ) {
        path.push(second);
        self.place_node(node, path, area, vis, auto, out);
        path.pop();
    }

    fn place_node(
        &self,
        node: &Node,
        path: &mut Vec<bool>,
        area: Area,
        vis: &dyn Fn(Panel) -> bool,
        auto: &dyn Fn(Auto, Area) -> f32,
        out: &mut Placed,
    ) {
        match node {
            Node::Group(g) => {
                let panels: Vec<Panel> = g.panels.iter().copied().filter(|p| self.shows(*p, vis)).collect();
                let front = g.panels.get(g.active).copied().filter(|p| panels.contains(p));
                if let Some(active) = front.or_else(|| panels.first().copied()) {
                    out.leaves.push(Leaf { path: path.clone(), rect: area, panels, active });
                }
            }
            Node::Split(s) => {
                let (a, b) = (self.any_shown(&s.a, vis), self.any_shown(&s.b, vis));
                match (a, b) {
                    (false, false) => {}
                    (true, false) => self.place_child(false, &s.a, area, path, vis, auto, out),
                    (false, true) => self.place_child(true, &s.b, area, path, vis, auto, out),
                    (true, true) => {
                        let ratio = match s.auto {
                            Some(kind) if !s.pinned => {
                                let r = auto(kind, area);
                                if matches!(kind, Auto::Main(true)) { 1.0 - r } else { r }
                            }
                            _ => s.ratio,
                        };
                        let total = match s.axis {
                            Axis::Across => area.w,
                            Axis::Down => area.h,
                        } - GAP;
                        let least = SIDE_MIN.min(total * 0.4).max(1.0);
                        let first = (total * ratio).clamp(least, (total - least).max(least)).round();
                        let (ra, rb, bar) = match s.axis {
                            Axis::Across => (
                                Area::new(area.x, area.y, first, area.h),
                                Area::new(area.x + first + GAP, area.y, area.w - first - GAP, area.h),
                                Area::new(area.x + first + GAP * 0.5 - DIVIDER_W * 0.5, area.y, DIVIDER_W, area.h),
                            ),
                            Axis::Down => (
                                Area::new(area.x, area.y, area.w, first),
                                Area::new(area.x, area.y + first + GAP, area.w, area.h - first - GAP),
                                Area::new(area.x, area.y + first + GAP * 0.5 - DIVIDER_W * 0.5, area.w, DIVIDER_W),
                            ),
                        };
                        out.dividers.push(Divider {
                            path: path.clone(),
                            axis: s.axis,
                            parent: area,
                            rect: bar,
                            auto: s.auto.is_some() && !s.pinned,
                        });
                        self.place_child(false, &s.a, ra, path, vis, auto, out);
                        self.place_child(true, &s.b, rb, path, vis, auto, out);
                    }
                }
            }
        }
    }

    // --- keeping ---

    pub fn snapshot(&self) -> Value {
        fn node(n: &Node) -> Value {
            match n {
                Node::Group(g) => json!({
                    "tabs": g.panels.iter().map(|p| p.id()).collect::<Vec<_>>(),
                    "active": g.panels.get(g.active).map(|p| p.id()),
                }),
                Node::Split(s) => json!({
                    "axis": match s.axis { Axis::Across => "across", Axis::Down => "down" },
                    "ratio": s.ratio,
                    "auto": match s.auto {
                        Some(Auto::Main(false)) => json!("main"),
                        Some(Auto::Main(true)) => json!("main-flipped"),
                        Some(Auto::Drawer) => json!("drawer"),
                        None => Value::Null,
                    },
                    "pinned": s.pinned,
                    "a": node(&s.a),
                    "b": node(&s.b),
                }),
            }
        }
        json!({
            "root": node(&self.root),
            "floats": self.floats.iter().map(|f| json!({"panel": f.panel.id(), "rect": f.rect.json()})).collect::<Vec<_>>(),
            "closed": self.closed.iter().map(|p| p.id()).collect::<Vec<_>>(),
        })
    }

    /// The dock a snapshot kept. A snapshot that is not one, or has lost
    /// every panel, gives the default; a panel it never heard of (one added
    /// since) sits beside the Inspector, closed when it is a drawer's.
    pub fn restore(value: &Value) -> Dock {
        fn node(v: &Value, depth: usize, seen: &mut BTreeSet<Panel>) -> Option<Node> {
            if depth > 16 {
                return None;
            }
            if let Some(tabs) = v["tabs"].as_array() {
                let panels: Vec<Panel> = tabs
                    .iter()
                    .filter_map(|t| Panel::parse(t.as_str()?))
                    .filter(|p| seen.insert(*p))
                    .collect();
                let active = v["active"].as_str().and_then(Panel::parse);
                let at = active.and_then(|a| panels.iter().position(|p| *p == a)).unwrap_or(0);
                return Some(Node::Group(Group { panels, active: at }));
            }
            let axis = match v["axis"].as_str()? {
                "across" => Axis::Across,
                "down" => Axis::Down,
                _ => return None,
            };
            let auto = match v["auto"].as_str() {
                Some("main") => Some(Auto::Main(false)),
                Some("main-flipped") => Some(Auto::Main(true)),
                Some("drawer") => Some(Auto::Drawer),
                _ => None,
            };
            let ratio = v["ratio"].as_f64().map(|r| r as f32).filter(|r| r.is_finite() && *r > 0.0 && *r < 1.0)?;
            Some(Node::Split(Box::new(Split {
                axis,
                ratio,
                auto,
                pinned: v["pinned"].as_bool().unwrap_or(false),
                a: node(&v["a"], depth + 1, seen)?,
                b: node(&v["b"], depth + 1, seen)?,
            })))
        }
        let mut seen = BTreeSet::new();
        let Some(root) = node(&value["root"], 0, &mut seen) else {
            return Dock::default();
        };
        let mut dock = Dock { root, floats: Vec::new(), closed: BTreeSet::new() };
        for f in value["floats"].as_array().into_iter().flatten() {
            if let (Some(panel), Some(rect)) = (f["panel"].as_str().and_then(Panel::parse), Area::from_json(&f["rect"]))
                && seen.insert(panel)
            {
                dock.floats.push(Float { panel, rect });
            }
        }
        dock.closed = value["closed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Panel::parse(p.as_str()?))
            // A layout kept from before the World could not close opens it.
            .filter(|p| p.closable())
            .collect();
        if seen.is_empty() {
            return Dock::default();
        }
        let imports_open = seen.contains(&Panel::Imports) && dock.is_open(Panel::Imports);
        dock.pin_imports();
        let front = dock.group_of(Panel::Bench).and_then(|g| g.panels.get(g.active).copied());
        for p in Panel::ALL {
            if p == Panel::Imports || seen.contains(&p) {
                continue;
            }
            let to = if DRAWERS.contains(&p) {
                DRAWERS.iter().copied().find(|&d| d != Panel::Imports && dock.is_docked(d))
                    .map_or(Drop::Window(Side::Bottom), Drop::Tab)
            } else if dock.is_docked(Panel::Bench) {
                Drop::Tab(Panel::Bench)
            } else {
                Drop::Window(Side::Right)
            };
            dock.dock(p, to);
            // Docking opens a panel, so a drawer is closed after it.
            if DRAWERS.contains(&p) {
                dock.closed.insert(p);
            }
        }
        if imports_open {
            dock.open(Panel::Imports);
        } else {
            dock.close(Panel::Imports);
        }
        if let Some(front) = front {
            dock.activate(front);
        }
        dock
    }

    /// The tree and the floats as `layout.get` answers them.
    pub fn describe(&self) -> Value {
        fn node(n: &Node) -> Value {
            match n {
                Node::Group(g) => json!({
                    "tabs": g.panels.iter().map(|p| p.id()).collect::<Vec<_>>(),
                    "active": g.panels.get(g.active).map(|p| p.id()),
                }),
                Node::Split(s) => json!({
                    "split": match s.axis { Axis::Across => "across", Axis::Down => "down" },
                    "ratio": (s.ratio * 1000.0).round() / 1000.0,
                    "follows_window": s.auto.is_some() && !s.pinned,
                    "a": node(&s.a),
                    "b": node(&s.b),
                }),
            }
        }
        json!({
            "tree": node(&self.root),
            "floating": self.floats.iter().map(|f| json!({"panel": f.panel.id(), "rect": f.rect.json()})).collect::<Vec<_>>(),
            "closed": self.closed.iter().map(|p| p.id()).collect::<Vec<_>>(),
        })
    }
}

/// The hit width of a divider, points.
pub const DIVIDER_W: f32 = 7.0;

impl super::App {
    /// The repository's layout is in front: the Tags home, or no level to
    /// show.
    pub fn on_repository(&self) -> bool {
        self.frame.repository
            || !(self.session.is_open() || self.session.reference().is_some() || self.loaded_halo1().is_some())
    }

    /// The dock of the workspace in front.
    pub fn dock_index(&self) -> usize {
        usize::from(!self.on_repository())
    }

    /// The drawer tab follows the dock after a move: the row and
    /// `chain.layout {drawer}` read `frame.drawer`.
    pub fn dock_changed(&mut self) {
        let front = self.frame.docks[self.dock_index()].front_drawer();
        self.frame.drawer = front;
        self.frame.drawer_seen = front;
        self.frame.docks.iter_mut().for_each(|d| d.set_drawer(front));
    }

    /// Every panel back at its place in `preset`, the widths back to what
    /// the window gives them (Window > Reset layout). The lock stays.
    pub fn reset_layout(&mut self, preset: Preset) {
        self.frame.docks = [Dock::preset(preset), Dock::preset(preset)];
        self.frame.widths = Default::default();
        self.frame.world_beside = None;
        super::bench_share::reset(self);
        self.dock_changed();
    }

    /// Show a closed panel where it was, or close an open one (the
    /// Window menu's rows). A tool also shows its tool.
    pub fn toggle_panel(&mut self, panel: Panel) {
        let index = self.dock_index();
        if self.frame.docks[index].is_open(panel) {
            self.frame.docks[index].close(panel);
        } else {
            if panel.drawer().is_some() {
                self.frame.home = false;
            }
            self.frame.docks[index].open(panel);
            if let Some(tab) = panel.tool() {
                self.choose_level_tab(tab);
            }
        }
        self.dock_changed();
    }
}

#[cfg(test)]
#[path = "dock_tests.rs"]
mod tests;
