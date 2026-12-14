//! Controller 0's local profile for Studio's bot lobby and a direct campaign
//! launch. Both use the profile UI's own calls, as when a person picks a
//! profile on the players screen.
//!
//! The profile is, in turn:
//!
//! 1. controller 0's last profile, by the name the game keeps for it
//!    (`0x51084c + 0x40 * controller`, [`LAST_PROFILE`]), when it is a saved
//!    file;
//! 2. else the first saved profile in the data dir ([`SAVED_FILES`], type 0);
//! 3. else the game's built-in Default for a campaign. Only Studio creates
//!    a profile ([`CREATE_PROFILE`], `0x238553`), named [`STUDIO`].
//!
//! Signing in is the non-Live branch of the menus' "sign this saved
//! profile in" (`0x19060a`): reset the slot's profile-UI record
//! ([`RECORD_RESET`]), load the file's block into it ([`RECORD_LOAD`]),
//! remember the name for the controller ([`REMEMBER`]), and sign the
//! record in ([`RECORD_SIGN_IN`], which calls `PROFILE_SIGN_IN` with the
//! block and the file). The editor game's Live is off, so the Live account
//! picker that branch can open is never wanted.

use bots::guest;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::MemFault;

/// Controller 0's port, the one Studio's input drives.
pub const PORT: u32 = 0;
/// The new profile's name when the data dir has none.
pub const STUDIO: &str = "Studio";

/// `0x120e20`: EAX the controller, ECX where the handle goes. Finds the
/// saved file named as the controller's last profile (`0x1a0560`, built-ins
/// included); AL whether one was found. Plain `ret`.
pub const LAST_PROFILE: u32 = 0x0012_0e20;
/// `0x215900`, stdcall (controller or `0xff` for every one, content type,
/// the count (`u16`, room in, found out), the handles, whether built-ins
/// count), `ret 0x14`: the saved files of a type, sorted.
pub const SAVED_FILES: u32 = 0x0021_5900;
/// `0x1a03a0`, stdcall (controller, name), `ret 8`: a new saved profile
/// named `name` with the default settings and a random look, written at
/// once; its handle, or -1 when the save could not be made.
pub const CREATE_PROFILE: u32 = 0x001a_03a0;
/// `0x24b621`: EAX the slot, EDX its profile-UI record; resets the record
/// (`+0` the slot, `+4` no file, the block zeroed). Plain `ret`.
pub const RECORD_RESET: u32 = 0x0024_b621;
/// `0x24b652`: ESI the record, EDI a saved file: loads the file's block to
/// `+8` (`0x1a0540`) and, when it loaded, keeps the file at `+4`; AL
/// whether it loaded. Plain `ret`.
pub const RECORD_LOAD: u32 = 0x0024_b652;
/// `0x120df0`: EAX the controller, stack the profile name (UTF-16):
/// remembered as the controller's last profile. `ret 4`.
pub const REMEMBER: u32 = 0x0012_0df0;
/// `0x24b664`: ESI the record, EBX a callback or 0. With no Live account
/// on the record (`+0x1e8` zero) it signs the record in: `PROFILE_SIGN_IN`
/// (slot `+0`, block `+8`, file `+4`), then the slot's names. Plain `ret`.
pub const RECORD_SIGN_IN: u32 = 0x0024_b664;

pub const GUEST_CALLS: &[u32] = &[
    LAST_PROFILE,
    SAVED_FILES,
    CREATE_PROFILE,
    RECORD_RESET,
    RECORD_LOAD,
    REMEMBER,
    RECORD_SIGN_IN,
];

/// Slot `+0x208`: the slot's profile-UI record (`0x264` bytes; `0x19060a`
/// and the create screen `0x238589` pass it).
pub const SLOT_RECORD: u32 = 0x208;
/// Record `+8`: the profile block; its name is at block `+8`.
const RECORD_BLOCK: u32 = 8;
const BLOCK_NAME: u32 = 8;
/// Content type 0: profiles.
const PROFILES: u32 = 0;
/// `0xff`: every controller's devices (`0x1a0560` passes it).
const EVERY_CONTROLLER: u32 = 0xff;
/// A handle with bit 21 set is built-in content ("Default"), never a
/// saved file of the user's.
const BUILT_IN: u32 = 1 << 21;
const NO_FILE: u32 = u32::MAX;

/// The scratch layout under the caller's buffer (`0x400` bytes).
pub const SCRATCH_LEN: u32 = 0x400;
const HANDLE: u32 = 0;
const COUNT: u32 = 4;
const HANDLES: u32 = 8;
/// Room for this many handles in the list.
const LISTED: u32 = 0x40;
const NAME: u32 = HANDLES + LISTED * 4;

/// Where the signed-in profile came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A profile was signed in on controller 0 already.
    Already,
    /// Controller 0's last profile.
    Last,
    /// The first saved profile in the data dir.
    Saved,
    /// The game's built-in Default, with no save on disk.
    BuiltIn,
    /// A new saved profile.
    Created,
}

/// Controller 0's signed-in profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    pub source: Source,
    pub name: String,
}

fn fault(e: MemFault) -> EntryError {
    EntryError::from(e)
}

fn refused(why: impl Into<String>) -> EntryError {
    EntryError::IsolatedCall(why.into())
}

fn saved(handle: u32) -> bool {
    handle != NO_FILE && handle & BUILT_IN == 0
}

/// The slot's profile name (block `+8`, UTF-16, 32 units).
fn slot_name(m: &dyn guest_layout::GuestMemory, port: u32) -> Result<String, MemFault> {
    let at = guest::slot(port) + 0x18 + BLOCK_NAME;
    let mut raw = [0u8; 64];
    m.read(at, &mut raw)?;
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|&u| u != 0)
        .collect();
    Ok(String::from_utf16_lossy(&units))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Launch {
    Campaign,
    Studio,
}

/// `scratch` is [`SCRATCH_LEN`] bytes of ours. Let retail build the handles,
/// including its generation bits, even for the built-in Default.
async fn find(cx: &Cx, scratch: u32, launch: Launch) -> Result<Option<(u32, Source)>, EntryError> {
    cx.write(|m| m.set_u32(scratch + HANDLE, NO_FILE)).map_err(fault)?;
    let found = cx
        .call(GuestCall::new(LAST_PROFILE).eax(PORT).ecx(scratch + HANDLE))
        .await?
        .eax as u8
        != 0;
    let last = cx.read(|m| m.u32(scratch + HANDLE)).map_err(fault)?;
    if found && saved(last) {
        return Ok(Some((last, Source::Last)));
    }
    cx.write(|m| m.set_u16(scratch + COUNT, LISTED as u16)).map_err(fault)?;
    cx.call(GuestCall::new(SAVED_FILES).args([
        EVERY_CONTROLLER,
        PROFILES,
        scratch + COUNT,
        scratch + HANDLES,
        u32::from(launch == Launch::Campaign),
    ]))
    .await?;
    let listed = cx
        .read(|m| -> Result<Vec<u32>, MemFault> {
            let n = u32::from(m.u16(scratch + COUNT)?).min(LISTED);
            (0..n).map(|i| m.u32(scratch + HANDLES + 4 * i)).collect()
        })
        .map_err(fault)?;
    if let Some(h) = listed.iter().copied().find(|&h| saved(h)) {
        return Ok(Some((h, Source::Saved)));
    }
    if launch == Launch::Campaign {
        return Ok(listed
            .into_iter()
            .find(|&h| h != NO_FILE && h & BUILT_IN != 0)
            .map(|file| (file, Source::BuiltIn)));
    }
    Ok(None)
}

/// Signs controller 0 into Studio's bot lobby.
/// `scratch` is [`SCRATCH_LEN`] bytes of guest memory of ours.
pub async fn sign_in(cx: &Cx, scratch: u32) -> Result<SignedIn, EntryError> {
    sign_in_local(cx, scratch, Launch::Studio).await
}

/// Direct play uses an existing profile only, after the menu has populated
/// the saved-file index.
pub async fn sign_in_campaign(cx: &Cx, scratch: u32) -> Result<SignedIn, EntryError> {
    sign_in_local(cx, scratch, Launch::Campaign).await
}

async fn sign_in_local(cx: &Cx, scratch: u32, launch: Launch) -> Result<SignedIn, EntryError> {
    if cx.read(|m| guest::signed_in(m, PORT)).map_err(fault)? {
        let name = cx.read(|m| slot_name(m, PORT)).map_err(fault)?;
        return Ok(SignedIn { source: Source::Already, name });
    }
    let (file, source) = match (launch, find(cx, scratch, launch).await?) {
        (_, Some(found)) => found,
        (Launch::Campaign, None) => return Err(refused("the menu listed no saved or built-in profile")),
        (Launch::Studio, None) => {
            let name = scratch + NAME;
            cx.write(|m| {
                let units: Vec<u8> = STUDIO
                    .encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_le_bytes)
                    .collect();
                m.write(name, &units)
            })
            .map_err(fault)?;
            let file = cx
                .call(GuestCall::new(CREATE_PROFILE).args([PORT, name]))
                .await?
                .eax;
            if file == NO_FILE {
                return Err(refused(format!(
                    "the game could not make the {STUDIO:?} profile"
                )));
            }
            (file, Source::Created)
        }
    };
    let record = guest::slot(PORT) + SLOT_RECORD;
    cx.call(GuestCall::new(RECORD_RESET).eax(PORT).edx(record)).await?;
    let loaded = cx
        .call(GuestCall::new(RECORD_LOAD).esi(record).edi(file))
        .await?
        .eax as u8
        != 0;
    if !loaded {
        return Err(refused(format!(
            "profile {file:#x} did not load"
        )));
    }
    cx.call(GuestCall::new(REMEMBER).eax(PORT).args([record + RECORD_BLOCK + BLOCK_NAME]))
        .await?;
    cx.call(GuestCall::new(RECORD_SIGN_IN).esi(record).ebx(0)).await?;
    if !cx.read(|m| guest::signed_in(m, PORT)).map_err(fault)? {
        return Err(refused(
            "the game did not sign the profile in on controller 0",
        ));
    }
    let name = cx.read(|m| slot_name(m, PORT)).map_err(fault)?;
    Ok(SignedIn { source, name })
}
