//! The menus on the overlay stage (docs/engine/native-render/post/native-post-hud.md, "The
//! menus on the overlay"; docs/graphics/retire-d3d.md, slice R7): which of
//! a screen's sorted widgets the host draws from the scene's overlay, where
//! in the frame, and which of the game's widget draws it then leaves out.
//!
//! One list is one call of `0x002353a5` (Code, `h2 disasm`): it collects
//! a screen's shown widgets (`0x0023566a`), sorts them with the C
//! runtime's `qsort` and the comparator `0x002356d8`, calls the screen's
//! pre-draw slot, takes the depth window, and calls the draw (`+0x10`, at
//! `points::ui_render::ITEM_CALL`) of each entry whose depth is inside it.
//! At [`LIST_READY`] the list is read as the guest sorted it ([`at_list`]);
//! each drawn entry's widget is read and listed (`scene_extract::ui`), and
//! consecutive drawn entries that list exactly form a run ([`plan`]). At a
//! run's first draw the host places one overlay pass with the run's items
//! (`super::Host::ui_pass`), and each claimed entry's draw is skipped as a
//! host-drawn widget's is. At [`LIST_DONE`] the claim closes; a list whose
//! skipped draws are not its claimed ones is counted and its screen is not
//! claimed again until the next map ([`close`]). A bitmap widget's draw
//! is read by [`bitmaps`]. A shader bitmap's draw is the game's here and
//! its quad is the overlay's at the shader quad
//! (`super::hud_overlay::menu_shader_quad`): it ends a run and is not
//! refused.

pub mod bitmaps;

mod list;
pub(super) mod model;
pub(in crate::native_hud) mod text;

pub use scene_extract::ui::{BUTTON_GLYPHS, ICON_GLYPHS, Justify, TextLayout, UiGlyph, UiText};
use std::cell::RefCell;

use guest_layout::memory::GuestMemory;
use guest_layout::{Off, global};
use scene_extract::tags::tag_view;
use sim_tags::generated::layout::{Matg, MatgInterface, Scnr, Wgtz, Wigl};
pub use guest_layout::points::ui_render::{LIST_DONE, LIST_READY};
use frame_scene::Overlay;
use scene_extract::GuestRead;
use scene_extract::ui::{self as walk, NoText, UiDraw, UiFrame, UiScreen, Unread};
use timeline::native::Ui;

/// Read the signed halfword through its aligned guest word.
fn short(mem: &dyn GuestRead, addr: u32) -> Option<i16> {
    let w = mem.read_u32(addr & !3)?;
    Some((w >> ((addr & 2) * 8)) as i16)
}

/// The first element of a globals block. The guest tests the count for
/// equality to zero before loading the pointer.
fn first_global(
    mem: &dyn GuestRead,
    matg: u32,
    count: Off<i32>,
    elements: Off<u32>,
) -> Option<Option<u32>> {
    if mem.read_u32(matg.checked_add(count.offset)?)? == 0 {
        return Some(None);
    }
    let at = mem.read_u32(matg.checked_add(elements.offset)?)?;
    Some((at != 0).then_some(at))
}

/// `0x001482e8` selects the scenario's screen collection.
/// An absent link is ordinary (`Some(None)`). A failed read or overflowing
/// address propagates to the caller as an outer `None`.
fn screen_collection(mem: &dyn GuestRead) -> Option<Option<Wgtz>> {
    let read = |at| mem.read_u32(at);
    let scenario = read(global::SCENARIO.base)?;
    if scenario == 0 {
        return Some(None);
    }
    let matg = read(global::GLOBALS_TAG.base)?;
    if matg == 0 {
        return Some(None);
    }
    let Some(interface) = first_global(mem, matg, Matg::INTERFACE_COUNT, Matg::INTERFACE)? else {
        return Some(None);
    };
    let slot = match short(mem, scenario.checked_add(Scnr::SCENARIO_TYPE.offset)?)? {
        0 => MatgInterface::CAMPAIGN_UI_GLOBALS,
        1 => MatgInterface::MULTIPLAYER_UI_GLOBALS,
        2 => MatgInterface::MAINMENU_UI_GLOBALS,
        _ => return Some(None),
    };
    let datum = read(interface.checked_add(slot.offset)?)?;
    if datum == u32::MAX {
        return Some(None);
    }
    let ui = tag_view::<Wgtz>(read, datum)?;
    Some((ui.addr != 0).then_some(ui))
}

/// `0x00148350` follows the collection's reference to shared UI settings.
pub(super) fn shared_globals(mem: &dyn GuestRead) -> Option<Option<Wigl>> {
    let Some(ui) = screen_collection(mem)? else { return Some(None) };
    let shared = mem.read_u32(ui.addr.checked_add(Wgtz::SHARED_GLOBALS.offset)?)?;
    if shared == u32::MAX {
        return Some(None);
    }
    let wigl = tag_view::<Wigl>(|at| mem.read_u32(at), shared)?;
    Some((wigl.addr != 0).then_some(wigl))
}

/// `0x002353a5`'s frame: the entry count at `[ebp-4]`, the window's near
/// and far depths at `[ebp-8]` and `[ebp-0xc]`, the entries from
/// `[ebp-0xc0c]`, `0xc` bytes each (the widget, its depth, its bias), the
/// user argument at `[ebp+8]`.
const COUNT_FROM_EBP: u32 = 4;
const NEAR_FROM_EBP: u32 = 8;
const FAR_FROM_EBP: u32 = 0xc;
const LIST_FROM_EBP: u32 = 0xc0c;
const ENTRY_BYTES: u32 = 0xc;
const ENTRY_DEPTH: u32 = 4;
const ENTRY_BIAS: u32 = 8;
const USER_FROM_EBP: u32 = 8;

/// The screen quads' viewport (`0x00035b90` reads it): four `i16`, top,
/// left, bottom, right.
pub const SCREEN_RECT: u32 = 0x0048_5648;
/// The one viewport the overlay draws menus in: the full UI canvas.
pub const FULL_SCREEN: [i16; 4] = [0, 0, walk::CANVAS[1] as i16, walk::CANVAS[0] as i16];

/// The virtual keyboard screen's draw (vtable `0x00459ba0`).
const KEYBOARD_DRAW: u32 = 0x0023_7c04;

/// One entry of the sorted list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListEntry {
    pub widget: u32,
    pub depth: f32,
    pub bias: i16,
}

/// One sorted list at [`LIST_READY`].
#[derive(Clone, Debug, PartialEq)]
pub struct UiList {
    /// `0x002353a5`'s EBP: names the list.
    pub frame: u32,
    /// The screen widget (EDI).
    pub root: u32,
    pub user: u32,
    /// `[near, far]`: an entry is drawn when its depth is inside.
    pub window: [f32; 2],
    pub entries: Vec<ListEntry>,
}

/// Why a list, or one drawn widget of it, is the game's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuRefusal {
    /// The screen quads' viewport is not the full screen.
    Frame,
    /// The screen's list did not match its claim earlier on the map.
    Mismatched,
    /// The widget's draw is not read yet: the draw and the first check
    /// that refused it.
    Widget(Gap),
    /// A bitmap widget's draw the overlay does not make.
    Bitmap(bitmaps::Refusal),
    /// The overlay refused the widget's items, as the layout noted it
    /// (`layout_cause`): counted as `unlisted`.
    Layout(&'static str),
    /// The overlay refused to join the entry's items to its run.
    Unlisted,
    /// The host did not place the run's pass.
    Pass,
}

impl From<Unread> for MenuRefusal {
    fn from(why: Unread) -> Self {
        MenuRefusal::Widget(why.into())
    }
}

impl From<Gap> for MenuRefusal {
    fn from(why: Gap) -> Self {
        MenuRefusal::Widget(why)
    }
}

/// A drawn widget the overlay does not read, named: the draw it is
/// (`draw`, its `Ui` counter) and the first check on its path that
/// refused it (`cause`, its `scene_kept_ui_widget_<cause>`). A gap with
/// no finer name has the draw's own (`text`, `draw`, `model`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub draw: Unread,
    pub cause: &'static str,
}

impl Gap {
    pub const fn new(draw: Unread, cause: &'static str) -> Self {
        Gap { draw, cause }
    }

    pub const fn text(cause: &'static str) -> Self {
        Gap::new(Unread::Text, cause)
    }

    pub const fn class(cause: &'static str) -> Self {
        Gap::new(Unread::Draw, cause)
    }
}

impl From<Unread> for Gap {
    fn from(draw: Unread) -> Self {
        let cause = match draw {
            Unread::Bitmap => "bitmap_state",
            Unread::Shader => "shader",
            Unread::Text => "text",
            Unread::Model => "model",
            Unread::Draw => "draw",
            Unread::Unreadable => "unreadable",
        };
        Gap { draw, cause }
    }
}

impl MenuRefusal {
    pub fn counter(self) -> Ui {
        match self {
            MenuRefusal::Frame => Ui::OverlayMenuRefusedFrame,
            MenuRefusal::Mismatched => Ui::OverlayMenuRefusedMismatched,
            // Read by `bitmaps`: never a reason of its own.
            MenuRefusal::Widget(Gap { draw: Unread::Bitmap, .. }) => Ui::OverlayMenuRefusedBitmapState,
            MenuRefusal::Bitmap(why) => why.counter(),
            // Drawn at its quad (`plan`): never a reason of its own.
            MenuRefusal::Widget(Gap { draw: Unread::Shader, .. }) => Ui::OverlayMenuShaderFallback,
            MenuRefusal::Widget(Gap { draw: Unread::Text, .. }) => Ui::OverlayMenuRefusedText,
            MenuRefusal::Widget(Gap { draw: Unread::Model, .. }) => Ui::OverlayMenuRefusedModel,
            MenuRefusal::Widget(Gap { draw: Unread::Draw, .. }) => Ui::OverlayMenuRefusedDraw,
            MenuRefusal::Widget(Gap { draw: Unread::Unreadable, .. }) => Ui::OverlayMenuRefusedUnreadable,
            MenuRefusal::Layout(_) | MenuRefusal::Unlisted => Ui::OverlayMenuRefusedUnlisted,
            MenuRefusal::Pass => Ui::OverlayMenuRefusedPass,
        }
    }

    /// What the native menus cannot draw, named. No guest draw takes it
    /// (the device is never made), so it draws as nothing: the gap is
    /// logged once by this name ([`crate::gap`]) and counted by
    /// [`Self::counter`] each time.
    pub fn gap(self) {
        let name = match self {
            MenuRefusal::Frame => "menus: viewport not the full screen".to_string(),
            MenuRefusal::Mismatched => "menus: claim mismatched".to_string(),
            MenuRefusal::Widget(gap) => format!("menus: {:?} {}", gap.draw, gap.cause),
            MenuRefusal::Bitmap(why) => format!("menus: bitmap {why:?}"),
            MenuRefusal::Layout(cause) => format!("menus: unlisted {cause}"),
            MenuRefusal::Unlisted => "menus: unlisted".to_string(),
            MenuRefusal::Pass => "menus: pass".to_string(),
        };
        crate::gap::hit(name, self.counter());
    }
}

/// Consecutive drawn entries the overlay draws: one pass at the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The entries' ordinals, in draw order.
    pub entries: Vec<u32>,
    /// Their items, in that order.
    pub part: Overlay,
    /// `None` until its first entry is drawn; then whether it was placed
    /// (its pass, when it has items) and its entries are left out.
    pub placed: Option<bool>,
}

/// One list's claim: its runs and the draws left out so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub frame: u32,
    pub root: u32,
    /// Per entry: the run it is in.
    pub run_of: Vec<Option<usize>>,
    /// A guest draw ran after planning. Later runs need fresh widget state.
    guest_drew: bool,
    pub runs: Vec<Run>,
    pub skipped: u32,
}

/// A part with nothing to draw: what a gap's entry is given.
pub fn empty_part() -> Overlay {
    Overlay::new(walk::CANVAS)
}

impl Claim {
    /// Entry `i`, a gap, as a run of its own with nothing to draw: its
    /// guest draw is left out like a claimed one and it draws nothing.
    fn leave_out(&mut self, i: u32) {
        self.run_of[i as usize] = Some(self.runs.len());
        self.runs.push(Run { entries: vec![i], part: empty_part(), placed: None });
    }

    /// The draws the claim leaves out: every entry of a run not refused.
    pub fn claimed(&self) -> u32 {
        self.runs
            .iter()
            .filter(|r| r.placed != Some(false))
            .map(|r| r.entries.len() as u32)
            .sum()
    }
}

/// What a draw of the list does under its claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// The game draws it.
    Game,
    /// Left out.
    Skip,
    /// The first entry of run `n`: the run is placed here ([`placed`]),
    /// then the entry is left out, or, not placed, the run is the game's.
    Place(usize),
}

thread_local! {
    /// The game thread's open claims, innermost last.
    static CLAIMS: RefCell<Vec<Claim>> = const { RefCell::new(Vec::new()) };
}

pub(super) struct Ro<'a>(pub(super) &'a dyn GuestMemory);

impl GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// The live portion of the sort frame shared by list planning and a run
/// refreshed after an intervening guest draw.
struct ListFrame {
    first: u32,
    count: u32,
    user: u32,
}

impl ListFrame {
    fn read(mem: &dyn GuestMemory, ebp: u32) -> Option<Self> {
        let count = mem.u32(ebp.checked_sub(COUNT_FROM_EBP)?).ok()?;
        if count == 0 || count as usize > walk::MAX_LISTED {
            return None;
        }
        Some(Self {
            first: ebp.checked_sub(LIST_FROM_EBP)?,
            count,
            user: mem.u32(ebp.checked_add(USER_FROM_EBP)?).ok()?,
        })
    }

    fn entry(&self, mem: &dyn GuestMemory, ordinal: u32) -> Option<ListEntry> {
        if ordinal >= self.count {
            return None;
        }
        let at = self.first.checked_add(ordinal * ENTRY_BYTES)?;
        let mut words = [0; ENTRY_BIAS as usize + 2];
        mem.read(at, &mut words).ok()?;
        Some(ListEntry {
            widget: u32::from_le_bytes(words[..4].try_into().ok()?),
            depth: f32::from_le_bytes(
                words[ENTRY_DEPTH as usize..ENTRY_BIAS as usize].try_into().ok()?,
            ),
            bias: i16::from_le_bytes(words[ENTRY_BIAS as usize..].try_into().ok()?),
        })
    }
}

/// The sorted list at LIST_READY (EBP, EDI), if the frame reads.
pub fn at_list(mem: &dyn GuestMemory, ebp: u32, edi: u32) -> Option<UiList> {
    let frame = ListFrame::read(mem, ebp)?;
    let depth = |n: u32| mem.f32(ebp.checked_sub(n)?).ok();
    Some(UiList {
        frame: ebp,
        root: edi,
        user: frame.user,
        window: [depth(NEAR_FROM_EBP)?, depth(FAR_FROM_EBP)?],
        entries: (0..frame.count)
            .map(|ordinal| frame.entry(mem, ordinal))
            .collect::<Option<Vec<_>>>()?,
    })
}

/// A sorted list that [`at_list`] does not read: empty, it has nothing to
/// draw; any other has no entries to claim, so it is a gap, logged once by
/// name (its entries' guest draws have no device behind them).
pub fn unlisted(mem: &dyn GuestMemory, ebp: u32) {
    match ebp.checked_sub(COUNT_FROM_EBP).and_then(|at| mem.u32(at).ok()) {
        Some(0) => {}
        Some(count) if count as usize > walk::MAX_LISTED => crate::gap::hit(
            format_args!("menus: a list of more than {} entries does not read", walk::MAX_LISTED),
            Ui::OverlayMenuRefusedUnlisted,
        ),
        _ => crate::gap::hit("menus: a list does not read", Ui::OverlayMenuRefusedUnlisted),
    }
}

/// The screen quads' viewport, when it reads.
pub fn screen_rect(mem: &dyn GuestMemory) -> Option<[i16; 4]> {
    let word = |n: u32| mem.u16(SCREEN_RECT + 2 * n).ok().map(|w| w as i16);
    Some([word(0)?, word(1)?, word(2)?, word(3)?])
}

/// Read one sorted entry in the pixel order of its virtual draw.
/// `viewport` is the list's user argument, the view a bitmap widget's draw
/// places it in.
fn entry_frame(mem: &dyn GuestRead, e: &ListEntry, viewport: u32, draw: u32, fonts: &dyn UiText) -> Result<UiFrame, MenuRefusal> {
    use walk::draws;
    let mut frame = UiFrame::default();
    let widget = match draw {
        draws::TEXT | draws::BUTTON => {
            // The draw receives the caller's viewport independently of SCREEN_RECT.
            if viewport == 0 || mem.read_u32(viewport) != Some(0)
                || viewport.checked_add(4).and_then(|p| mem.read_u32(p))
                    != Some((walk::CANVAS[0] << 16) | walk::CANVAS[1]) {
                return Err(Gap::text("text_viewport").into());
            }
            if draw == draws::BUTTON {
                frame.draws.extend(list::button_art(mem, e.widget, viewport)?.map(UiDraw::Bitmap));
            }
            text::read_widget(mem, e.widget, e.depth, draw == draws::BUTTON)?
        }
        draws::LIST => {
            frame.draws.extend(list::arrows(mem, e.widget, viewport)?.into_iter().map(UiDraw::Bitmap));
            return Ok(frame);
        }
        draws::MODEL => walk::read_widget_header(mem, e.widget, e.depth, model::read(mem, e.widget, viewport)?)?,
        _ => match walk::read_widget(mem, e.widget, e.depth) {
            Ok(widget) => widget,
            Err(Unread::Bitmap) => {
                match bitmaps::read(mem, e.widget, e.depth, viewport).map_err(MenuRefusal::Bitmap)? {
                    bitmaps::Drawn::Widget(widget) => widget,
                    // A scrolling bitmap: its quads, in its draw's order.
                    bitmaps::Drawn::Quads(quads) => {
                        frame.draws.extend(quads.into_iter().map(UiDraw::Bitmap));
                        return Ok(frame);
                    }
                }
            }
            // The virtual keyboard's draw (`0x00237c04`): the highlight and
            // the pulsing bar over the typed text (`list::keyboard`).
            Err(Unread::Draw) if draw == KEYBOARD_DRAW => {
                frame.draws.extend(list::keyboard_quads(mem, e.widget, viewport, fonts)?.into_iter().map(UiDraw::Bitmap));
                return Ok(frame);
            }
            // A class whose draw the overlay does not know: a runtime
            // class's, or a vtable no reader has.
            Err(Unread::Draw) => return Err(Gap::class("draw_class").into()),
            Err(why) => return Err(why.into()),
        },
    };
    frame.draws.push(UiDraw::Screen(UiScreen {
        backdrop: None,
        widgets: vec![walk::UiWidget { bias: e.bias, ..widget }],
    }));
    Ok(frame)
}

/// List the whole entry atomically, including both art and label for buttons.
fn part(
    mem: &dyn GuestRead,
    e: &ListEntry,
    viewport: u32,
    fonts: &dyn UiText,
    bitmap: &dyn Fn(u32, &mut Overlay),
) -> Result<(Overlay, bool), MenuRefusal> {
    let draw = walk::widget_draw(mem, e.widget)?;
    let frame = entry_frame(mem, e, viewport, draw, fonts)?;
    let mut part = Overlay::new(walk::CANVAS);
    let listed = walk::draw_list(&frame, fonts, &mut part);
    if let Some(note) = listed.iter().find_map(|l| l.note.as_deref()) {
        return Err(MenuRefusal::Layout(layout_cause(note)));
    }
    if draw == walk::draws::BITMAP && !part.items.is_empty() {
        bitmap(e.widget, &mut part);
    }
    Ok((part, draw == walk::draws::MODEL))
}

/// The name of a layout note (`scene_extract::ui::Listed::note`), for the
/// gap's log line: what the overlay refused, or the font that did not lay
/// the text out.
fn layout_cause(note: &str) -> &'static str {
    match note.strip_prefix("the overlay refused it: ") {
        Some("NoTarget") => "no_target",
        Some("Clip") => "clip",
        Some("Material") => "material",
        Some("Geometry") => "geometry",
        Some(_) => "overlay",
        None if note.contains("does not lay out the text") => {
            let why = note.rsplit(": ").next().unwrap_or("");
            match scene_extract::ui::UNLAID.iter().find(|u| **u == why) {
                Some(&"no_font") => "font no_font (the engine font index is not a line of font_table.txt, or its file did not parse)",
                Some(&"font_header") => "font font_header",
                Some(&"text_unit") => "font text_unit (a code unit the line scanner does not lay out)",
                Some(&"rect") => "font rect",
                Some(&"metrics") => "font metrics",
                _ => "font",
            }
        }
        None if note.contains("widgets past") => "widgets",
        None => "layout",
    }
}

/// `list`'s claim over `mem`: its drawn entries that list exactly, in runs
/// of consecutive drawn entries, and each drawn entry the game keeps, with
/// why. An entry outside the window is not drawn and ends no run.
pub fn plan(mem: &dyn GuestRead, list: &UiList) -> (Claim, Vec<(u32, MenuRefusal)>) {
    plan_with_text(mem, list, &NoText, &|_| false, &|_, _| {})
}

fn plan_with_text(
    mem: &dyn GuestRead,
    list: &UiList,
    fonts: &dyn UiText,
    custom: &dyn Fn(u32) -> bool,
    bitmap: &dyn Fn(u32, &mut Overlay),
) -> (Claim, Vec<(u32, MenuRefusal)>) {
    let mut runs: Vec<Run> = Vec::new();
    let mut refused = Vec::new();
    let mut open = false;
    for (i, e) in list.entries.iter().enumerate() {
        if !walk::in_window(e.depth, list.window) {
            continue;
        }
        if custom(e.widget) {
            refused.push((i as u32, MenuRefusal::from(Gap::class("draw_custom"))));
            open = false;
            continue;
        }
        let (items, model) = match part(mem, e, list.user, fonts, bitmap) {
            Ok(items) => items,
            Err(MenuRefusal::Widget(Gap { draw: Unread::Shader, .. })) => {
                // A shader bitmap: the game draws it, and its quad is drawn
                // from the overlay at the shader quad (`super::hud_overlay::
                // menu_shader_quad`). It ends the run, so order holds.
                open = false;
                continue;
            }
            Err(why) => {
                refused.push((i as u32, why));
                open = false;
                continue;
            }
        };
        // Each model's nested scene can replace its geometry at this exact
        // ordinal. Place the runs before and after it independently.
        if !open || model {
            runs.push(Run {
                entries: Vec::new(),
                part: Overlay::new(walk::CANVAS),
                placed: None,
            });
        }
        open = !model;
        let run = runs.last_mut().expect("a run is open");
        if run.part.append(&items).is_err() {
            // Not drawable in one run: this entry is the game's.
            refused.push((i as u32, MenuRefusal::Unlisted));
            open = false;
            continue;
        }
        run.entries.push(i as u32);
    }
    runs.retain(|r| !r.entries.is_empty());
    let mut run_of = vec![None; list.entries.len()];
    for (n, run) in runs.iter().enumerate() {
        for &e in &run.entries {
            run_of[e as usize] = Some(n);
        }
    }
    let claim = Claim {
        frame: list.frame,
        root: list.root,
        run_of,
        guest_drew: false,
        runs,
        skipped: 0,
    };
    (claim, refused)
}

/// Opens `claim` over the claims open, first closing any at its frame or
/// inside it (a list left without its end): those that mismatched.
pub fn open(claim: Claim) -> Vec<Claim> {
    let stale = close(claim.frame);
    if !claim.runs.is_empty() {
        CLAIMS.with(|c| c.borrow_mut().push(claim));
    }
    stale
}

/// The draw of entry `ordinal` of the list whose frame is `frame`.
pub fn at_item(frame: u32, ordinal: u32) -> Item {
    CLAIMS.with(|c| {
        let mut claims = c.borrow_mut();
        let Some(claim) = claims.iter_mut().rev().find(|c| c.frame == frame) else {
            return Item::Game;
        };
        let Some(Some(run)) = claim.run_of.get(ordinal as usize).copied() else {
            claim.guest_drew = true;
            return Item::Game;
        };
        match claim.runs[run].placed {
            Some(false) => Item::Game,
            Some(true) => {
                claim.skipped += 1;
                Item::Skip
            }
            None if claim.runs[run].entries.first() == Some(&ordinal) => Item::Place(run),
            // A later entry of a run whose first was not drawn: the run is
            // not placed, and the game draws it.
            None => {
                claim.guest_drew = true;
                Item::Game
            },
        }
    })
}

/// The items of run `run` of the claim at `frame`, to place. A run is
/// placed once, at its first entry, so its planned items are moved out,
/// not copied. After a guest draw in the list the run's entries are read
/// again, as the guest's draws would read them now; `Err` names why one
/// no longer lists (no claim or run there is the planner's
/// [`MenuRefusal::Mismatched`]).
pub fn run_part(frame: u32, run: usize, mem: &dyn GuestMemory) -> Result<Overlay, MenuRefusal> {
    let pending = CLAIMS.with(|c| {
        let mut claims = c.borrow_mut();
        let claim = claims.iter_mut().rev().find(|c| c.frame == frame)?;
        let guest_drew = claim.guest_drew;
        let run = claim.runs.get_mut(run)?;
        Some(if guest_drew {
            Err(run.entries.clone())
        } else {
            Ok(std::mem::replace(&mut run.part, Overlay::new(walk::CANVAS)))
        })
    }).ok_or(MenuRefusal::Mismatched)?;
    let ordinals = match pending {
        Ok(part) => return Ok(part),
        Err(refresh) => refresh,
    };
    check_frame(mem)?;
    let list = ListFrame::read(mem, frame).ok_or(MenuRefusal::from(Unread::Unreadable))?;
    let host = super::host().ok_or(MenuRefusal::Pass)?;
    let fonts = host.ui_text(mem);
    let mut refreshed = Overlay::new(walk::CANVAS);
    for ordinal in ordinals {
        let entry = list.entry(mem, ordinal).ok_or(MenuRefusal::from(Unread::Unreadable))?;
        if host.ui_custom_widget(mem, entry.widget) {
            return Err(Gap::class("draw_custom").into());
        }
        // Its tokens read the players: the sim's (`crate::sim_view`).
        let items = crate::sim_view::with_sim_owned(mem, |mem| {
            part(&Ro(mem), &entry, list.user, fonts.as_deref().unwrap_or(&NoText), &|widget, part| {
                host.ui_bitmap(mem, widget, part)
            })
        });
        // An entry that no longer lists is a gap of its own: it draws as
        // nothing, and the run's other entries still draw.
        match items {
            Ok((items, _)) => {
                if refreshed.append(&items).is_err() {
                    MenuRefusal::Unlisted.gap();
                }
            }
            Err(why) => why.gap(),
        }
    }
    Ok(refreshed)
}

/// Entry `ordinal` of the list at `frame` was left out: the guest state
/// its draw writes, written in its place (a text or button's reveal
/// cursor and lobby token state, `text::left_out`; a button's or list's screen id no screen tag
/// has, which the screen lookup notes at `list::MISSED_SCREEN`). Other
/// draws write none.
pub fn left_out(mem: &mut dyn GuestMemory, frame: u32, ordinal: u32) {
    use walk::draws;
    let Some(widget) = ListFrame::read(&*mem, frame).and_then(|l| l.entry(&*mem, ordinal)).map(|e| e.widget) else {
        return;
    };
    let draw = walk::widget_draw(&Ro(&*mem), widget);
    if let Ok(d @ (draws::BUTTON | draws::LIST)) = draw
        && let Some(id) = list::missed_screen(&Ro(&*mem), widget, d == draws::BUTTON)
        && mem.write(list::MISSED_SCREEN, &id.to_le_bytes()).is_err()
    {
        crate::gap::once("menus: the missed screen id does not write");
    }
    match draw {
        Ok(draws::TEXT) => text::left_out(mem, widget, false),
        Ok(draws::BUTTON) => text::left_out(mem, widget, true),
        // The keyboard screen's draw copies the typed buffer into its field first.
        Ok(KEYBOARD_DRAW) => text::keyboard_left_out(mem, widget),
        _ => {}
    }
}

/// Records whether run `run` of the claim at `frame` was placed; when it
/// was, its first entry is left out (counted as skipped).
pub fn placed(frame: u32, run: usize, placed: bool) {
    CLAIMS.with(|c| {
        let mut claims = c.borrow_mut();
        let Some(claim) = claims.iter_mut().rev().find(|c| c.frame == frame) else {
            return;
        };
        if let Some(r) = claim.runs.get_mut(run) {
            r.placed = Some(placed);
            claim.guest_drew |= !placed;
            if placed {
                claim.skipped += 1;
            }
        }
    });
}

/// Closes the claim at `frame` and every one opened after it: those whose
/// skipped draws are not their claimed ones (the caller panics on any).
pub fn close(frame: u32) -> Vec<Claim> {
    let closed: Vec<Claim> = CLAIMS.with(|c| {
        let mut claims = c.borrow_mut();
        match claims.iter().position(|c| c.frame == frame) {
            Some(at) => claims.drain(at..).collect(),
            None => Vec::new(),
        }
    });
    let mismatched: Vec<Claim> = closed
        .into_iter()
        .filter(|c| c.skipped != c.claimed())
        .collect();
    mismatched
}

/// Forgets the open claims (a snapshot load, a new map).
pub fn forget() {
    CLAIMS.with(|c| c.borrow_mut().clear());
}

/// Check the screen before reading its sorted entries.
pub(super) fn check_frame(mem: &dyn GuestMemory) -> Result<(), MenuRefusal> {
    if screen_rect(mem) != Some(FULL_SCREEN) {
        return Err(MenuRefusal::Frame);
    }
    Ok(())
}

/// Claim the list at LIST_READY. A drawn widget the overlay does not
/// draw is a gap ([`MenuRefusal::gap`]): logged once by name, counted, its
/// guest draw left out and nothing drawn in its place. A custom widget
/// (`Host::ui_custom_widget`) is the host's: it draws at its item call
/// (`Host::replace_widget`), outside every run. With no fonts to lay text
/// out from, every entry of the list is such a gap.
pub(super) fn claim_list(mem: &dyn GuestMemory, list: &UiList, host: &dyn super::Host) -> Claim {
    let Some(fonts) = host.ui_text(mem) else {
        crate::gap::hit("menus: the disc's fonts do not read", Ui::OverlayMenuRefusedText);
        return claim_nothing(list);
    };
    let custom = |widget| host.ui_custom_widget(mem, widget);
    // The tokens read the players: the sim's (`crate::sim_view`).
    let bitmap = |widget, part: &mut Overlay| host.ui_bitmap(mem, widget, part);
    let (mut claim, refused) = crate::sim_view::with_sim_owned(mem, |mem| {
        plan_with_text(&Ro(mem), list, &*fonts, &custom, &bitmap)
    });
    for (i, why) in refused.into_iter().filter(|(_, why)| !host_draws(*why)) {
        why.gap();
        claim.leave_out(i);
    }
    claim
}

/// A claim over every drawn entry of `list` with nothing to draw: the
/// list as a gap, its guest draws left out (a viewport that is not the
/// full screen, a pass the host did not place, fonts that do not read).
pub(super) fn claim_nothing(list: &UiList) -> Claim {
    let mut claim = Claim {
        frame: list.frame,
        root: list.root,
        run_of: vec![None; list.entries.len()],
        guest_drew: false,
        runs: Vec::new(),
        skipped: 0,
    };
    let drawn: Vec<u32> = list
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| walk::in_window(e.depth, list.window))
        .map(|(i, _)| i as u32)
        .collect();
    for &i in &drawn {
        claim.run_of[i as usize] = Some(0);
    }
    if !drawn.is_empty() {
        claim.runs.push(Run { entries: drawn, part: empty_part(), placed: None });
    }
    claim
}

/// Whether a refused entry is drawn by the host at its item call: a
/// custom widget's.
fn host_draws(why: MenuRefusal) -> bool {
    why == MenuRefusal::from(Gap::class("draw_custom"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use scene_extract::testing::Mem;
    use scene_extract::ui::draws;

    const NONE_VTABLE: u32 = 0x5000;
    const TEXT_VTABLE: u32 = 0x5100;

    /// Five widgets: containers, but the third is text.
    fn widgets() -> Mem {
        let mut m = Mem::default();
        m.w(NONE_VTABLE + 0x10, draws::NONE);
        m.w(TEXT_VTABLE + 0x10, draws::TEXT);
        for n in 0..5u32 {
            let w = 0x1000 + 0x100 * n;
            m.w(w, if n == 2 { TEXT_VTABLE } else { NONE_VTABLE });
            m.w(w + 4, 10);
            m.w(w + 0x20, 0);
            m.w(w + 0x24, 0);
            m.f(w + 0x58, 0.0);
            m.f(w + 0x5c, 0.0);
            m.f(w + 0x64, 1.0);
            m.w(w + 0x68, 0);
        }
        m
    }

    fn list(frame: u32, depths: [f32; 5]) -> UiList {
        UiList {
            frame,
            root: 0x1000,
            user: 0,
            window: [-1.0, 1.0],
            entries: depths
                .iter()
                .enumerate()
                .map(|(n, &depth)| ListEntry {
                    widget: 0x1000 + 0x100 * n as u32,
                    depth,
                    bias: 0,
                })
                .collect(),
        }
    }

    #[test]
    fn a_model_widget_owns_its_ordinal_even_if_its_selector_is_idle() {
        let mut mem = widgets();
        mem.w(TEXT_VTABLE + 0x10, draws::MODEL);
        mem.w(0x0054_d598, 0);
        let (claim, refused) = plan(&mem, &list(0x8000, [0.0; 5]));
        assert!(refused.is_empty(), "{refused:?}");
        let entries: Vec<_> = claim.runs.iter().map(|r| r.entries.as_slice()).collect();
        assert_eq!(entries, vec![&[0, 1][..], &[2][..], &[3, 4][..]]);
    }

    /// The sorted list reads as the guest left it: the count, the window,
    /// each entry's widget, depth and bias. An empty or overfull list
    /// does not.
    #[test]
    fn a_list_the_overlay_cannot_read_is_empty_or_named() {
        let mut m = FakeGuest::new();
        m.put_u32(0x8000 - COUNT_FROM_EBP, 0);
        unlisted(&m, 0x8000);
    }

    /// A list too long to list is a gap: logged once by name, counted, and
    /// the game goes on.
    #[test]
    fn a_list_too_long_to_list_is_a_gap_not_a_stop() {
        let mut m = FakeGuest::new();
        m.put_u32(0x8000 - COUNT_FROM_EBP, walk::MAX_LISTED as u32 + 1);
        unlisted(&m, 0x8000);
        assert!(!crate::gap::once(format_args!("menus: a list of more than {} entries does not read", walk::MAX_LISTED)));
    }

    #[test]
    fn the_sorted_list_reads_from_the_frame() {
        let mut mem = FakeGuest::new();
        let (ebp, root) = (0x9000, 0x1000);
        let first = ebp - LIST_FROM_EBP;
        mem.put_u32(ebp - COUNT_FROM_EBP, 2)
            .put_f32(ebp - NEAR_FROM_EBP, -0.5)
            .put_f32(ebp - FAR_FROM_EBP, 2.0)
            .put_u32(ebp + USER_FROM_EBP, 1)
            .put_u32(first, 0x1100)
            .put_f32(first + 4, 0.25)
            .put_u16(first + 8, 0xfffd)
            .put_u32(first + 12, 0x1200)
            .put_f32(first + 16, 3.0)
            .put_u16(first + 20, 4);
        let list = at_list(&mem, ebp, root).unwrap();
        assert_eq!(
            list,
            UiList {
                frame: ebp,
                root,
                user: 1,
                window: [-0.5, 2.0],
                entries: vec![
                    ListEntry {
                        widget: 0x1100,
                        depth: 0.25,
                        bias: -3
                    },
                    ListEntry {
                        widget: 0x1200,
                        depth: 3.0,
                        bias: 4
                    },
                ],
            }
        );
        mem.put_u32(ebp - COUNT_FROM_EBP, 0);
        assert_eq!(at_list(&mem, ebp, root), None);
        mem.put_u32(ebp - COUNT_FROM_EBP, 257);
        assert_eq!(at_list(&mem, ebp, root), None);
    }

    /// The crash this guards: a run with no renderer (`h2 run`) has no
    /// host, so the main menu's lists were not claimed and each widget's
    /// guest draw ran; a bitmap widget's reached the D3D screen quad
    /// `0x00052040` and `D3D_MakeRequestedSpace`. With no host every
    /// drawn entry is left out, and the claim closes clean.
    #[test]
    fn with_no_host_every_drawn_entry_of_a_list_is_left_out() {
        forget();
        assert!(super::super::host().is_none(), "no unit test sets a host");
        let mut mem = FakeGuest::new();
        let (ebp, root) = (0x9000, 0x1000);
        let first = ebp - LIST_FROM_EBP;
        mem.put_u32(ebp - COUNT_FROM_EBP, 2)
            .put_f32(ebp - NEAR_FROM_EBP, -1.0)
            .put_f32(ebp - FAR_FROM_EBP, 1.0)
            .put_u32(ebp + USER_FROM_EBP, 1)
            .put_u32(first, 0x1100)
            .put_f32(first + 4, 0.0)
            .put_u32(first + ENTRY_BYTES, 0x1200)
            .put_f32(first + ENTRY_BYTES + 4, 0.5);
        super::super::menu_list(&mut mem, ebp, root);
        assert_eq!(at_item(ebp, 0), Item::Place(0));
        assert_eq!(run_part(ebp, 0, &mem).map(|p| p.items.len()), Ok(0), "nothing to draw");
        placed(ebp, 0, true);
        assert_eq!(at_item(ebp, 1), Item::Skip, "never the game's draw");
        assert!(close(ebp).is_empty(), "both claimed, both left out");
        forget();
    }

    #[test]
    fn a_run_can_refresh_its_entries_without_reading_other_ordinals() {
        let mut mem = FakeGuest::new();
        let second = 0x8000;
        let ebp = second - ENTRY_BYTES + LIST_FROM_EBP;
        mem.put_u32(ebp - COUNT_FROM_EBP, 2)
            .put_u32(ebp + USER_FROM_EBP, 1)
            .put_u32(second, 0x1200)
            .put_f32(second + ENTRY_DEPTH, 0.25)
            .put_u16(second + ENTRY_BIAS, 4);
        let frame = ListFrame::read(&mem, ebp).unwrap();
        assert_eq!(frame.entry(&mem, 0), None);
        assert_eq!(
            frame.entry(&mem, 1),
            Some(ListEntry { widget: 0x1200, depth: 0.25, bias: 4 }),
        );
        assert_eq!(frame.entry(&mem, 2), None);
    }

    /// Runs are the drawn entries that list, consecutive among the drawn:
    /// an entry outside the window does not end one, a refused one does.
    #[test]
    fn a_refused_widget_splits_the_runs_and_an_undrawn_one_does_not() {
        let mem = widgets();
        // Entry 1 is past the far depth; entry 2 is text.
        let (claim, refused) = plan(&mem, &list(0x8000, [0.0, 5.0, 0.0, 0.0, 0.0]));
        assert_eq!(refused, [(2, MenuRefusal::from(Gap::text("text_viewport")))]);
        let runs: Vec<_> = claim.runs.iter().map(|r| r.entries.clone()).collect();
        assert_eq!(runs, [vec![0], vec![3, 4]]);
        assert_eq!(claim.run_of, [Some(0), None, None, Some(1), Some(1)]);
        assert_eq!(claim.claimed(), 3);
        assert!(
            claim.runs.iter().all(|r| r.part.is_empty()),
            "containers draw nothing"
        );
        let (none, _) = plan(&mem, &list(0x8000, [5.0, 5.0, 0.0, 5.0, 5.0]));
        assert!(none.runs.is_empty(), "only the text is drawn");
    }

    /// A widget gap is logged under the draw and its own name, once.
    #[test]
    fn a_widget_gap_is_logged_under_its_own_name() {
        MenuRefusal::from(Gap::text("text_tab_overrun")).gap();
        assert!(!crate::gap::once("menus: Text text_tab_overrun"));
    }

    /// A refused entry is left out as a run of its own and draws nothing;
    /// the list as a whole can be left out the same way.
    #[test]
    fn a_gap_entry_is_a_run_of_nothing() {
        let (mut claim, _) = plan(&widgets(), &list(0x8000, [5.0, 5.0, 0.0, 5.0, 5.0]));
        let before = claim.runs.len();
        claim.leave_out(1);
        assert_eq!(claim.runs.len(), before + 1);
        assert_eq!(claim.run_of[1], Some(before));
        assert!(claim.runs[before].part.is_empty());
        let all = claim_nothing(&list(0x8000, [0.0; 5]));
        assert_eq!(all.runs.len(), 1);
        assert_eq!(all.runs[0].entries, [0, 1, 2, 3, 4]);
        assert!(all.runs[0].part.is_empty());
    }

    #[test]
    fn a_custom_picture_splits_the_run_even_when_its_guest_draw_has_no_pixels() {
        let mut mem = widgets();
        mem.w(0x1200, NONE_VTABLE);
        let (claim, refused) = plan_with_text(&mem, &list(0x8000, [0.0; 5]), &NoText, &|w| w == 0x1200, &|_, _| {});
        assert_eq!(refused, [(2, MenuRefusal::from(Gap::class("draw_custom")))]);
        assert_eq!(claim.run_of, [Some(0), Some(0), None, Some(1), Some(1)]);
        assert!(refused.iter().all(|(_, why)| host_draws(*why)), "the custom picture is the host's, not a gap");
    }

    #[test]
    fn a_layout_note_names_its_cause_and_counts_as_unlisted() {
        assert_eq!(layout_cause("the overlay refused it: Clip"), "clip");
        assert_eq!(layout_cause("the overlay refused it: Geometry"), "geometry");
        assert_eq!(layout_cause("font 3 does not lay out the text"), "font");
        assert!(layout_cause("font 3 does not lay out the text: text_unit").starts_with("font text_unit"));
        assert_eq!(layout_cause("9 widgets past the 256 the guest collects"), "widgets");
        assert!(matches!(MenuRefusal::Layout("clip").counter(), Ui::OverlayMenuRefusedUnlisted));
        assert!(!host_draws(MenuRefusal::Layout("clip")));
    }

    #[test]
    fn only_a_custom_widget_is_drawn_by_the_host() {
        assert!(host_draws(MenuRefusal::from(Gap::class("draw_custom"))));
        assert!(!host_draws(MenuRefusal::from(Gap::class("draw_class"))));
        assert!(!host_draws(MenuRefusal::Unlisted));
    }

    /// A run's items move to its pass at its first draw: the claim keeps
    /// no copy, and the run is still claimed.
    #[test]
    fn a_runs_items_move_out_of_its_claim_once() {
        use bitmaps::tests::{VIEW, WIDGET, bitmap_widget};
        forget();
        let mut mem = Mem::default();
        bitmap_widget(&mut mem);
        let list = UiList {
            frame: 0x8100,
            root: WIDGET,
            user: VIEW,
            window: [-1.0, 1.0],
            entries: vec![ListEntry { widget: WIDGET, depth: 0.0, bias: 0 }],
        };
        let (claim, _) = plan(&mem, &list);
        let planned = claim.runs[0].part.clone();
        open(claim);
        assert_eq!(at_item(0x8100, 0), Item::Place(0));
        let guest = FakeGuest::new();
        assert_eq!(run_part(0x8100, 0, &guest), Ok(planned));
        let left = CLAIMS.with(|c| c.borrow().last().map(|c| (c.runs[0].part.items.len(), c.claimed())));
        assert_eq!(left, Some((0, 1)), "moved, and still claimed");
        assert_eq!(run_part(0x8100, 1, &guest), Err(MenuRefusal::Mismatched), "no such run");
        placed(0x8100, 0, true);
        assert!(close(0x8100).is_empty());
        forget();
    }

    /// Each run is placed at its first draw and its entries are left out;
    /// the claim closes clean when every claimed draw was left out.
    #[test]
    fn a_claim_places_each_run_once_and_checks_the_count() {
        forget();
        let (claim, _) = plan(&widgets(), &list(0x8000, [0.0, 5.0, 0.0, 0.0, 0.0]));
        assert!(open(claim).is_empty());
        assert_eq!(at_item(0x8000, 0), Item::Place(0));
        placed(0x8000, 0, true);
        assert_eq!(at_item(0x8000, 2), Item::Game, "the text widget");
        assert_eq!(at_item(0x8000, 3), Item::Place(1));
        placed(0x8000, 1, true);
        assert_eq!(at_item(0x8000, 4), Item::Skip);
        assert_eq!(at_item(0x7000, 4), Item::Game, "another list");
        assert!(close(0x8000).is_empty(), "three claimed, three left out");
        assert_eq!(at_item(0x8000, 0), Item::Game, "closed");
        forget();
    }

    /// A claimed draw that never comes is a mismatch, returned by `close`.
    #[test]
    fn a_missing_draw_is_a_mismatch() {
        forget();
        let (claim, _) = plan(&widgets(), &list(0x8000, [0.0, 5.0, 0.0, 0.0, 0.0]));
        open(claim);
        assert_eq!(at_item(0x8000, 0), Item::Place(0));
        placed(0x8000, 0, true);
        assert_eq!(at_item(0x8000, 3), Item::Place(1));
        placed(0x8000, 1, true);
        // Entry 4 is never drawn.
        let mismatched = close(0x8000);
        assert_eq!(mismatched.len(), 1);
        assert_eq!((mismatched[0].skipped, mismatched[0].claimed()), (2, 3));
        forget();
    }

    /// A bitmap widget lists as the quad its draw makes, in a run of its
    /// own; a scrolling one as its quads, one draw left out.
    #[test]
    fn a_bitmap_widget_is_claimed_with_its_quad() {
        use bitmaps::tests::{DATUM, DEF, VIEW, WIDGET, bitmap_widget};
        let mut mem = Mem::default();
        bitmap_widget(&mut mem);
        let list = UiList {
            frame: 0x8000,
            root: WIDGET,
            user: VIEW,
            window: [-1.0, 1.0],
            entries: vec![ListEntry {
                widget: WIDGET,
                depth: 0.0,
                bias: 0,
            }],
        };
        let (claim, refused) = plan(&mem, &list);
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(claim.claimed(), 1);
        let part = &claim.runs[0].part;
        assert_eq!(part.items.len(), 1);
        assert_eq!(
            part.items[0].material.texture,
            frame_scene::OverlayTexture::Bitmap {
                tag: DATUM,
                image: 1
            }
        );
        let (hidden, refused) = plan_with_text(&mem, &list, &NoText, &|_| false, &|widget, part| {
            assert_eq!(widget, WIDGET);
            part.items.clear();
        });
        assert!(refused.is_empty());
        assert_eq!(hidden.claimed(), 1);
        assert!(hidden.runs[0].part.items.is_empty());
        mem.w(DEF + 0x14, 0.5f32.to_bits());
        mem.w(WIDGET + 0x7c, 0.25f32.to_bits());
        mem.w(WIDGET + 0x80, 0.5f32.to_bits());
        let (claim, refused) = plan(&mem, &list);
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(claim.claimed(), 1, "one draw, whatever its quads");
        let part = &claim.runs[0].part;
        assert_eq!(part.items.len(), 4);
        assert!(part.items.iter().all(|i| i.material.texture
            == frame_scene::OverlayTexture::Bitmap { tag: DATUM, image: 1 }));
    }

    /// A meter is claimed as its one rectangle, in a run of its own.
    #[test]
    fn a_meter_is_claimed_with_its_rectangle() {
        use bitmaps::tests::{DATUM, VIEW, WIDGET, meter_widget};
        let mut mem = Mem::default();
        meter_widget(&mut mem);
        let list = UiList {
            frame: 0x8000,
            root: WIDGET,
            user: VIEW,
            window: [-1.0, 1.0],
            entries: vec![ListEntry {
                widget: WIDGET,
                depth: 0.0,
                bias: 0,
            }],
        };
        let (claim, refused) = plan(&mem, &list);
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(claim.claimed(), 1);
        let part = &claim.runs[0].part;
        assert_eq!(part.items.len(), 1);
        assert_eq!(
            part.items[0].material.texture,
            frame_scene::OverlayTexture::Bitmap {
                tag: DATUM,
                image: bitmaps::METER_IMAGE
            }
        );
    }

    /// A shader bitmap is the game's at the list, drawn from the overlay at
    /// its quad: it ends a run and is not refused.
    #[test]
    fn a_shader_bitmap_ends_a_run_and_is_not_refused() {
        const SHADER_VTABLE: u32 = 0x5300;
        let mut mem = widgets();
        mem.w(SHADER_VTABLE + 0x10, draws::SHADER_BITMAP);
        mem.w(0x1200, SHADER_VTABLE);
        let (claim, refused) = plan(&mem, &list(0x8000, [0.0; 5]));
        assert!(refused.is_empty(), "{refused:?}");
        let runs: Vec<_> = claim.runs.iter().map(|r| r.entries.clone()).collect();
        assert_eq!(runs, [vec![0, 1], vec![3, 4]]);
        assert_eq!(claim.run_of[2], None, "the game draws it");
    }

    /// A list drawn inside another's draw has its own frame; its end
    /// closes it and leaves the outer one open.
    #[test]
    fn nested_lists_close_inside_out() {
        forget();
        let mem = widgets();
        let (outer, _) = plan(&mem, &list(0x8000, [0.0; 5]));
        let (inner, _) = plan(&mem, &list(0x7000, [0.0; 5]));
        open(outer);
        open(inner);
        let mut seen = Vec::new();
        for n in 0..5 {
            let item = at_item(0x7000, n);
            if let Item::Place(run) = item {
                placed(0x7000, run, true);
            }
            seen.push(item);
        }
        use Item::*;
        assert_eq!(seen, [Place(0), Skip, Game, Place(1), Skip]);
        assert!(close(0x7000).is_empty());
        assert_eq!(at_item(0x8000, 0), Place(0), "the outer list stays open");
        assert_eq!(close(0x8000).len(), 1, "its draws never came");
        forget();
    }
}
