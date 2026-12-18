//! A direct campaign launch enters the same screen as the difficulty menu.
//! It needs the main-menu map resident for the widget tag and its rasterizer art.

use super::*;
use crate::editor_bots::profile;
use engine::frame_services::net_levels::CHANGED;
use guest_layout::entry::{Cx, EntryError, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::{BuildError, Builder, Feature, Flow, Manifest, SnapshotPolicy};

pub const ARMED: u8 = 2;
const SHOWING: u8 = 3;
const SPENT: u8 = 1;
const LOADER: u32 = points::UI_LOADING_WIDGET_LOAD.base;
const SESSION_DIFFICULTY: u32 = 0x0051_0994;
const RESTORE_CHECKPOINT: u32 = 0x0054_e7cc;
const SELECTED_DIFFICULTY: u32 = 0x0054_e7c8;
const PROFILE_SCRATCH: u32 = BUFFER + 0x1200;
const PLAYER_COUNT: u32 = PROFILE_SCRATCH + profile::SCRATCH_LEN;
const TEMPORARY_SIGN_IN: u32 = REQUEST_TAKEN + 1;
/// Retail campaign start's builder: EDX is the options' player records, the
/// stack arguments point to the 6-byte player identifier and player count.
const CAMPAIGN_PLAYERS: u32 = 0x0023_654b;
const OPTIONS_PLAYER_MODE: u32 = BUFFER + 0x268;
const OPTIONS_PLAYER_ID: u32 = BUFFER + 0x26c;
const OPTIONS_PLAYER_MASK: u32 = BUFFER + 0x2cc;
const OPTIONS_LOCAL_ID: u32 = BUFFER + 0x2cd;
const OPTIONS_PLAYER_RECORDS: u32 = BUFFER + 0x2d4;

/// Keep these callees in the shared image even when a plan has no concrete
/// level request and therefore cannot install the loading widget.
pub fn declare_profile_calls(b: &mut Builder) {
    b.calls_guest_at(CAMPAIGN_PLAYERS, "build players from signed-in campaign profiles");
    b.calls_guest_slice(profile::GUEST_CALLS);
}

/// Retail allocates the saved-file index ([0x51ea14]) on the menu map
/// (0x2157e0 → 0x215880). Replacing the first menu request skips that step,
/// so even a populated disk looks empty to 0x215900. Every indexed campaign
/// requesting a local profile must reach the widget before signing in.
/// A recording carries its own players. The editor boots without the shell.
pub fn eligible(req: &Request, rendered: bool, editor: bool, local_profile: bool) -> bool {
    rendered
        && !editor
        && req.kind == Kind::Campaign
        && req.options.is_none()
        && req.campaign != u32::MAX
        && req.map != u32::MAX
        && (local_profile || req.campaign == crate::campaigns::RETAIL_CAMPAIGN)
}

/// The latch's name, for the widget's log lines.
pub fn latch_name(latch: u8) -> &'static str {
    match latch {
        0 => "unset (the guest page was reset or never armed)",
        SPENT => "spent",
        ARMED => "armed",
        SHOWING => "showing",
        _ => "unknown",
    }
}

/// Local player one's slot flags (`0x54e8e0`, stride `0xc70`); bit 4 is "signed
/// in", which the press-start screen sets when a player presses Start.
const PLAYER_ONE_FLAGS: u32 = guest_layout::global::PLAYER_SLOTS.base;
const SIGNED_IN: u32 = 0x10;

/// A menu with no signed-in player sends the shell back to press-start: the
/// network-screen sync (0x19b2d3..0x19b2fd, from `UI_UPDATE`'s 0x199b08) calls
/// `request_mainmenu(0)` whenever the menu game (mode 3) has no slot with bit 4
/// (0x18f911 counts them), and that root request puts press-start over the
/// widget on every open. The difficulty menu is only reachable after a Start
/// press, so retail's launch always has one; a direct launch signs player one in
/// temporarily while the widget runs. The real sign-in replaces it before
/// the campaign's players are built.
fn sign_in_player_one(mem: &mut runtime::Guest) -> Result<(), GuestFault> {
    let flags = mem.u32(PLAYER_ONE_FLAGS)?;
    if flags & SIGNED_IN == 0 {
        logging::info!(target: "level_boot", "widget: no signed-in player (slot flags {flags:#x}); signing player one in so the shell does not return to press-start");
        mem.set_u32(PLAYER_ONE_FLAGS, flags | SIGNED_IN)?;
        mem.set_u8(TEMPORARY_SIGN_IN, 1)?;
    }
    Ok(())
}

fn clear_temporary_sign_in(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    if mem.u8(TEMPORARY_SIGN_IN)? != 0 {
        let flags = mem.u32(PLAYER_ONE_FLAGS)?;
        mem.set_u32(PLAYER_ONE_FLAGS, flags & !SIGNED_IN)?;
        mem.set_u8(TEMPORARY_SIGN_IN, 0)?;
    }
    Ok(())
}

pub fn awaiting_campaign(mem: &runtime::Guest) -> bool {
    matches!(mem.u8(REQUEST_TAKEN), Ok(ARMED | SHOWING))
}

/// At 0x1484df EBP-0x20 is the completed, 32-byte request. Its loader
/// word is also the shell's indirect call target at EBP-4. The difficulty
/// menu uses no flags, player one's mask, window 5 and slot 4 (0x2c9dae).
fn choose_widget(
    mem: &mut runtime::Guest,
    request: u32,
    level: &Request,
) -> Result<(), GuestFault> {
    let latch = mem.u8(REQUEST_TAKEN)?;
    // Every shell root-screen request says what it found, so a run that never
    // leaves the menu shows whether the hook ran and why it did not redirect.
    logging::info!(
        target: "level_boot",
        "widget: shell root request at 0x1484df, latch {} ({latch}), request type {:#x} window {} slot {} loader {:#x}",
        latch_name(latch),
        mem.u16(request).unwrap_or(0),
        mem.u32(request + 4).unwrap_or(0),
        mem.u32(request + 8).unwrap_or(0),
        mem.u32(request + 0x1c).unwrap_or(0),
    );
    // EBP is request + 0x20: [ebp+4] is the caller of 0x1483c3 (0x147aa8 is
    // UI_UPDATE's own per-update request), [ebp+8] its reason; the words are what
    // that update tests (0x54d734, 0x54d738, mode 0x54d5a8, 0x4e0350) and the
    // window-5 element's first words (0x54d72c).
    logging::info!(
        target: "level_boot",
        "widget: root request from {:#x} reason {} ; lists {:#x} {:#x} mode {} 4e0350 {:#x} ; element 54d72c {:#x} {:#x} {:#x} {:#x}",
        mem.u32(request + 0x24).unwrap_or(0),
        mem.u32(request + 0x28).unwrap_or(0),
        mem.u32(0x54d734).unwrap_or(0),
        mem.u32(0x54d738).unwrap_or(0),
        mem.u8(0x54d5a8).unwrap_or(0),
        mem.u32(0x4e0350).unwrap_or(0),
        mem.u32(0x54d72c).unwrap_or(0),
        mem.u32(0x54d730).unwrap_or(0),
        mem.u32(0x54d734).unwrap_or(0),
        mem.u32(0x54d738).unwrap_or(0),
    );
    if latch == ARMED {
        logging::info!(
            target: "level_boot",
            "widget: opening the loading widget for campaign {} map {} difficulty {} (loader {LOADER:#x})",
            level.campaign as i32,
            level.map as i32,
            level.difficulty.index()
        );
        mem.set_u32(crate::campaigns::SELECTED_CAMPAIGN, level.campaign)?;
        mem.set_u32(crate::campaigns::SELECTED_MAP, level.map)?;
        // The difficulty button publishes the choice to the UI (0x148d42)
        // and to the session settings (0x121060) before requesting screen 0xd1.
        let difficulty = u32::from(level.difficulty.index());
        mem.set_u32(SELECTED_DIFFICULTY, difficulty)?;
        mem.set_u32(SESSION_DIFFICULTY, difficulty)?;
        mem.set_u8(CHANGED, 1)?;
        mem.set_u8(RESTORE_CHECKPOINT, 0)?;
        sign_in_player_one(mem)?;
        mem.set_u16(request, 0)?;
        mem.set_u16(request + 2, 1)?;
        mem.set_u32(request + 0x1c, LOADER)?;
        mem.set_u8(REQUEST_TAKEN, SHOWING)?;
    }
    Ok(())
}

async fn start_campaign(cx: Cx, writes: Writes, local_profile: bool) -> Result<Ret, EntryError> {
    if local_profile {
        cx.write(clear_temporary_sign_in)?;
    }
    // Split screen seats default players on every port, as the level boot's
    // other paths do: the profile builder lists the signed-in ones only.
    let player = if local_profile && local_players() == 1 {
        match profile::sign_in_campaign(&cx, PROFILE_SCRATCH).await {
            Ok(player) => Some(player),
            Err(e) => {
                logging::warn!(target: "level_boot", "local profile sign-in failed; starting with the default player: {e}");
                None
            }
        }
    } else {
        None
    };
    cx.call(GuestCall::new(OPTIONS_NEW).esi(BUFFER)).await?;
    cx.write(|m| writes.0.iter().try_for_each(|(at, bytes)| m.write(*at, bytes)))?;
    match player {
        Some(player) => {
            logging::info!(target: "level_boot", "controller 0 signed in as {:?} ({:?})", player.name, player.source);
            cx.call(
                GuestCall::new(CAMPAIGN_PLAYERS)
                    // Its prologue pushes ECX twice to reserve scratch.
                    .ecx(0)
                    .edx(OPTIONS_PLAYER_RECORDS)
                    .args([OPTIONS_PLAYER_ID, PLAYER_COUNT]),
            )
            .await?;
            cx.write(|m| {
                let mut id = [0; 6];
                m.read(OPTIONS_PLAYER_ID, &mut id)?;
                m.write(OPTIONS_LOCAL_ID, &id)?;
                m.set_u32(OPTIONS_PLAYER_MODE, 1)?;
                m.set_u8(OPTIONS_PLAYER_MASK, 1)?;
                let split = m.u32(PLAYER_COUNT)? > 1;
                m.set_u8(BUFFER + OPT_SPLIT, u8::from(split))?;
                m.set_u8(BUFFER + OPT_SINGLE, u8::from(!split))
            })?;
        }
        None => {
            cx.call(GuestCall::new(OPTIONS_PLAYERS).esi(BUFFER).args([local_players(), BUFFER])).await?;
        }
    }
    let checked = cx.call(GuestCall::new(OPTIONS_CHECK).args([BUFFER])).await?;
    if checked.eax as u8 != 0 {
        logging::info!(target: "level_boot", "the game's options check passes");
    } else {
        logging::info!(target: "level_boot", "the game's options check (0x138180) rejects the options; queueing them anyway");
    }
    cx.call(GuestCall::new(OPTIONS_QUEUE).eax(BUFFER)).await?;
    logging::info!(target: "level_boot", "options queued");
    Ok(Ret::new(0, 0))
}

pub struct CampaignWidget(pub Arc<Request>, pub bool);

impl Feature for CampaignWidget {
    fn manifest(&self) -> Manifest {
        Manifest::new("level-boot-widget", "Direct campaign loading widget")
            .always_on()
            .presentation_only()
            .doc("docs/apps/app/level-boot.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        let level = Arc::clone(&self.0);
        b.raw().before(
            &points::SHELL_ROOT_REQUEST,
            "open the campaign loading widget",
            move |c| {
                choose_widget(
                    &mut c.ctx.runtime().memory(),
                    c.cpu.ebp.wrapping_sub(0x20),
                    &level,
                )?;
                Ok(Flow::Continue)
            },
        );
        let level = Arc::clone(&self.0);
        let local_profile = self.1;
        b.raw()
            .before(
                &points::CAMPAIGN_START,
                "queue the direct launch options",
                move |c| {
                    let mut mem = c.ctx.runtime().memory();
                    let (latch, campaign, map) = (
                        mem.u8(REQUEST_TAKEN)?,
                        mem.u32(crate::campaigns::SELECTED_CAMPAIGN)?,
                        mem.u32(crate::campaigns::SELECTED_MAP)?,
                    );
                    if latch != SHOWING || campaign != level.campaign || map != level.map {
                        logging::info!(
                            target: "level_boot",
                            "widget: campaign start left to the menu (latch {}, selected campaign {} map {}; wanted {} {})",
                            latch_name(latch),
                            campaign as i32,
                            map as i32,
                            level.campaign as i32,
                            level.map as i32
                        );
                        return Ok(Flow::Continue);
                    }
                    logging::info!(target: "level_boot", "widget: campaign start reached; queueing the direct launch options");
                    mem.set_u8(REQUEST_TAKEN, SPENT)?;
                    drop(mem);
                    let mut writes = Writes::default();
                    if !fill_options(&mut writes, BUFFER, &level) {
                        logging::warn!(target: "level_boot", "could not write the requested campaign options");
                        return c.ret(0).map(Flow::Return);
                    }
                    c.answer_async(move |cx| Box::pin(start_campaign(cx, writes, local_profile)))
                },
            )
            .after_feature(crate::campaigns::FEATURE);
        b.raw().before(
            &points::UI_LOADING_CLOSE,
            "release a cancelled direct launch",
            |c| {
                let mut mem = c.ctx.runtime().memory();
                let latch = mem.u8(REQUEST_TAKEN)?;
                logging::info!(target: "level_boot", "widget: a loading screen closed from {:#x}, latch {}", mem.u32(c.cpu.esp)?, latch_name(latch));
                if latch == SHOWING {
                    logging::info!(target: "level_boot", "widget: closed before the campaign start; the direct launch is released");
                    mem.set_u8(REQUEST_TAKEN, SPENT)?;
                }
                Ok(Flow::Continue)
            },
        );
        b.calls_guest_at(LOADER, "campaign loading screen loader");
        b.snapshot(SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_only_the_first_root_and_carry_the_latch_in_guest_memory() {
        let level = super::super::tests::request(Difficulty::Heroic);
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        registry
            .add(&CampaignWidget(Arc::new(level.clone()), true))
            .unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        assert!(
            plan.features
                .iter()
                .find(|f| f.id == "level-boot-widget")
                .unwrap()
                .presentation_only
        );
        let mut m = runtime::Guest::new();
        let request = 0x8000;
        for addr in [
            BUFFER,
            request,
            SESSION_DIFFICULTY & !0xfff,
            crate::campaigns::SELECTED_CAMPAIGN & !0xfff,
        ] {
            m.map_zeroed(addr, 0x2000, Permissions::RW).unwrap();
        }
        m.set_u8(REQUEST_TAKEN, ARMED).unwrap();
        m.set_u32(request + 4, 5).unwrap();
        m.set_u32(request + 8, 4).unwrap();
        m.set_u32(request + 0x10, u32::MAX).unwrap();
        m.set_u32(request, 0xffff_0004).unwrap();
        choose_widget(&mut m, request, &level).unwrap();
        assert_eq!(m.u32(request).unwrap(), 0x0001_0000);
        assert_eq!(m.u32(request + 4).unwrap(), 5);
        assert_eq!(m.u32(request + 8).unwrap(), 4);
        assert_eq!(m.u32(request + 0x10).unwrap(), u32::MAX);
        assert_eq!(m.u32(request + 0x1c).unwrap(), LOADER);
        assert_eq!(
            m.u32(crate::campaigns::SELECTED_CAMPAIGN).unwrap(),
            level.campaign
        );
        assert_eq!(m.u32(crate::campaigns::SELECTED_MAP).unwrap(), level.map);
        assert_eq!(m.u32(SELECTED_DIFFICULTY).unwrap(), 2);
        assert_eq!(m.u32(SESSION_DIFFICULTY).unwrap(), 2);
        assert_eq!(m.u8(CHANGED).unwrap(), 1);
        assert_eq!(m.u8(REQUEST_TAKEN).unwrap(), SHOWING);
        for latch in [SHOWING, SPENT] {
            m.set_u8(REQUEST_TAKEN, latch).unwrap();
            m.set_u32(request + 0x1c, 0x22f11e).unwrap();
            choose_widget(&mut m, request, &level).unwrap();
            assert_eq!(m.u32(request + 0x1c).unwrap(), 0x22f11e);
        }
    }

    #[test]
    fn opening_the_widget_signs_player_one_in_and_keeps_other_flags() {
        let mut m = runtime::Guest::new();
        m.map_zeroed(PLAYER_ONE_FLAGS & !0xfff, 0x1000, Permissions::RW).unwrap();
        m.map_zeroed(BUFFER, 0x2000, Permissions::RW).unwrap();
        m.set_u32(PLAYER_ONE_FLAGS, 0x0000_0101).unwrap();
        sign_in_player_one(&mut m).unwrap();
        assert_eq!(m.u32(PLAYER_ONE_FLAGS).unwrap(), 0x0000_0111);
        assert_eq!(m.u8(TEMPORARY_SIGN_IN).unwrap(), 1);
        clear_temporary_sign_in(&mut m).unwrap();
        assert_eq!(m.u32(PLAYER_ONE_FLAGS).unwrap(), 0x0000_0101);
        assert_eq!(m.u8(TEMPORARY_SIGN_IN).unwrap(), 0);

        m.set_u32(PLAYER_ONE_FLAGS, 0x0000_0111).unwrap();
        sign_in_player_one(&mut m).unwrap();
        clear_temporary_sign_in(&mut m).unwrap();
        assert_eq!(m.u32(PLAYER_ONE_FLAGS).unwrap(), 0x0000_0111);
    }

    #[test]
    fn the_latch_names_each_state_the_widget_logs() {
        assert_eq!(latch_name(ARMED), "armed");
        assert_eq!(latch_name(SHOWING), "showing");
        assert_eq!(latch_name(SPENT), "spent");
        assert!(latch_name(0).starts_with("unset"));
    }

    #[test]
    fn the_loading_widget_requires_an_indexed_rendered_campaign() {
        let mut level = super::super::tests::request(Difficulty::Heroic);
        assert!(eligible(&level, true, false, false));
        assert!(eligible(&level, true, false, true));
        assert!(!eligible(&level, false, false, true));
        assert!(!eligible(&level, true, true, true));
        level.options = Some(vec![0; OPTIONS_SIZE as usize]);
        assert!(!eligible(&level, true, false, true));
        level.options = None;
        level.map = u32::MAX;
        assert!(!eligible(&level, true, false, true));
        assert!(!eligible(&super::super::tests::mp_request(), true, false, true));
    }

    #[test]
    fn imported_campaigns_mount_the_menu_for_local_profile_selection() {
        let mut level = super::super::tests::request(Difficulty::Normal);
        for (campaign, map) in [(2, 0x1005), (3, 0x2001)] {
            level.campaign = campaign;
            level.map = map;
            assert!(eligible(&level, true, false, true));
            assert!(!eligible(&level, true, false, false));
            assert!(!eligible(&level, false, false, true));
            assert!(!eligible(&level, true, true, true));
        }
        level.options = Some(vec![0; OPTIONS_SIZE as usize]);
        assert!(!eligible(&level, true, false, true));
    }

    #[test]
    fn campaign_start_uses_the_menus_profile_before_building_players_and_never_creates_one() {
        use guest_layout::entry::{EntryFuture, Regs, testing};
        use guest_layout::testing::FakeGuest;

        const SAVED: u32 = 0x1ec0_0100;
        const DEFAULT: u32 = 0x1ee0_0000;
        let start = |cx: Cx| -> EntryFuture {
            let mut level = super::super::tests::request(Difficulty::Normal);
            level.campaign = 2;
            level.map = 0x1005;
            level.scenario = r"halo1\levels\b40\halo1_b40".into();
            let mut writes = Writes::default();
            assert!(fill_options(&mut writes, BUFFER, &level));
            Box::pin(start_campaign(cx, writes, true))
        };
        for (last, listed, expected) in [
            (Some(SAVED), &[][..], Some(SAVED)),
            (None, &[DEFAULT, SAVED][..], Some(SAVED)),
            (None, &[DEFAULT][..], Some(DEFAULT)),
            (None, &[][..], None),
        ] {
            let mut guest = FakeGuest::new();
            guest.map(BUFFER, 0x2000)
                .map(PLAYER_ONE_FLAGS, 0xc70)
                .put_u32(PLAYER_ONE_FLAGS, SIGNED_IN)
                .put_u8(TEMPORARY_SIGN_IN, 1);
            let run = testing::run(&start, guest, Regs::default(), |call, m| {
                let eax = match call.target {
                    profile::LAST_PROFILE => {
                        assert_eq!(m.u32(PLAYER_ONE_FLAGS).unwrap() & SIGNED_IN, 0);
                        m.set_u32(call.ecx.unwrap(), last.unwrap_or(u32::MAX)).unwrap();
                        u32::from(last.is_some())
                    }
                    profile::SAVED_FILES => {
                        assert!(last.is_none());
                        assert_eq!(call.args[4], 1);
                        m.set_u16(call.args[2], listed.len() as u16).unwrap();
                        for (i, &file) in listed.iter().enumerate() {
                            m.set_u32(call.args[3] + 4 * i as u32, file).unwrap();
                        }
                        0
                    }
                    profile::RECORD_LOAD => {
                        assert_eq!(call.edi, expected);
                        1
                    }
                    profile::RECORD_SIGN_IN => {
                        m.set_u32(PLAYER_ONE_FLAGS, SIGNED_IN).unwrap();
                        0
                    }
                    profile::RECORD_RESET | profile::REMEMBER | OPTIONS_NEW => 0,
                    CAMPAIGN_PLAYERS => {
                        assert_eq!(m.u32(PLAYER_ONE_FLAGS).unwrap() & SIGNED_IN, SIGNED_IN);
                        m.set_u32(PLAYER_COUNT, 1).unwrap();
                        m.write(OPTIONS_PLAYER_ID, b"player").unwrap();
                        0
                    }
                    OPTIONS_PLAYERS => {
                        assert!(expected.is_none());
                        0
                    }
                    OPTIONS_CHECK => 1,
                    OPTIONS_QUEUE => {
                        assert_eq!(m.u32(BUFFER + OPT_CAMPAIGN).unwrap(), 2);
                        assert_eq!(m.u32(BUFFER + OPT_MAP).unwrap(), 0x1005);
                        if expected.is_some() {
                            assert_eq!(m.bytes(OPTIONS_LOCAL_ID, 6).unwrap().as_slice(), b"player");
                        }
                        0
                    }
                    other => panic!("unexpected campaign guest call {other:#x}"),
                };
                Regs { eax, ..Default::default() }
            });
            assert_eq!(run.result.unwrap(), Ret::new(0, 0));
            assert_eq!(run.calls.last().unwrap().target, OPTIONS_QUEUE);
            assert_eq!(run.calls.iter().any(|c| c.target == profile::RECORD_LOAD), expected.is_some());
        }
    }

    /// Every level a Studio start boots (`h2 play --editor`: a mission at
    /// any difficulty, a round, a script mode's options) skips the loading
    /// widget, so the request goes through the plain main-menu replacement
    /// and no shell screen is opened (docs/apps/studio/game-view.md, "No
    /// loading screens"). A player's retail campaign start keeps it.
    #[test]
    fn no_studio_start_opens_the_loading_widget() {
        let mut starts = Vec::new();
        for difficulty in [Difficulty::Easy, Difficulty::Normal, Difficulty::Heroic, Difficulty::Legendary] {
            starts.push(super::super::tests::request(difficulty));
        }
        let mut scripted = super::super::tests::request(Difficulty::Normal);
        scripted.options = Some(vec![0; OPTIONS_SIZE as usize]);
        starts.push(scripted);
        starts.push(super::super::tests::mp_request());
        for req in &starts {
            for rendered in [true, false] {
                assert!(!eligible(req, rendered, true, true), "{} {:?}", req.name, req.difficulty);
            }
        }
        assert!(eligible(&starts[0], true, false, true), "a player's campaign start keeps retail's loading screen");
    }
}
