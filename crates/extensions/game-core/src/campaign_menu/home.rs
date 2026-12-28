//! The shared Campaign window. Saves belong to the first local profile,
//! whereas mission unlocks on the next screen combine signed-in profiles.
use super::{MAX_ROWS, OPTIONS_LOADER, PICTURE, Picker, State, card_picture, served};
use crate::campaigns::SavedRun;
use crate::campaigns::legacy_checkpoint::{BUILTIN, solo_file};
use crate::layout_glue::ReadGm;
use crate::list_class::{ListClass, LiveText, Rows};
use crate::ui::Chosen;
use crate::ui_kit::links::Link;
use crate::ui_kit::spec::{Describe, Press, RowSpec, ScreenSpec};
use crate::ui_kit::text_fit;
use guest_layout::GuestMemory;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub const SCREEN: &str = "campaign-home";
/// Its two buttons for a new game.
pub const NEW_LINK: Link = Link::new(SCREEN, "new");
pub const COOP_LINK: Link = Link::new(SCREEN, "coop");
pub(super) const CREATE_PROFILE: u32 = 0x0014_8c3e;

pub(super) fn refresh(state: &State, m: &dyn GuestMemory) {
    super::options::refresh_saves(state, m);
    let gm = ReadGm(m);
    // Match the native campaign action at 0x2b16ad. A built-in profile
    // has no checkpoint directory (0x2160b0), regardless of free space.
    let needs_profile = solo_file(m).is_some_and(|(_, file)| file & BUILTIN != 0);
    state.selection.set_seen(crate::campaigns::Seen {
        // A built-in and a saved player can share the same display name.
        profiles: if needs_profile {
            Vec::new()
        } else {
            crate::skulls::profiles_or_default(&gm).0
        },
        needs_profile,
        pictures: crate::campaigns::first_pictures(&gm),
    });
}

async fn new_profile(cx: Cx, state: &State) -> Result<(), EntryError> {
    let chain = cx.arg(0)?;
    let Some(mask) = cx.read(|m| crate::list_class::player_mask(m, chain))? else {
        return Ok(());
    };
    let Some((slot, file)) = cx.read(solo_file) else {
        return Ok(());
    };
    if mask != 1 << slot {
        return Ok(());
    }
    if file & BUILTIN != 0 {
        // Retail's mode 3 lets the player name and sign in a new
        // profile, or cancel. Neither outcome starts a mission.
        cx.call(GuestCall::new(CREATE_PROFILE).args([slot, 3]))
            .await?;
        return Ok(());
    }
    if cx
        .read(|m| crate::skulls::slot_name(&ReadGm(m), slot))
        .is_none()
    {
        return Ok(());
    }
    // The keyboard closed and New Campaign was pressed again. Only now
    // use the newly signed-in player's name, progress and saves.
    cx.read(|m| refresh(state, m));
    crate::list_class::open(&cx, chain, NEW_LINK.to()).await
}

const IDS: crate::ui_kit::ids::Family = crate::ui_kit::ids::family("campaign home");
const TITLE: u32 = IDS.id(0);
const NEW: u32 = IDS.id(1);
pub(super) const COOP: u32 = IDS.id(2);
const NEW_INFO: u32 = IDS.id(3);
const COOP_INFO: u32 = IDS.id(4);
const PROFILE_INFO: u32 = IDS.id(5);
const PROFILE_TEXT: &str = "Create a profile to save checkpoints. Then choose New Campaign again.";
const NEW_TEXT: &str =
    "Choose a campaign and a starting mission. Review your settings before you start.";
const COOP_TEXT: &str = "Choose a campaign, then sign in a second player to play together.";

// Both screens are on the one shared campaign channel. Every entry into
// the game list sets its destination, including reentry after pressing B.
static COOPERATIVE: AtomicBool = AtomicBool::new(false);
pub fn confirm_coop() -> bool {
    COOPERATIVE.load(Ordering::Relaxed)
}
fn label(row: usize) -> u32 {
    IDS.id(8 + row as u32)
}
fn detail(row: usize) -> u32 {
    IDS.id(8 + MAX_ROWS as u32 + row as u32)
}
fn resume_name(name: &str) -> String {
    let game = if name == "Halo: Combat Evolved" {
        "Halo CE"
    } else {
        name
    };
    text_fit::line(&format!("Resume {game}"), text_fit::ROW)
}
pub(super) fn strings(
    out: &mut Vec<(u32, &'static str)>,
    picker: &Picker,
    placeholder: &'static str,
) {
    out.extend([
        (TITLE, "Campaign"),
        (NEW, "New Campaign"),
        (COOP, "Co-op"),
        (NEW_INFO, NEW_TEXT),
        (PROFILE_INFO, PROFILE_TEXT),
        (COOP_INFO, COOP_TEXT),
    ]);
    for (i, (_, name)) in picker.rows.iter().take(MAX_ROWS).enumerate() {
        out.push((label(i), Box::leak(resume_name(name).into_boxed_str())));
        out.push((detail(i), placeholder));
    }
}

/// The page's view, placed (`content/ui/screens/campaign-home.yaml`).
pub(super) fn view() -> crate::ui_kit::views::Placed {
    crate::ui_kit::views::of(SCREEN)
}

pub fn home_class() -> Option<ListClass> {
    Some(Arc::new(Home::new(Arc::clone(super::PREPARED.get()?))).class())
}

pub struct Home {
    state: Arc<State>,
    picker: Picker,
    written: Mutex<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Resume(usize, SavedRun),
    New,
    CreateProfile,
    Coop,
}

pub(super) fn entries(state: &State, picker: &Picker) -> Vec<Entry> {
    let seen = state.selection.seen();
    let mut entries = Vec::new();
    if let Some(profile) = seen.profiles.first() {
        for (i, (id, _)) in picker.rows.iter().take(MAX_ROWS).enumerate() {
            if let Some(run) = state.saved_run(profile, *id) {
                entries.push(Entry::Resume(i, run));
            }
        }
    }
    entries.push(if seen.needs_profile {
        Entry::CreateProfile
    } else {
        Entry::New
    });
    entries.push(Entry::Coop);
    entries
}

impl Home {
    pub fn new(state: Arc<State>) -> Self {
        Self {
            picker: Picker::new(&state.built),
            state,
            written: Default::default(),
        }
    }
    pub fn class(self: Arc<Self>) -> ListClass {
        let state = Arc::clone(&self.state);
        let view = view();
        crate::skulls_menu::level_select_list(
            ListClass::with_rows("campaign-home-screen", SCREEN, self),
            view.list(),
        )
        .description(view.description())
        .picture(PICTURE)
        .panel(super::stats::panel(SCREEN))
        .footer(crate::skulls_menu::REVIEW_FOOTER_ID)
        .action(Arc::new(move |cx, _| {
            let state = Arc::clone(&state);
            Box::pin(async move { new_profile(cx, &state).await })
        }))
        .action_buttons(&[])
    }
    fn entry(&self, row: i16) -> Option<Entry> {
        entries(&self.state, &self.picker)
            .into_iter()
            .nth(usize::try_from(row).ok()?)
    }
}

impl Entry {
    pub(super) fn ids(&self) -> (u32, u32) {
        match self {
            Self::Resume(i, _) => (label(*i), detail(*i)),
            Self::New => (NEW, NEW_INFO),
            Self::CreateProfile => (NEW, PROFILE_INFO),
            Self::Coop => (COOP, COOP_INFO),
        }
    }
    pub(super) fn picture(&self, state: &State, picker: &Picker) -> Option<u32> {
        let id = match self {
            Self::Resume(i, _) => picker.rows[*i].0,
            Self::New | Self::CreateProfile => picker.rows.first()?.0,
            Self::Coop => super::RETAIL_CAMPAIGN,
        };
        card_picture(state, id).or_else(|| match self {
            Self::New | Self::CreateProfile => card_picture(state, super::RETAIL_CAMPAIGN),
            _ => None,
        })
    }
}
impl Rows for Home {
    fn title_text(&self) -> Option<String> {
        self.text(self.title())
    }
    fn text(&self, id: u32) -> Option<String> {
        if let Some(i) = id.checked_sub(detail(0)).filter(|&i| i < MAX_ROWS as u32) {
            return self
                .written
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(i as usize)
                .cloned();
        }
        super::fixed_text(id)
    }

    fn content_spec(&self) -> Option<ScreenSpec> {
        Some(self.spec())
    }
    fn title(&self) -> u32 {
        TITLE
    }
    fn count(&self) -> usize {
        entries(&self.state, &self.picker).len()
    }
    fn texts(&self, row: i16) -> Vec<(u32, u32)> {
        self.entry(row)
            .map(|e| vec![(0, e.ids().0)])
            .unwrap_or_default()
    }
    fn description(&self, row: i16) -> Option<u32> {
        Some(self.entry(row)?.ids().1)
    }
    fn picture(&self, row: i16) -> Option<u32> {
        Some(
            self.entry(row)?
                .picture(&self.state, &self.picker)
                .unwrap_or(u32::MAX),
        )
    }
    fn focused_panel(&self, row: i16) -> Option<Vec<String>> {
        Some(match self.entry(row)? {
            Entry::Resume(_, run) => super::stats::saved(&run),
            Entry::New | Entry::CreateProfile => vec![
                "Campaigns".into(),
                self.picker.rows.len().min(MAX_ROWS).to_string(),
                "Players".into(),
                "1".into(),
            ],
            Entry::Coop => vec!["Players".into(), "2".into()],
        })
    }
    fn live_text(&self) -> LiveText {
        let mut live = LiveText::default();
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        written.resize(self.picker.rows.len().min(MAX_ROWS), String::new());
        for entry in entries(&self.state, &self.picker) {
            if let Entry::Resume(i, run) = entry {
                let text = super::stats::saved_caption(&run);
                if written[i] != text {
                    if let Some(at) = crate::layout_glue::string_address(detail(i)) {
                        live.writes.push((at, served(&text)));
                    }
                    live.redraw = true;
                    written[i] = text;
                }
            }
        }
        live
    }
    fn press(&self, row: i16) -> Chosen {
        let Some(entry) = self.entry(row) else {
            return Chosen::Nothing;
        };
        COOPERATIVE.store(entry == Entry::Coop, Ordering::Relaxed);
        match entry {
            Entry::Resume(i, _) => {
                let (id, name) = &self.picker.rows[i];
                super::select(&self.state, *id, name, OPTIONS_LOADER)
            }
            Entry::CreateProfile => Chosen::Act,
            Entry::New => Chosen::Open(NEW_LINK.to()),
            Entry::Coop => Chosen::Open(COOP_LINK.to()),
        }
    }
}

impl Describe for Home {
    fn spec(&self) -> ScreenSpec {
        let mut s = super::list_spec(SCREEN, "Campaign", TITLE);
        let view = view();
        s.list = crate::ui_kit::spec::ListPlace::from(Some(view.list()));
        s.description = Some(view.description().into());
        for entry in entries(&self.state, &self.picker) {
            let (name, text, press) = match &entry {
                Entry::Resume(i, run) => (
                    resume_name(&self.picker.rows[*i].1),
                    super::stats::saved_caption(run),
                    Press::Open("Campaign Options".into()),
                ),
                Entry::CreateProfile => {
                    ("New Campaign".into(), PROFILE_TEXT.into(), Press::Keyboard)
                }
                Entry::New => (
                    "New Campaign".into(),
                    NEW_TEXT.into(),
                    Press::Open(NEW_LINK.to().into()),
                ),
                Entry::Coop => (
                    "Co-op".into(),
                    COOP_TEXT.into(),
                    Press::Open(COOP_LINK.to().into()),
                ),
            };
            let (label, info) = entry.ids();
            s.rows.push(
                RowSpec::action(&name)
                    .press(press)
                    .describe(&text)
                    .ids(&[label, info]),
            );
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skulls::{SLOT_NAME, SLOT_SIGNED_IN, SLOT_STRIDE, SLOTS};
    use guest_layout::entry::{EntryFuture, Regs, Ret, testing};
    use guest_layout::testing::FakeGuest;

    fn signed_in(file: u32) -> FakeGuest {
        let slot = SLOTS + 2 * SLOT_STRIDE;
        let mut m = FakeGuest::new();
        m.map(SLOTS, SLOT_STRIDE * 4)
            .put_u32(slot, SLOT_SIGNED_IN)
            .put_u32(slot + 0x1f8, file)
            .put(slot + SLOT_NAME, b"D\0e\0f\0a\0u\0l\0t\0\0\0");
        m
    }

    #[test]
    fn built_in_profile_never_borrows_a_saved_defaults_resume() {
        let state = Arc::new(super::super::tests::state());
        let home = Home::new(state.clone());
        state
            .progress
            .launched("Default", "halo1", &state.built[0].levels[2], 1, false);
        let prior = state.saved_run("Default", 2).unwrap();
        for file in [BUILTIN, BUILTIN | 4, u32::MAX] {
            refresh(&state, &signed_in(file));
            assert_eq!(home.count(), 2);
            assert_eq!(home.description(0), Some(PROFILE_INFO));
            assert_eq!(home.spec().rows[0].press, Press::Keyboard);
            assert_eq!(home.press(0), Chosen::Act);
            assert_eq!(home.entry(1), Some(Entry::Coop));
        }
        refresh(&state, &signed_in(0));
        assert_eq!(home.entry(0), Some(Entry::Resume(0, prior)));
        assert_eq!(home.press(1), Chosen::Open(super::super::SCREEN));
    }

    #[test]
    fn profile_keyboard_belongs_to_the_signed_in_player_and_cancel_is_retriable() {
        let state = Arc::new(super::super::tests::state());
        let mut guest = signed_in(BUILTIN);
        refresh(&state, &guest);
        let action = {
            let state = state.clone();
            move |cx| -> EntryFuture {
                let state = state.clone();
                Box::pin(async move {
                    new_profile(cx, &state).await?;
                    Ok(Ret::new(0, 8))
                })
            }
        };
        let regs = Regs {
            esp: 0x1000,
            ..Default::default()
        };
        guest.put_u32(0x1004, 0x2000).put_u32(0x2000, 0x3000);
        for player in [1, 2, 2] {
            guest.put_u32(0x3004, player);
            let run = testing::run(&action, guest, regs, |_, _| Regs::default());
            assert_eq!(run.result, Ok(Ret::new(0, 8)));
            if player == 2 {
                assert_eq!(run.calls, [GuestCall::new(0x148c3e).args([2, 3])]);
            } else {
                assert!(run.calls.is_empty());
            }
            guest = run.guest;
            assert!(state.selection.seen().needs_profile);
        }
        guest.put_u32(SLOTS, SLOT_SIGNED_IN);
        let run = testing::run(&action, guest, regs, |_, _| Regs::default());
        assert!(run.calls.is_empty(), "co-op never creates a solo profile");
        let mut guest = run.guest;
        guest
            .put_u32(SLOTS, 0)
            .put_u32(SLOTS + 2 * SLOT_STRIDE + 0x1f8, 0);
        let run = testing::run(&action, guest, regs, |_, _| Regs::default());
        assert_eq!(run.result, Ok(Ret::new(0, 8)));
        assert!(run.calls.iter().all(|c| c.target != CREATE_PROFILE));
        assert!(!state.selection.seen().needs_profile);
        assert_eq!(state.selection.seen().profiles, ["Default"]);
    }

    #[test]
    fn halo3_has_its_own_campaign_facts_and_compact_resume() {
        use crate::campaign_menu::{PickerRows, stats};
        use content::campaign_list::{self as cl, CampaignManifest};

        let manifest = CampaignManifest::parse(
            r#"format = 1
            [campaign]
            key = "halo3"
            name = "Halo 3"
            order = 30
            [[level]]
            map = "010_jungle"
            name = "Sierra 117"
            game = "halo3"
            "#,
        )
        .unwrap();
        let mut state = super::super::tests::state();
        state.built = cl::build(&[manifest], &[1], &[0x65]).unwrap();
        state.selection.set_seen(crate::campaigns::Seen {
            profiles: vec!["Chief".into()],
            ..Default::default()
        });
        let level = &state.built[0].levels[0];
        state.progress.record_launch(
            "Chief",
            "halo3",
            level,
            1,
            false,
            &crate::campaigns::RunSettings {
                skulls: Some(vec![]),
                sandbox: Some("halo3".into()),
            },
        );
        let state = Arc::new(state);
        let picker = PickerRows::new(Arc::clone(&state), None);
        let info = &picker.infos()[1];
        assert_eq!(info.facts, Some((2007, "Bungie")));
        assert_eq!(stats::caption(info), "Sierra 117");
        let home = Home::new(state);
        let spec = home.spec();
        assert_eq!(spec.rows[0].label, "Resume Halo 3");
        assert_eq!(
            spec.rows[0].description.as_deref(),
            Some("Sierra 117. Restart mission.")
        );
        let cells = home.focused_panel(0).unwrap();
        assert_eq!(
            cells[..6],
            [
                "Difficulty",
                "Normal",
                "Skulls on",
                "0",
                "Sandbox",
                "Halo 3"
            ]
        );
        assert!(cells[6..].iter().all(String::is_empty));
    }

    #[test]
    fn resume_uses_the_saved_mix_and_keeps_the_last_choice_clear_of_the_footer() {
        use crate::campaign_menu::stats;
        use vfs::level_map::Mix;

        let picker = crate::ui_kit::screens::campaign_picker_sample();
        let s = &picker.state;
        let mut mix = Mix::uniform("halo2");
        mix.campaign_overrides.hud = Some("halo3".into());
        mix.campaign_overrides.gameplay = Some("halo1".into());
        mix.campaign_overrides.bipeds = Some("native".into());
        mix.characters = "halo3".into();
        mix.campaign_overrides.weapons = Some("halo1".into());
        let level = &s.built[0].levels[3];
        s.progress.record_launch(
            "Chief",
            "halo1",
            level,
            3,
            false,
            &crate::campaigns::RunSettings {
                skulls: Some(vec!["skulls.blind".into(), "skulls.mythic".into()]),
                sandbox: Some(mix.for_campaign().id()),
            },
        );
        s.progress.checkpoint_saved("Chief", "halo1");
        let home = Home::new(Arc::clone(s));
        let cells = home.focused_panel(0).unwrap();
        assert_eq!(
            cells,
            [
                "Difficulty",
                "Legendary",
                "Gameplay",
                "Halo 1",
                "Physics",
                "Halo 2",
                "HUD",
                "Halo 3",
                "Weapons",
                "Halo 1",
                "Vehicles",
                "Halo 2",
                "Player",
                "Native",
                "AI Characters",
                "Halo 3",
            ]
        );
        let panel = stats::panel(SCREEN);
        assert_eq!(panel.texts.len(), cells.len());
        for (t, cell) in panel.texts.iter().zip(&cells) {
            let [top, left, bottom, right] = t.block.rect;
            assert!(text_fit::width(cell) <= i32::from(right - left), "{cell}");
            assert!(top - bottom >= 20 && bottom > -187);
        }
        let detail = home.spec().rows[0].description.clone().unwrap();
        assert!(home.live_text().redraw);
        assert_eq!(
            home.text(home.description(0).unwrap()),
            Some(detail.clone())
        );
        assert!(!home.live_text().redraw);
        assert!(!detail.contains('\n'));
        assert!(detail.contains("Saved checkpoint."));
        assert!(detail.contains("Blind, Mythic"));
        // Campaign progress belongs to New Campaign, setup belongs to Resume.
        let stats = picker.focused_panel(0).unwrap();
        assert_eq!(
            stats[..6],
            [
                "Missions",
                "10",
                "Highest clear",
                "Heroic",
                "Bungie",
                "2001"
            ]
        );
        assert!(stats[6..].iter().all(String::is_empty));
    }

    #[test]
    fn home_names_only_the_current_profiles_saves_and_routes_new_to_the_list() {
        let s = Arc::new(super::super::tests::state());
        let home = Home::new(s.clone());
        assert_eq!(home.count(), 2);
        assert_eq!(home.press(0), Chosen::Open(super::super::SCREEN));
        s.progress
            .launched("Chief", "halo1", &s.built[0].levels[3], 2, false);
        assert_eq!(home.count(), 2);
        s.selection.set_seen(crate::campaigns::Seen {
            profiles: vec!["Chief".into()],
            ..Default::default()
        });
        let spec = home.spec();
        assert_eq!(spec.rows.len(), 3);
        assert_eq!(spec.rows[0].label, "Resume Halo CE");
        let detail = spec.rows[0].description.as_ref().unwrap();
        assert!(
            home.focused_panel(0)
                .unwrap()
                .contains(&"Heroic".to_owned())
                && detail.len() < super::super::INFO_ROOM
        );
        assert!(matches!(
            home.press(0),
            Chosen::Retail {
                loader: OPTIONS_LOADER,
                ..
            }
        ));
        assert_eq!(s.selection.campaign(), s.built[0].campaign_id);
        assert_eq!(home.press(1), Chosen::Open(super::super::SCREEN));
        assert_eq!(home.press(-1), Chosen::Nothing);
    }
}
