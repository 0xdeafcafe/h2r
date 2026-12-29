//! The hooks and the picker screen of [`crate::campaigns`]
//! (docs/games/h1-runtime/campaign-picker.md "What we do").
//!
//! - [`Campaigns`], a feature on the plan: the lists ([`campaigns::extend`])
//!   before each of their readers we hook runs; the campaign the level
//!   select shows; the campaign of the level started; our campaigns'
//!   progress kept apart from the profile's.
//! - The game picker uses our list class ([`crate::list_class`]).
//!   Campaign opens the current profile's saves, New Campaign and Co-op.
//!   A new game goes straight from title selection to the mission list.
//!
//! [`prepare`] runs before the layouts install (which serve the picker's
//! strings and register its class) and [`install`] after.

pub(crate) mod home;
pub mod mission;
mod missions;
pub mod options;
pub(crate) mod rally;
pub(crate) mod rally_screen;
mod stats;
pub use home::{Home, confirm_coop, home_class};
mod inspect;
pub use inspect::inspect;
pub use options::options_capacity;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use guest_layout::points::{
    CAMPAIGN_LEVEL_LIST, CAMPAIGN_LEVEL_LOOKUP, CAMPAIGN_START, LAST_LEVEL_SET, LEVEL_SELECT_NEW,
    NEXT_LEVEL, PROGRESS_RAISE, SCREEN_REQUEST,
};
use hooks::{BuildError, Builder, Call, Flow, Manifest};
use runtime::guest::Permissions;

use crate::campaign_cards::picker as picker_art;
use crate::campaigns::{
    self, LEVEL_ARRAY, Picker, RETAIL_CAMPAIGN, Region, SELECTED_CAMPAIGN, State,
};
use crate::layout_glue::Gm;
use crate::list_class::{ListClass, LiveText, Rows};
use crate::ui::{Chosen, GuestArg};
use crate::ui_kit::links::Link;

pub const GUEST_CALLS: &[u32] = &[
    CAMPAIGN_LEVEL_LIST.base,
    home::CREATE_PROFILE,
    guest_layout::points::LEVEL_SELECT_CHOSEN.base,
    guest_layout::points::OPEN_SCREEN.base,
];

/// The picker's screen id.
pub const SCREEN: &str = "campaigns";
/// The main menu's Campaign, and Select Level's levels.
pub const CAMPAIGN_LINK: Link = Link::new("game:6", "campaign");
pub const LEVEL_LINK: Link = Link::new("game:11", "level");
/// The main menu's level-select loader (flag 0; the lobby's is
/// `0x2b136d`).
pub const LEVEL_SELECT_LOADER: u32 = 0x002b_130a;
/// Main menu row zero calls 0x230888. Its normal branch requests
/// Campaign Options on window 3 before consulting the profile.
pub const OPTIONS_LOADER: u32 = 0x0023_0616;
pub const MAIN_MENU_REQUEST_RET: u32 = 0x0023_08d1;
/// OPEN_SCREEN returns here after building its loader request.
const OPEN_SCREEN_REQUEST_RET: u32 = 0x0014_9f3f;
/// Our strings: the title, then one label a row.
pub const ID_BASE: u32 = crate::ui_kit::ids::family("campaign picker").base;
pub const TITLE_ID: u32 = ID_BASE;
const TITLE: &str = "New Campaign";
/// The most campaigns the picker lists (Halo 2 and 63 more).
pub const MAX_ROWS: usize = 64;
/// Each row's detail text ([`crate::campaign_info`]), the description
/// pane's, rewritten in place while the picker is up.
pub const INFO_IDS: crate::ui_kit::ids::Family = crate::ui_kit::ids::family("campaign picker info");
/// The room each detail text has in guest memory, its NUL included: its
/// placeholder's length at install.
pub const INFO_ROOM: usize = 384;

/// The picker's layout: the level select's (`skulls_menu::LIST_LAYOUT`,
/// its list on the left), its bracket, its picture box with the focused
/// game's artwork, and its description text under it
/// with the campaign's detail. The level select's own picture bitmap
/// (screen 11, pane 0, bitmap 0, `[177 39 -30 259]`, 220 by 207, its
/// animation 13), copied and pointed at the campaign's picture
/// (`Rows::picture`): the picture keeps the frame the level pictures carry
/// in their pixels (`campaign_cards::framed`).
pub const PICTURE: crate::list_class::PictureSpec = crate::list_class::PictureSpec {
    screen_id: crate::skulls_menu::LEVEL_SELECT_SCREEN_ID as u32,
    pane: 0,
    bitmap: 0,
    image: 0,
    at: [
        crate::skulls_menu::PICTURE_BOX[1],
        crate::skulls_menu::PICTURE_BOX[0],
    ],
    animation: crate::skulls_menu::PICTURE_ANIMATION,
};
/// [`PICTURE`]'s size (the level pictures').
pub const PICTURE_SIZE: [u16; 2] = picker_art::SIZE;

static PREPARED: OnceLock<Arc<State>> = OnceLock::new();
static STORE: OnceLock<Arc<settings::Store>> = OnceLock::new();
static STRINGS: OnceLock<Vec<(u32, &'static str)>> = OnceLock::new();

/// Prepare the Halo 2 row and any imported campaigns for [`strings`] and
/// [`class`]. `store` supplies the local profiles' collected skulls.
pub fn prepare(state: State, store: Option<Arc<settings::Store>>) -> Arc<State> {
    let state = Arc::new(state);
    let picker = Picker::new(&state.built);
    let mut strings: Vec<(u32, &'static str)> = vec![(TITLE_ID, TITLE)];
    strings.extend(options::STRINGS);
    // Once a boot: the labels live as long as the game.
    let placeholder: &'static str = Box::leak(" ".repeat(INFO_ROOM - 1).into_boxed_str());
    home::strings(&mut strings, &picker, placeholder);
    rally_screen::strings(&mut strings, " ");
    let refused = state.selection.refused.iter().map(|r| &r.name);
    let names = picker.rows.iter().map(|(_, name)| name).chain(refused);
    for (i, name) in names.enumerate().take(MAX_ROWS) {
        strings.push((
            ID_BASE + 1 + i as u32,
            Box::leak(name.clone().into_boxed_str()),
        ));
        if (i as u32) < INFO_IDS.len {
            strings.push((INFO_IDS.id(i as u32), placeholder));
        }
    }
    let _ = STRINGS.set(strings);
    let _ = PREPARED.set(Arc::clone(&state));
    if let Some(store) = store {
        let _ = STORE.set(store);
    }
    state
}

/// The key of the installed campaign map id `map_id` belongs to (`halo1`),
/// once [`prepare`]d; `None` for Halo 2's own levels.
pub fn campaign_key_of(map_id: u32) -> Option<String> {
    PREPARED.get()?.key_of(map_id).map(str::to_owned)
}

/// What the campaign sets for the level with map id `map_id`, once
/// [`prepare`]d; `None` when it sets nothing.
pub fn setup_of(map_id: u32) -> Option<content::campaign_list::Setup> {
    PREPARED.get()?.setup_of(map_id).cloned()
}

/// The picker's strings, once [`prepare`]d.
pub fn strings() -> Vec<(u32, &'static str)> {
    STRINGS.get().cloned().unwrap_or_default()
}

// The level-select tag does not always have a usable locale list. Keep
// the installed labels available to the widget's literal text path too.
fn fixed_text(id: u32) -> Option<String> {
    STRINGS
        .get()?
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, text)| (*text).to_owned())
        .or_else(|| crate::skulls_menu::page_text(id))
}

/// The picker's class, once [`prepare`]d.
pub fn class() -> Option<ListClass> {
    let state = PREPARED.get()?;
    Some(picker_class(Arc::new(PickerRows::new(
        Arc::clone(state),
        STORE.get().cloned(),
    ))))
}

/// The picker's class over `rows`: the level select's list, bracket,
/// picture and description ([`PICTURE`]).
pub fn picker_class(rows: Arc<PickerRows>) -> ListClass {
    crate::skulls_menu::level_select_list(
        ListClass::with_rows("campaigns-screen", SCREEN, rows),
        stats::LIST,
    )
    .description(crate::skulls_menu::DESCRIPTION_TEXT)
    .picture(PICTURE)
    .panel(stats::panel(SCREEN))
    .footer(crate::skulls_menu::REVIEW_FOOTER_ID)
}

/// The picker's rows.
pub struct PickerRows {
    pub picker: Picker,
    pub state: Arc<State>,
    /// The local profiles' skull collection, when available.
    pub store: Option<Arc<settings::Store>>,
    /// The detail text each row's string holds now, so only a change is
    /// written.
    written: std::sync::Mutex<Vec<String>>,
}

impl PickerRows {
    pub fn new(state: Arc<State>, store: Option<Arc<settings::Store>>) -> Self {
        PickerRows {
            picker: Picker::new(&state.built),
            state,
            store,
            written: Default::default(),
        }
    }
    /// The campaign row `row` shows but does not start: they follow the
    /// ones it does.
    fn refused(&self, row: i16) -> Option<&campaigns::Refused> {
        let row = usize::try_from(row).ok()?.checked_sub(self.picker.rows.len())?;
        self.state.selection.refused.get(row)
    }
    /// Each row's detail text, in order.
    fn captions(&self) -> Vec<String> {
        let refused = self.state.selection.refused.iter().map(refusal);
        self.infos().iter().map(stats::caption).chain(refused).collect()
    }
    /// Each row's detail, for the profiles seen as the picker opened.
    pub fn infos(&self) -> Vec<crate::campaign_info::Info> {
        let seen = self.state.selection.seen();
        crate::campaign_info::infos_with_data(
            &self.state.built,
            &self.picker.rows,
            &self.state.progress,
            &seen.profiles,
            Some(&self.state.retail_info()),
            self.store.as_deref(),
        )
    }
}

/// A refused campaign's detail: why, in the room the caption has.
fn refusal(r: &campaigns::Refused) -> String {
    use crate::ui_kit::text_fit;
    // The game skips a bare line feed here and wraps the words itself.
    text_fit::paragraph(&format!("Cannot be played: {}.", r.why), text_fit::SUMMARY, 5).replace('\n', " ")
}

/// The bitmap datum selected for this campaign's row.
fn card_picture(state: &State, id: u32) -> Option<u32> {
    let halo1 = state.key_of_campaign(id) == Some(campaigns::HALO1_KEY);
    let tile = if halo1 {
        Some(picker_art::CE)
    } else if id == RETAIL_CAMPAIGN {
        Some(picker_art::TWO)
    } else {
        None
    };
    if let Some(tile) = tile {
        let cards = state.cards.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&datum) = cards.get(tile) {
            return Some(datum);
        }
    }
    // Halo 1's level list may carry a generic retail level for an
    // unillustrated mission. The picker keeps its artwork area empty.
    if halo1 {
        return None;
    }
    state.selection.seen().pictures.get(&id).copied()
}

/// `text` as the string table serves it (NUL-terminated UTF-8), cut at a
/// character boundary to [`INFO_ROOM`].
pub fn served(text: &str) -> Vec<u8> {
    let mut cut = text.len().min(INFO_ROOM - 1);
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut b = text.as_bytes()[..cut].to_vec();
    b.push(0);
    b
}

impl Rows for PickerRows {
    fn title_text(&self) -> Option<String> {
        self.text(self.title())
    }

    fn text(&self, id: u32) -> Option<String> {
        if INFO_IDS.owns(id) {
            let row = (id - INFO_IDS.base) as usize;
            return self
                .written
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(row)
                .cloned();
        }
        fixed_text(id)
    }

    fn content_spec(&self) -> Option<crate::ui_kit::spec::ScreenSpec> {
        Some(crate::ui_kit::spec::Describe::spec(self))
    }

    fn title(&self) -> u32 {
        if confirm_coop() { home::COOP } else { TITLE_ID }
    }
    fn count(&self) -> usize {
        (self.picker.rows.len() + self.state.selection.refused.len()).min(MAX_ROWS)
    }
    fn texts(&self, row: i16) -> Vec<(u32, u32)> {
        match usize::try_from(row) {
            Ok(r) if r < self.count() => vec![(0, ID_BASE + 1 + r as u32)],
            _ => Vec::new(),
        }
    }
    fn description(&self, row: i16) -> Option<u32> {
        let r = u32::try_from(row).ok()?;
        (r < INFO_IDS.len && (r as usize) < self.count()).then(|| INFO_IDS.id(r))
    }
    fn picture(&self, row: i16) -> Option<u32> {
        if self.refused(row).is_some() {
            return Some(u32::MAX);
        }
        let id = self.picker.campaign(row)?;
        // A valid row with no art clears the previous row's picture.
        Some(card_picture(&self.state, id).unwrap_or(u32::MAX))
    }
    fn focused_panel(&self, row: i16) -> Option<Vec<String>> {
        if self.refused(row).is_some() {
            return Some(stats::refused());
        }
        self.infos()
            .get(usize::try_from(row).ok()?)
            .map(stats::campaign)
    }
    fn live_text(&self) -> LiveText {
        let texts = self.captions();
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        let mut live = LiveText::default();
        for (row, text) in texts.iter().enumerate().take(INFO_IDS.len as usize) {
            if written.get(row) == Some(text) {
                continue;
            }
            let Some(at) = crate::layout_glue::string_address(INFO_IDS.id(row as u32)) else {
                continue;
            };
            live.writes.push((at, served(text)));
            live.redraw = true;
        }
        *written = texts;
        live
    }
    fn press(&self, row: i16) -> Chosen {
        if let Some(r) = self.refused(row) {
            return Chosen::Stepped(format!("campaigns: {} cannot be played: {}", r.name, r.why));
        }
        let Some(id) = self.picker.campaign(row) else {
            return Chosen::Nothing;
        };
        options::cancel_resume(&self.state);
        let loader = if confirm_coop() {
            OPTIONS_LOADER
        } else {
            LEVEL_SELECT_LOADER
        };
        select(&self.state, id, &self.picker.rows[row as usize].1, loader)
    }
}

fn select(state: &State, id: u32, name: &str, loader: u32) -> Chosen {
    state.selection.set(id);
    *state
        .selection
        .pick
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(campaigns::Pick {
        campaign: id,
        request: None,
    });
    Chosen::Retail {
        line: format!("campaigns: picked campaign {id} ({name})"),
        // The level select's list for that campaign, as `0x19c190`
        // builds it for campaign 1.
        calls: vec![(
            CAMPAIGN_LEVEL_LIST.base,
            vec![GuestArg::Load(LEVEL_ARRAY), GuestArg::Value(id)],
        )],
        loader,
    }
}

fn list_spec(
    screen: &'static str,
    title: &'static str,
    id: u32,
) -> crate::ui_kit::spec::ScreenSpec {
    use crate::ui_kit::input::Input;
    use crate::ui_kit::spec::{ListPlace, ScreenSpec, ValueStyle};
    use crate::ui_kit::view::{Art, PaneArt};
    let mut s = ScreenSpec::new(screen, title);
    s.ids = vec![id, crate::skulls_menu::REVIEW_FOOTER_ID];
    s.footer = true;
    s.prompts = crate::skulls_menu::RowLegend::Review.prompts();
    s.list = ListPlace::from(Some(stats::LIST));
    s.style = ValueStyle::Inline;
    s.description = Some(crate::skulls_menu::DESCRIPTION_TEXT.into());
    s.inputs = vec![Input::Up, Input::Down, Input::A, Input::B];
    let art = |p: crate::list_class::PictureSpec, size: [u16; 2]| PaneArt {
        art: Art::Screen {
            screen_id: p.screen_id as i16,
            pane: p.pane as u16,
            index: p.bitmap as u16,
            image: p.image,
        },
        at: p.at,
        size,
        depth: 0,
    };
    s.art = vec![
        art(crate::skulls_menu::FRAME, crate::skulls_menu::FRAME_SIZE),
        art(PICTURE, PICTURE_SIZE),
    ];
    s
}

impl crate::ui_kit::spec::Describe for PickerRows {
    /// The picker as the kit sees it: the level select's list on the left,
    /// its bracket, the picture box with the focused campaign's picture
    /// ([`PICTURE`]), and each row's detail ([`crate::campaign_info`]) as
    /// its description.
    fn spec(&self) -> crate::ui_kit::spec::ScreenSpec {
        use crate::ui_kit::spec::{Press, RowSpec};
        let mut s = list_spec(
            SCREEN,
            if confirm_coop() { "Co-op" } else { TITLE },
            self.title(),
        );
        for (row, info) in self.infos().iter().enumerate().take(self.count()) {
            let r = row as i16;
            let mut ids: Vec<u32> = self.texts(r).into_iter().map(|(_, id)| id).collect();
            ids.extend(self.description(r));
            s.rows.push(
                RowSpec::action(&self.picker.rows[row].1)
                    .press(Press::Open(
                        if confirm_coop() {
                            "Campaign Options"
                        } else {
                            "Select Level"
                        }
                        .into(),
                    ))
                    .describe(&stats::caption(info))
                    .ids(&ids),
            );
        }
        for r in s.rows.len()..self.count() {
            let row = r as i16;
            let Some(refused) = self.refused(row) else { continue };
            let mut ids: Vec<u32> = self.texts(row).into_iter().map(|(_, id)| id).collect();
            ids.extend(self.description(row));
            s.rows.push(
                RowSpec::action(&refused.name)
                    .press(Press::Nothing)
                    .describe(&refusal(refused))
                    .ids(&ids),
            );
        }
        s
    }
}

/// The hooks.
pub struct Campaigns {
    pub state: Arc<State>,
    /// The picker's loader, once its class is built (0: the level select
    /// opens as retail).
    pub picker: Arc<dyn Fn() -> u32 + Send + Sync>,
}

/// Our list memory's address, once mapped ([`install`]).
static REGION: AtomicU32 = AtomicU32::new(0);

fn ensure(c: &mut Call, state: &State) {
    let base = REGION.load(Ordering::SeqCst);
    if base == 0 || state.built.is_empty() {
        return;
    }
    let rt = Arc::clone(c.ctx.runtime());
    let mut mem = rt.memory();
    let cards = state
        .cards
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    match campaigns::extend_with_cards(
        &mut *mem,
        &state.built,
        &Region {
            base,
            len: Region::LEN,
        },
        &cards,
    ) {
        Ok(r) if r.already || r.no_lists => {}
        Ok(r) => eprintln!("{}", r.line()),
        Err(e) => logging::info!(target: "campaigns", "the level lists were not extended: {e}"),
    }
}

fn stack(c: &Call, n: u32) -> Option<u32> {
    let rt = Arc::clone(c.ctx.runtime());
    let mem = rt.memory();
    Gm::u32(&*mem, c.cpu.esp + 4 + 4 * n)
}

fn set_stack(c: &Call, n: u32, v: u32) -> bool {
    let rt = Arc::clone(c.ctx.runtime());
    let mut mem = rt.memory();
    Gm::set_u32(&mut *mem, c.cpu.esp + 4 + 4 * n, v)
}

impl hooks::Feature for Campaigns {
    fn manifest(&self) -> Manifest {
        Manifest::new(campaigns::FEATURE, "More than one campaign in the menus")
            .doc("docs/games/h1-runtime/campaign-picker.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.calls_guest_slice(crate::campaign_menu::options::GUEST_CALLS);
        b.calls_guest_slice(GUEST_CALLS);
        let st = &self.state;

        let s = Arc::clone(st);
        b.raw().before(
            &CAMPAIGN_LEVEL_LIST,
            "the shown campaign's list",
            move |c| {
                ensure(c, &s);
                let want = s.selection.campaign();
                if stack(c, 1) != Some(want) && set_stack(c, 1, want) {
                    logging::info!(target: "campaigns", "the level select lists campaign {want}");
                }
                Ok(Flow::Continue)
            },
        );
        let s = Arc::clone(st);
        b.raw()
            .before(&LEVEL_SELECT_NEW, "note the build", move |c| {
                ensure(c, &s);
                s.selection.set_building(true);
                Ok(Flow::Continue)
            });
        let s = Arc::clone(st);
        b.raw()
            .after(&LEVEL_SELECT_NEW, "the shown campaign", move |c| {
                s.selection.set_building(false);
                let want = s.selection.campaign();
                if want != RETAIL_CAMPAIGN {
                    let rt = Arc::clone(c.ctx.runtime());
                    Gm::set_u32(&mut *rt.memory(), SELECTED_CAMPAIGN, want);
                }
                Ok(())
            });
        missions::hooks(b, st);
        let s = Arc::clone(st);
        b.raw()
            .before(&CAMPAIGN_START, "the level's campaign", move |c| {
                ensure(c, &s);
                let rt = Arc::clone(c.ctx.runtime());
                if let Some(id) = s.fix_selection(&mut *rt.memory()) {
                    logging::info!(target: "campaigns", "starting a level of campaign {id}");
                }
                Ok(Flow::Continue)
            });
        // Both take `(campaign, map)`; some callers pass campaign 1 for
        // any map, which finds nothing for ours (the level select's press
        // faulted on it).
        for (point, what, next) in [
            (&NEXT_LEVEL, "the lists, the map's campaign", true),
            (&CAMPAIGN_LEVEL_LOOKUP, "the lists, the map's campaign", false),
        ] {
            let s = Arc::clone(st);
            b.raw().before(point, what, move |c| {
                ensure(c, &s);
                if let (Some(campaign), Some(map)) = (stack(c, 0), stack(c, 1))
                    && let Some(want) = s.lookup_campaign(campaign, map)
                {
                    set_stack(c, 0, want);
                }
                if next
                    && let Some(map) = stack(c, 1)
                    && let Some(film) = s.next_from(map)
                {
                    set_stack(c, 1, film);
                }
                Ok(Flow::Continue)
            });
        }
        let s = Arc::clone(st);
        b.raw()
            .before(&PROGRESS_RAISE, "our campaign's progress", move |c| {
                let map = c.cpu.esi;
                let Some(key) = s.key_of(map) else {
                    return Ok(Flow::Continue);
                };
                let (slot, difficulty) =
                    (stack(c, 0).unwrap_or(u32::MAX), stack(c, 1).unwrap_or(0));
                let profile = {
                    let mem = c.ctx.runtime().memory();
                    let named = crate::skulls::slot_name(&*mem, slot);
                    let any = !crate::skulls::signed_in(&*mem).is_empty();
                    named.or_else(|| {
                        (!any && slot == 0).then(|| crate::skulls::DEFAULT_PROFILE.to_owned())
                    })
                };
                if let Some(p) = profile
                    && s.progress.finished(&p, key, difficulty, map)
                {
                    logging::info!(
                        target: "campaigns", "{p} finished {key} level {map:#x} on difficulty {difficulty}"
                    );
                }
                // The profile keeps Halo 2's progress only.
                c.ret(8).map(Flow::Return)
            });
        let s = Arc::clone(st);
        b.raw()
            .before(&LAST_LEVEL_SET, "our campaign's last level", move |c| {
                options::last_level(c, &s)
            });
        options::hooks(b, st);
        let picker = Arc::clone(&self.picker);
        let s = Arc::clone(st);
        b.raw()
            .before(&SCREEN_REQUEST, "the campaign picker first", move |c| {
                let ret = {
                    let rt = Arc::clone(c.ctx.runtime());
                    Gm::u32(&*rt.memory(), c.cpu.esp).unwrap_or(0)
                };
                // The native checkpoint completion copies the stored map id and
                // writes campaign 1. Resolve the saved basename again, since a
                // partial import may now have more installed missions.
                if ret == 0x002b_180c && s.selection.campaign() != RETAIL_CAMPAIGN {
                    options::checkpoint_selection(c, &s)?;
                }
                if rally::is_level_request(ret, stack(c, 3))
                    && let Some(loader) = LEVEL_LINK.loader()
                {
                    rally::prepare(&*c.ctx.runtime().memory(), s.selection.campaign());
                    set_stack(c, 3, loader);
                    return Ok(Flow::Continue);
                }
                if ret == OPEN_SCREEN_REQUEST_RET {
                    let mem = c.ctx.runtime().memory();
                    inspect::observe_options_request(&*mem, &s, c.cpu.esp);
                }
                if ret != MAIN_MENU_REQUEST_RET || stack(c, 3) != Some(OPTIONS_LOADER) {
                    return Ok(Flow::Continue);
                }
                let loader = picker();
                if loader != 0 {
                    ensure(c, &s);
                    // What the picker's detail and pictures read while it
                    // is up.
                    let rt = Arc::clone(c.ctx.runtime());
                    let mem = rt.memory();
                    home::refresh(&s, &*mem);
                }
                if loader != 0 && set_stack(c, 1, 5) && set_stack(c, 3, loader) {
                    logging::info!(target: "campaigns", "opening the game picker");
                }
                Ok(Flow::Continue)
            });
        // Progress goes to the profile files on the host disk, like a save
        // game, outside the snapshot.
        let s = Arc::clone(st);
        b.snapshot(hooks::SnapshotPolicy::forbid_while(move || {
            s.selection.snapshot_live()
        }));
        Ok(())
    }
}

/// Install the picker and campaign hooks when boot prepared their state.
pub fn install(
    rt: &runtime::Runtime,
    registry: &mut hooks::Registry,
    state: Option<Arc<State>>,
    vfs: Option<Arc<std::sync::Mutex<vfs::Vfs>>>,
) -> anyhow::Result<bool> {
    let Some(state) = state else {
        return Ok(false);
    };
    rt.memory()
        .map_zeroed(Region::BASE, Region::LEN, Permissions::RW)?;
    let picker: Arc<dyn Fn() -> u32 + Send + Sync> = Arc::new(|| {
        crate::list_class::loader_of(SCREEN)
            .and_then(|_| CAMPAIGN_LINK.loader())
            .unwrap_or(0)
    });
    let added = registry
        .add(&Campaigns { state: Arc::clone(&state), picker })
        .map_err(|e| anyhow::anyhow!("campaigns: {e}"))?;
    let missions = registry
        .add(&mission::Missions { state, vfs, run: Arc::default() })
        .map_err(|e| anyhow::anyhow!("campaign missions: {e}"))?;
    mission::set_on(missions);
    if !missions {
        logging::info!(
            target: "campaigns", "features.{} is off; a campaign's start and end for a mission are not used", mission::FEATURE
        );
    }
    REGION.store(if added { Region::BASE } else { 0 }, Ordering::SeqCst);
    if !added {
        logging::info!(target: "campaigns", "features.campaigns is off; one campaign, as retail");
    }
    Ok(added)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::campaigns::{Progress, Selection};
    use content::campaign_list::{self as cl, CampaignManifest, FIXTURE, HALO1};

    pub fn state() -> State {
        let ms = [
            CampaignManifest::parse(HALO1).unwrap(),
            CampaignManifest::parse(FIXTURE).unwrap(),
        ];
        State {
            built: cl::build(&ms, &[1], &[0x65]).unwrap(),
            selection: Selection::default(),
            progress: Progress::memory(),
            cards: Default::default(),
        }
    }

    #[test]
    fn choosing_a_game_opens_its_level_list() {
        let st = Arc::new(state());
        let rows = PickerRows::new(Arc::clone(&st), None);
        assert_eq!(rows.count(), 3);
        assert_eq!(rows.title(), TITLE_ID);
        assert_eq!(rows.texts(1), [(0, ID_BASE + 2)]);
        assert!(rows.texts(3).is_empty());
        // Halo 1 first, Halo 2 second.
        match rows.press(0) {
            Chosen::Retail {
                calls,
                loader,
                line,
            } => {
                assert_eq!(loader, LEVEL_SELECT_LOADER);
                assert_eq!(
                    calls,
                    [(
                        0x0019_c6d0,
                        vec![GuestArg::Load(LEVEL_ARRAY), GuestArg::Value(2)]
                    )]
                );
                assert!(line.contains("Halo: Combat Evolved"), "{line}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(st.selection.campaign(), 2);
        // Halo 2 again: campaign 1, the retail list.
        assert!(
            matches!(rows.press(1), Chosen::Retail { ref calls, .. } if calls[0].1[1] == GuestArg::Value(1))
        );
        assert_eq!(st.selection.campaign(), 1);
        assert_eq!(rows.press(9), Chosen::Nothing);
    }

    #[test]
    fn each_row_describes_its_campaign_and_shows_its_picture() {
        let st = Arc::new(state());
        st.progress.finished("Chief", "halo1", 2, 0x1003);
        let rows = PickerRows::new(Arc::clone(&st), None);
        assert_eq!(rows.description(0), Some(INFO_IDS.id(0)));
        assert_eq!(rows.description(2), Some(INFO_IDS.id(2)));
        assert_eq!(rows.description(3), None);
        assert_eq!(rows.picture(0), Some(u32::MAX), "no Halo 1 artwork");
        assert_eq!(rows.picture(1), Some(u32::MAX), "no Halo 2 artwork");
        st.selection.set_seen(campaigns::Seen {
            profiles: vec!["Chief".into()],
            pictures: [(1, 0xe6dd_04bb), (2, 0xe7a0_0010)].into(),
            ..Default::default()
        });
        assert_eq!(rows.picture(0), Some(u32::MAX), "skip generic level art");
        assert_eq!(rows.picture(1), Some(0xe6dd_04bb), "retail level fallback");
        st.cards.lock().unwrap().extend([
            (picker_art::CE.into(), 0xe7ab_0020),
            (picker_art::TWO.into(), 0xe7ab_0021),
        ]);
        assert_eq!(rows.picture(0), Some(0xe7ab_0020), "Halo 1 artwork");
        assert_eq!(rows.picture(1), Some(0xe7ab_0021), "Halo 2 artwork");
        assert_eq!(rows.picture(2), Some(u32::MAX), "clear Halo 2's artwork");
        let custom = st.built[1].campaign_id;
        let mut seen = st.selection.seen();
        seen.pictures.insert(custom, 0xe7ab_0022);
        st.selection.set_seen(seen);
        assert_eq!(rows.picture(2), Some(0xe7ab_0022), "custom level artwork");
        assert_eq!(rows.picture(3), None, "outside the list");
        let infos = rows.infos();
        assert_eq!(infos[0].progress.unwrap().reached, 4, "Chief finished a50");
        assert!(
            infos[1]
                .text()
                .contains(crate::campaign_info::HALO2_DESCRIPTION)
        );
        // Without the installed strings there is nowhere to write.
        assert!(rows.live_text().writes.is_empty());
        for (row, info) in infos.iter().enumerate() {
            assert_eq!(rows.text(INFO_IDS.id(row as u32)), Some(stats::caption(info)));
        }
        // A text is cut to its room at a character boundary.
        let long = "é".repeat(INFO_ROOM);
        let b = served(&long);
        assert!(b.len() <= INFO_ROOM && b.ends_with(&[0]));
        assert!(std::str::from_utf8(&b[..b.len() - 1]).is_ok());
    }

    /// A campaign that does not parse is a row with its name and why, after
    /// the ones that play. Pressing it starts nothing.
    #[test]
    fn a_refused_campaign_is_a_row_that_does_not_start() {
        use crate::ui_kit::spec::{Describe, Press};
        let mut st = state();
        st.selection.refused = vec![campaigns::Refused {
            name: "Night Shift".into(),
            why: "levels: no skull \"moon\" (package Mine)".into(),
        }];
        let rows = PickerRows::new(Arc::new(st), None);
        assert_eq!(rows.count(), 4);
        assert_eq!(rows.texts(3), [(0, ID_BASE + 4)]);
        assert_eq!(rows.description(3), Some(INFO_IDS.id(3)));
        assert_eq!(rows.picture(3), Some(u32::MAX));
        assert_eq!(rows.focused_panel(3).unwrap()[..2], ["Status", "Unplayable"]);
        rows.live_text();
        let why = rows.text(INFO_IDS.id(3)).unwrap();
        assert!(why.starts_with("Cannot be played: levels: no skull") && !why.contains('\n'), "{why}");
        let before = rows.state.selection.campaign();
        match rows.press(3) {
            Chosen::Stepped(line) => assert!(line.contains("Night Shift") && line.contains("moon"), "{line}"),
            _ => panic!("a refused campaign opened a screen"),
        }
        assert_eq!(rows.state.selection.campaign(), before);
        let spec = rows.spec();
        assert_eq!(spec.rows[3].label, "Night Shift");
        assert_eq!(spec.rows[3].press, Press::Nothing);
    }

    #[test]
    fn served_campaign_cards_have_spaces_between_sentences() {
        let st = state();
        let halo1 = crate::campaign_info::Info::ours(&st.built[0], &[]);
        assert_eq!(
            served(&halo1.text()).as_slice(),
            b"10 missions. No missions completed. 2001, Bungie. \
              An ancient ring, and the secret it was built to keep.\0"
        );
        let rows = PickerRows::new(Arc::new(st), None);
        for info in rows.infos() {
            let bytes = served(&info.text());
            let text = std::str::from_utf8(bytes.strip_suffix(&[0]).unwrap()).unwrap();
            assert!(!text.contains(['\r', '\n']), "{text:?}");
            assert!(
                !text
                    .chars()
                    .zip(text.chars().skip(1))
                    .any(|(a, b)| a == '.' && b.is_alphabetic()),
                "{text}"
            );
        }
    }

    /// The picker's spec: the level select's layout and art, each row's
    /// detail as its description, every id in a family.
    #[test]
    fn the_picker_is_laid_out_as_the_level_select() {
        use crate::ui_kit::spec::Describe;
        let rows = PickerRows::new(Arc::new(state()), None);
        let s = rows.spec();
        assert_eq!(s.rows.len(), 3);
        assert_eq!(s.rows[0].label, "Halo: Combat Evolved");
        assert!(
            s.rows[0]
                .description
                .as_deref()
                .unwrap()
                .starts_with("An ancient ring")
        );
        assert_eq!(rows.focused_panel(0).unwrap()[..2], ["Missions", "10"]);
        assert_eq!(s.art.len(), 2);
        assert_eq!(s.art[1].at, [39, 177]);
        let f = crate::ui_kit::spec::check_fallback(&s);
        assert!(
            f.iter().all(|f| matches!(
                f,
                crate::ui_kit::spec::Finding::Wide { .. }
                    | crate::ui_kit::spec::Finding::Description { .. }
            )),
            "{f:#?}"
        );
    }

    #[test]
    fn the_hooks_are_on_the_plan() {
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        // The store variants' append sits outside the picker's hook
        // (`community_variants::on_screen_request`).
        r.add(&crate::community_variants::GuestCalls).unwrap();
        let picker: Arc<dyn Fn() -> u32 + Send + Sync> = Arc::new(|| 0);
        r.add(&Campaigns {
            state: Arc::new(state()),
            picker,
        })
        .unwrap();
        r.add(&crate::map_slots::MapSlots {
            vfs: Arc::new(std::sync::Mutex::new(vfs::Vfs::new())),
        })
        .unwrap();
        let settings = Arc::new(settings::Store::defaults(crate::setting_defs::ALL));
        crate::skulls::install(&mut r, Some(settings)).unwrap();
        let text = r.build(&hooks::Base).unwrap().text();
        for line in [
            "OPTIONS_QUEUE: before [campaigns:release a previous campaign mix, map-slots:retire changed maps' keys, skulls:apply the selection]",
            "0x0019c6d0 CAMPAIGN_LEVEL_LIST: before [campaigns:the shown campaign's list] -> original",
            "0x0019c270 CAMPAIGN_LEVEL_LOOKUP: before [campaigns:the lists, the map's campaign] -> original",
            "0x0019c440 NEXT_LEVEL: before [campaigns:the lists, the map's campaign] -> original",
            "0x0023643f CAMPAIGN_START: before [campaigns:the level's campaign] -> original",
            "0x0019043f PROGRESS_RAISE: before [campaigns:our campaign's progress] -> original",
            "0x0019040d LAST_LEVEL_SET: before [campaigns:our campaign's last level] -> original",
            "0x00149f49 SCREEN_REQUEST: before [community-variant-calls:store variants that came after the load, campaigns:the campaign picker first] -> original",
            "0x00190565 PROGRESS_MAX: original -> after [campaigns:show all installed missions]",
            "0x0019c1f0 CAMPAIGN_LEVEL_UI: before [campaigns:mask unreached mission details] -> original",
            "0x002c509c LEVEL_SELECT_CHOSEN: before [campaigns:confirm an unreached mission] -> original",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
    }
}
