//! Every view is anchored to something (docs/apps/studio/design-standards.md,
//! "Views are anchored"). A window that is not a frame pane (`frame::pinned`)
//! is placed here: an overlay at a named corner or edge of its host's
//! rectangle with a fixed offset, a dialog at the centre of the main
//! window, a toast in the bottom right corner. The place is set every
//! frame from the host's current rectangle, and the window's pivot is its
//! anchor, so it grows away from it. None of them can be dragged, and none
//! is saved: a restart cannot bring back an old floating place.
use std::cell::RefCell;

use dear_imgui_rs::{Ui, Window, WindowFlags, sys};

/// A corner, an edge's middle or the centre of a host rectangle.
// Every anchor is offered; the app uses a few of them.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Centre,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    #[cfg(test)]
    pub const ALL: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Centre,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ];

    /// Where the anchor is across and down the host (0, half or 1), and so
    /// the window's own pivot.
    pub fn frac(self) -> [f32; 2] {
        match self {
            Anchor::TopLeft => [0.0, 0.0],
            Anchor::Top => [0.5, 0.0],
            Anchor::TopRight => [1.0, 0.0],
            Anchor::Left => [0.0, 0.5],
            Anchor::Centre => [0.5, 0.5],
            Anchor::Right => [1.0, 0.5],
            Anchor::BottomLeft => [0.0, 1.0],
            Anchor::Bottom => [0.5, 1.0],
            Anchor::BottomRight => [1.0, 1.0],
        }
    }
}

/// The rectangle a window is anchored to, in screen points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Host {
    pub pos: [f32; 2],
    pub size: [f32; 2],
}

impl Host {
    /// The main window's work area: below the menu bar, the whole window.
    pub fn main(ui: &Ui) -> Host {
        let vp = ui.main_viewport();
        Host { pos: vp.work_pos(), size: vp.work_size() }
    }

    /// `[x, y, w, h]`.
    pub fn rect(r: [f32; 4]) -> Host {
        Host { pos: [r[0], r[1]], size: [r[2], r[3]] }
    }

    /// A point, for a list that follows a caret or a field.
    pub fn point(at: [f32; 2]) -> Host {
        Host { pos: at, size: [0.0, 0.0] }
    }
}

/// The flags every anchored window takes: never dragged, never docked,
/// never saved to the layout file.
pub const ANCHORED: WindowFlags = WindowFlags::NO_MOVE
    .union(WindowFlags::NO_SAVED_SETTINGS)
    .union(WindowFlags::NO_DOCKING)
    .union(WindowFlags::NO_COLLAPSE);

/// The gap a toast keeps from the main window's corner.
pub const TOAST_OFFSET: [f32; 2] = [16.0, 16.0];

/// The point a window anchored at `anchor` of `host`, `offset` in from it,
/// is pinned by, and its pivot. The offset points into the host: right of
/// a left edge, left of a right edge, below a top edge, above a bottom
/// edge; from the centre line it moves right and down.
pub fn place(host: Host, anchor: Anchor, offset: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let f = anchor.frac();
    let mut at = [0.0; 2];
    for axis in 0..2 {
        let inward = if f[axis] == 1.0 { -1.0 } else { 1.0 };
        at[axis] = host.pos[axis] + host.size[axis] * f[axis] + inward * offset[axis];
    }
    (at, f)
}

/// A window anchored this frame, for the test that resizes the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub name: String,
    pub host: Host,
    pub anchor: Anchor,
    pub offset: [f32; 2],
}

thread_local! {
    /// The frame the record is of, and the windows anchored in it.
    static PLACED: RefCell<(usize, Vec<Placed>)> = const { RefCell::new((0, Vec::new())) };
}

/// The windows anchored in the last frame that anchored any.
#[cfg(test)]
pub fn placed() -> Vec<Placed> {
    PLACED.with(|p| p.borrow().1.clone())
}

/// The window `name`, anchored at `anchor` of `host`, `offset` in from it,
/// with `flags` and [`ANCHORED`]. Chain its size, close button and body;
/// not `.flags` or `.position`, which would drop the anchor.
pub fn anchored_window<'ui>(
    ui: &'ui Ui,
    name: &str,
    host: Host,
    anchor: Anchor,
    offset: [f32; 2],
    flags: WindowFlags,
) -> Window<'ui> {
    let (at, pivot) = place(host, anchor, offset);
    let frame = ui.frame_count();
    PLACED.with(|p| {
        let mut p = p.borrow_mut();
        if p.0 != frame {
            *p = (frame, Vec::new());
        }
        p.1.push(Placed { name: name.to_owned(), host, anchor, offset });
    });
    // SAFETY: sets the next window's position on the UI thread's context;
    // the window below is the next one begun.
    unsafe {
        sys::igSetNextWindowPos(
            sys::ImVec2_c { x: at[0], y: at[1] },
            sys::ImGuiCond_Always,
            sys::ImVec2_c { x: pivot[0], y: pivot[1] },
        );
    }
    ui.window(name.to_owned()).flags(ANCHORED | flags)
}

/// The toast: the bottom right corner of the main window, growing up and
/// left as its text does.
pub fn toast_window<'ui>(ui: &'ui Ui, name: &str, flags: WindowFlags) -> Window<'ui> {
    anchored_window(ui, name, Host::main(ui), Anchor::BottomRight, TOAST_OFFSET, flags)
}

/// Centre the next window, a modal dialog, on the main window every frame
/// unless its caller placed it (`theme::dialog_surface`).
pub fn centre_next_dialog(ui: &Ui) {
    // SAFETY: reads the next window's data and sets its position on the UI
    // thread's context.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() || ((*ctx).NextWindowData.HasFlags & sys::ImGuiNextWindowDataFlags_HasPos) != 0 {
            return;
        }
        let (at, pivot) = place(Host::main(ui), Anchor::Centre, [0.0, 0.0]);
        sys::igSetNextWindowPos(
            sys::ImVec2_c { x: at[0], y: at[1] },
            sys::ImGuiCond_Always,
            sys::ImVec2_c { x: pivot[0], y: pivot[1] },
        );
    }
}

/// `ini` without its `[Window]` sections: the layout file keeps the
/// field panel's and Studio's own sections, never a window's old place.
pub fn without_window_places(ini: &str) -> String {
    let mut out = String::with_capacity(ini.len());
    let mut skip = false;
    for line in ini.split_inclusive('\n') {
        let head = line.trim_start();
        if head.starts_with('[') {
            skip = head.starts_with("[Window]");
        }
        if !skip {
            out.push_str(line);
        }
    }
    out
}

/// The anchored windows that drifted: each [`Placed`] whose window, found
/// by name in `windows` (`[x0, y0, x1, y1]`), does not have its anchor
/// point `offset` in from its host's anchor, within a point.
#[cfg(test)]
pub fn drifted(placed: &[Placed], windows: &[(String, [f32; 4])]) -> Vec<String> {
    let mut out = Vec::new();
    for p in placed {
        let Some((_, r)) = windows.iter().find(|(n, _)| *n == p.name) else {
            continue;
        };
        let (at, f) = place(p.host, p.anchor, p.offset);
        let own = [r[0] + (r[2] - r[0]) * f[0], r[1] + (r[3] - r[1]) * f[1]];
        if (own[0] - at[0]).abs() > 1.0 || (own[1] - at[1]).abs() > 1.0 {
            out.push(format!("{}: its {:?} is at {own:?}, the anchor at {at:?}", p.name, p.anchor));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchored_views_place_each_anchor_inward_from_its_host() {
        let host = Host { pos: [100.0, 50.0], size: [800.0, 600.0] };
        let off = [10.0, 20.0];
        assert_eq!(place(host, Anchor::TopLeft, off), ([110.0, 70.0], [0.0, 0.0]));
        assert_eq!(place(host, Anchor::TopRight, off), ([890.0, 70.0], [1.0, 0.0]));
        assert_eq!(place(host, Anchor::BottomRight, off), ([890.0, 630.0], [1.0, 1.0]));
        assert_eq!(place(host, Anchor::BottomLeft, off), ([110.0, 630.0], [0.0, 1.0]));
        assert_eq!(place(host, Anchor::Centre, [0.0, 0.0]), ([500.0, 350.0], [0.5, 0.5]));
        assert_eq!(place(host, Anchor::Bottom, [0.0, 8.0]), ([500.0, 642.0], [0.5, 1.0]));
    }

    #[test]
    fn anchored_views_drop_old_window_places_from_the_layout() {
        let ini = "[Window][Debug##Default]\nPos=60,60\nSize=400,400\n\n[Table][0x1]\nColumn 0 Width=40\n\n[Window][History###history]\nPos=900,10\n\n[Studio][Tags]\nchanged=1\n";
        assert_eq!(without_window_places(ini), "[Table][0x1]\nColumn 0 Width=40\n\n[Studio][Tags]\nchanged=1\n");
    }

    /// Through Dear ImGui: the main window resizes between frames and every
    /// anchored window keeps its offset from its anchor, whatever its size.
    #[test]
    fn anchored_views_keep_their_offsets_as_the_window_resizes() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([1280.0, 800.0], 1.0) else {
            return;
        };
        let names: Vec<String> = Anchor::ALL.iter().map(|a| format!("##anchored-{a:?}")).collect();
        for (frame, size) in [[1280.0, 800.0], [1280.0, 800.0], [1600.0, 1000.0], [900.0, 640.0], [1440.0, 720.0]]
            .into_iter()
            .enumerate()
        {
            h.resize(size);
            // Twice at each size: the second frame is the settled one.
            for _ in 0..2 {
                h.draw(|ui| {
                    for (a, name) in Anchor::ALL.iter().zip(&names) {
                        // Content that grows with the frames, so a size change
                        // must grow away from the anchor.
                        anchored_window(ui, name, Host::main(ui), *a, [12.0, 8.0], WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_DECORATION)
                            .build(|| ui.text("x".repeat(4 + frame * 3)));
                    }
                })
                .unwrap();
            }
            let placed = placed();
            assert_eq!(placed.len(), Anchor::ALL.len());
            let windows: Vec<(String, [f32; 4])> = h.scene.windows.iter().map(|w| (w.name.clone(), w.rect)).collect();
            let drift = drifted(&placed, &windows);
            assert!(drift.is_empty(), "{size:?}: {drift:?}");
            for p in &placed {
                assert!(windows.iter().any(|(n, _)| *n == p.name), "{} not drawn", p.name);
            }
        }
    }

    /// Studio's own frame: every window it anchors keeps its offset as the
    /// main window resizes.
    #[test]
    fn anchored_views_hold_in_studios_frame_as_it_resizes() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([1280.0, 800.0], 1.0) else {
            return;
        };
        let mut app = crate::app::App::new();
        crate::ui::toast::push("A notice");
        for size in [[1280.0, 800.0], [1680.0, 1050.0], [1024.0, 700.0]] {
            h.resize(size);
            for _ in 0..3 {
                h.frame(&mut app, 1.0 / 60.0).unwrap();
            }
            let placed = placed();
            assert!(!placed.is_empty(), "the bar and the toast are anchored");
            let windows: Vec<(String, [f32; 4])> = h.scene.windows.iter().map(|w| (w.name.clone(), w.rect)).collect();
            let drift = drifted(&placed, &windows);
            assert!(drift.is_empty(), "{size:?}: {drift:?}");
        }
    }

    /// Every `ui.window(` outside tests is a frame pane (`frame::pinned`,
    /// `frame::pane`) or on [`MOVABLE`]; every other window goes through
    /// [`anchored_window`] or [`toast_window`]; a tool is a page (`ui::tool_pages`).
    #[test]
    fn anchored_views_leave_no_free_window() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let mut allowed = std::collections::BTreeSet::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                let text = std::fs::read_to_string(&path).unwrap();
                for site in free_windows(&text) {
                    match MOVABLE.iter().find(|(file, _)| rel.starts_with(file)) {
                        Some((file, _)) => {
                            allowed.insert(*file);
                        }
                        None => found.push(format!("src/{rel}:{site}")),
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "windows not anchored (use frame::pinned, controls::anchored_window or toast_window; a tool is a page of the strip): {found:#?}"
        );
        let stale: Vec<&str> = MOVABLE.iter().map(|(f, _)| *f).filter(|f| !allowed.contains(f)).collect();
        assert!(stale.is_empty(), "MOVABLE names files with no free window: {stale:?}");
    }

    #[test]
    fn anchored_views_check_finds_a_bare_window_and_passes_a_pinned_one() {
        let text = "fn a(ui: &Ui) {\n    ui.window(\"Free\")\n        .size([1.0, 1.0], Condition::Always)\n        .build(|| {});\n    let w = pinned(ui.window(\"Pane\"), r, WindowFlags::empty());\n    pane(\n        ui.window(\"Two lines\"),\n        WindowFlags::empty(),\n    );\n    grants.window();\n}\n#[cfg(test)]\nmod tests {\n    fn t(ui: &Ui) { ui.window(\"Test\").build(|| {}); }\n}\n";
        assert_eq!(free_windows(text), [2]);
    }
}

/// The windows that may move or are placed by something other than this
/// module, by file prefix under `src/`, and why.
#[cfg(test)]
const MOVABLE: [(&str, &str); 5] = [
    // The browser build's panels dock into its dock space, and a user may
    // float or redock them: the web shell's docking layout is the region.
    ("web/shell.rs", "the web shell's dock panels"),
    // The headless test harness draws its own test windows.
    ("headless/", "test windows"),
    // What a drag carries follows the pointer.
    ("ui/kit/drag.rs", "the card under the pointer in a drag"),
    // The colour picker kept open, which its title moves, and the
    // eyedropper's loupe at the pointer.
    ("ui/kit/colour/", "the colour picker's pane and the eyedropper's loupe"),
    // The helper itself.
    ("ui/controls/anchored.rs", "anchored_window"),
];

/// The 1-based lines of each `ui.window(` in `text`, before its test
/// module (a column-0 `#[cfg(test)]` over a `mod`), that no frame pane
/// wraps (`pinned(` or `pane(` on its line or the line before).
#[cfg(test)]
fn free_windows(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let is_mod = |l: &str| l.starts_with("mod ") || l.starts_with("pub mod ") || l.starts_with("pub(crate) mod ");
    let end = (0..lines.len())
        .find(|&i| {
            (lines[i].starts_with("#[cfg(test)]") || lines[i].starts_with("#[cfg(all(test"))
                && lines.get(i + 1).is_some_and(|l| is_mod(l))
        })
        .unwrap_or(lines.len());
    let ends_in_ui = |s: &str| s.ends_with("ui") && !s[..s.len() - 2].ends_with(|c: char| c.is_alphanumeric() || c == '_');
    let mut out = Vec::new();
    for i in 0..end {
        let line = lines[i];
        let Some(at) = line.find(".window(") else { continue };
        // The receiver: `ui` on this line, or `ui` ending the line before.
        let before = line[..at].trim_end();
        let ui = if before.is_empty() { i > 0 && ends_in_ui(lines[i - 1].trim_end()) } else { ends_in_ui(before) };
        if !ui {
            continue;
        }
        let near = if i > 0 { format!("{}\n{line}", lines[i - 1]) } else { line.to_owned() };
        if !(near.contains("pinned(") || near.contains("pane(")) {
            out.push(i + 1);
        }
    }
    out
}
