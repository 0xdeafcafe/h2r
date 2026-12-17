//! Retail boundary for the two variable-delta camera entries. The camera
//! services that still share records with the renderer use their existing
//! ABI here. Seat selection and transitions are owned by sim-players.

use std::sync::atomic::{AtomicBool, Ordering};

use camera::{
    CameraKind, CommandTransition, DirectorServices, DirectorSetup, LocalSeats, LocalUser,
    ObserverServices, ResourceRequest,
};
use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::{PlayerGlobals, seats::{camera, command}};

const FRAME: u32 = 0x100;
const DIRECTOR_DT: u32 = 0x4e8c38;
const DIRECTOR_MODE: u32 = 0x4e8c3c;
const DIRECTOR_CHANGED: u32 = 0x4e8c40;
const DIRECTORS: u32 = 0x4e8c44;
const DIRECTOR_STRIDE: u32 = 0x140;
const BLEND_REMAINING: u32 = 4;
const CAMERA_CALLBACK: u32 = 0xc;
const CAMERA_STATE: u32 = 0x10;
const DIRECTOR_CURSOR: u32 = 0x56;
const COMMAND: u32 = 0x5c;
const COMMAND_BYTES: usize = 0xac;
const COMMAND_DURATION: usize = 0x88;
const FIRST_PERSON: u32 = 0x23c110;
const SCRIPTED: u32 = 0x16c840;

const OBSERVER_DT: u32 = 0x4e9bd0;
const FRAME_SCALE: u32 = 0x468d28;
const OBSERVERS: u32 = 0x4e9bd4;
const OBSERVER_STRIDE: u32 = 0x358;
const POSITION: u32 = 0xb8;
const HAS_RESULT: u32 = 0xb4;
const PENDING_COMMAND: u32 = 4;
const HAS_COMMAND: u32 = 0xb5;
const SNAP_COMMAND: u32 = 8;
const CHANNEL_DURATION: usize = 0x94;
const BSP_INDEX: u32 = 0x4686c4;
const TIMED_STATE: u32 = 0x510c50;
const PREDICT_CLUSTER: u32 = 0x4ea934;
const ZERO: u32 = crate::function_eval::constant::ZERO;
const ONE: u32 = 0x45dbc0;
const CUT_THRESHOLD: u32 = 0x45dc5c;

const PLAYER_SETUP: u32 = 0x155c60;
const FLYING_SETUP: u32 = 0x155d80;
const READ_COMMAND: u32 = 0x16f570;
const ADVANCE: u32 = 0x16fe90;
const PLACE: u32 = 0x170fd0;
const LISTENER: u32 = 0x16ebf0;
const PREDICT: u32 = 0x3f450;
const UPDATE: u32 = 0x3f500;

/// Indirect camera callbacks are roots when the director no longer supplies
/// the indirect call site to the lifter.
pub const DIRECTOR_CALLS: &[u32] = &[
    PLAYER_SETUP,
    FLYING_SETUP,
    FIRST_PERSON,
    SCRIPTED,
    0x23cbb0,
    0x23d090,
    0x23de50,
];
pub const OBSERVER_CALLS: &[u32] = &[READ_COMMAND, ADVANCE, PLACE, LISTENER, PREDICT, UPDATE];

fn director_record(user: LocalUser) -> u32 {
    DIRECTORS + user.index() as u32 * DIRECTOR_STRIDE
}

fn camera_call(callback: u32, user: LocalUser, input: u32, output: u32) -> GuestCall {
    // At 1555fc the director calls [ebx-4a]. EBX holds the seat cursor
    // (1554da, 1556c9), with the camera state at ebx-46. EDI has
    // advanced past the command cleared by rep stosd at 15556e.
    let record = director_record(user);
    let state = record + CAMERA_STATE;
    GuestCall::new(callback)
        .reserve(FRAME)
        .eax(input)
        .ecx(state)
        .edx(output)
        .ebx(record + DIRECTOR_CURSOR)
        .esi(user.index() as u32)
        .edi(output + COMMAND_BYTES as u32)
        .args([state, input, output])
}

fn observer_record(user: LocalUser) -> u32 {
    OBSERVERS + user.index() as u32 * OBSERVER_STRIDE
}

fn f32_at(m: &dyn GuestMemory, address: u32) -> Result<f32, MemFault> {
    Ok(f32::from_bits(m.u32(address)?))
}

struct Frame<'a> {
    cx: &'a Cx,
}

impl Frame<'_> {
    fn call(&self, target: u32) -> GuestCall {
        GuestCall::new(target).reserve(FRAME)
    }

    fn camera_callback(&self, user: LocalUser) -> Result<u32, MemFault> {
        self.cx
            .read(|m| m.u32(director_record(user) + CAMERA_CALLBACK))
    }

    fn scratch(&self) -> (u32, u32) {
        let start = (self.cx.entry().esp & !7).wrapping_sub(FRAME);
        (start + 8, start + 8 + 0x2c)
    }
}

impl LocalSeats for Frame<'_> {
    type Error = EntryError;

    fn local_users(&self) -> Result<[u32; 4], EntryError> {
        Ok(self.cx.read(|m| -> Result<_, MemFault> {
            // The map is live across camera services, including frames that
            // precede the first tick.
            let globals = m.u32(guest_layout::global::PLAYER_GLOBALS.base)?;
            PlayerGlobals::LOCAL_USERS.read(m, globals)
        })?)
    }
}

impl DirectorServices for Frame<'_> {
    fn begin_director(&mut self, elapsed: f32) -> Result<(), EntryError> {
        Ok(self
            .cx
            .write(|m| m.set_u32(DIRECTOR_DT, elapsed.to_bits()))?)
    }

    fn begin_seat(&mut self, user: LocalUser) -> Result<DirectorSetup, EntryError> {
        Ok(self.cx.write(|m| -> Result<_, MemFault> {
            let record = director_record(user);
            let (input, _) = self.scratch();
            m.write(input, &[0; 0x2c])?;
            m.set_u16(record + DIRECTOR_CURSOR - 1, 0)?;
            m.set_u32(input, user.index() as u32)?;
            m.set_u32(input + 8, m.u32(DIRECTOR_DT)?)?;
            Ok(DirectorSetup::select(
                m.u32(DIRECTOR_MODE)?,
                m.u8(DIRECTOR_CHANGED)?,
            ))
        })?)
    }

    async fn setup(&mut self, user: LocalUser, setup: DirectorSetup) -> Result<(), EntryError> {
        let index = user.index() as u32;
        match setup {
            DirectorSetup::Player { changed } => {
                self.cx
                    .call(self.call(PLAYER_SETUP).ecx(index).eax(u32::from(changed)))
                    .await?;
            }
            DirectorSetup::Flying { changed } => {
                self.cx
                    .call(self.call(FLYING_SETUP).eax(index).ecx(u32::from(changed)))
                    .await?;
            }
            DirectorSetup::ResetFirstPerson => self.cx.write(|m| {
                let record = director_record(user);
                m.set_u32(record + CAMERA_STATE, 0)?;
                m.set_u32(record + CAMERA_STATE + 4, 0)?;
                m.set_u32(record + CAMERA_CALLBACK, FIRST_PERSON)?;
                m.set_u32(record + 0x10c, m.u32(ONE)?)?;
                m.set_u8(record + 0x108, 0)
            })?,
            DirectorSetup::Keep => {}
        }
        Ok(self.cx.write(|m| m.set_u8(DIRECTOR_CHANGED, 0))?)
    }

    fn camera_kind(&self, user: LocalUser) -> Result<CameraKind, EntryError> {
        Ok(match self.camera_callback(user)? {
            0 => CameraKind::Inactive,
            FIRST_PERSON => CameraKind::FirstPerson,
            SCRIPTED => CameraKind::Scripted,
            _ => CameraKind::Other,
        })
    }

    async fn command(
        &mut self,
        user: LocalUser,
        run_camera: bool,
    ) -> Result<Option<f32>, EntryError> {
        let (input, output) = self.scratch();
        self.cx.write(|m| m.write(output, &[0; COMMAND_BYTES]))?;
        if run_camera {
            let callback = self.camera_callback(user)?;
            self.cx
                .call(camera_call(callback, user, input, output))
                .await?;
        }
        Ok(self.cx.read(|m| -> Result<_, MemFault> {
            if m.u8(output)? & 1 != 0 {
                return Ok(Some(f32_at(m, output + COMMAND_DURATION as u32)?));
            }
            Ok(None)
        })?)
    }

    fn blend(&self, user: LocalUser) -> Result<f32, EntryError> {
        Ok(self
            .cx
            .read(|m| f32_at(m, director_record(user) + BLEND_REMAINING))?)
    }

    fn cut_threshold(&self) -> Result<f32, EntryError> {
        Ok(self.cx.read(|m| f32_at(m, CUT_THRESHOLD))?)
    }

    fn store_blend(&mut self, user: LocalUser, remaining: f32) -> Result<(), EntryError> {
        Ok(self
            .cx
            .write(|m| m.set_u32(director_record(user) + BLEND_REMAINING, remaining.to_bits()))?)
    }

    async fn submit(
        &mut self,
        user: LocalUser,
        transition: Option<CommandTransition>,
    ) -> Result<(), EntryError> {
        let at = director_record(user) + COMMAND;
        self.cx.write(|m| -> Result<(), MemFault> {
            let Some(transition) = transition else {
                return m.set_u32(at, m.u32(at)? & !1);
            };
            let mut command = [0; COMMAND_BYTES];
            m.read(self.scratch().1, &mut command)?;
            match transition {
                CommandTransition::Keep => {}
                CommandTransition::Cut => {
                    // Cut the two interpolation channels without touching
                    // their neighbours or the rest of the command.
                    command[0x8c] = 3;
                    command[0x8f] = 3;
                    command[0x94..0x98].fill(0);
                    command[0xa0..0xa4].fill(0);
                }
                CommandTransition::ExtendTo(seconds) => {
                    command[COMMAND_DURATION..COMMAND_DURATION + 4]
                        .copy_from_slice(&seconds.to_le_bytes());
                }
            }
            m.write(at, &command)
        })?;
        // 0x16f190 validates first, then gives the observer the pending
        // command. The first submission snaps the interpolation channels.
        self.cx.write(|m| command::validate(m, at))?;
        let observer = observer_record(user);
        self.cx.write(|m| -> Result<(), MemFault> {
            let first = m.u8(observer + HAS_COMMAND)? == 0;
            m.set_u32(observer + PENDING_COMMAND, at)?;
            m.set_u8(observer + HAS_RESULT, 0)?;
            if first {
                m.set_u8(observer + HAS_COMMAND, 1)?;
                m.set_u32(at + COMMAND_DURATION as u32, 0)?;
                m.set_u32(at, m.u32(at)? | SNAP_COMMAND)?;
                m.write(at + CHANNEL_DURATION as u32, &[0; 6 * 4])?;
            }
            Ok(())
        })?;
        Ok(())
    }
}

impl ObserverServices for Frame<'_> {
    fn begin_observer(&mut self, elapsed: f32) -> Result<(), EntryError> {
        Ok(self.cx.write(|m| {
            let step = f32_at(m, FRAME_SCALE)? * elapsed;
            m.set_u32(OBSERVER_DT, step.to_bits())
        })?)
    }

    async fn read_command(&mut self, user: LocalUser) -> Result<(), EntryError> {
        self.cx
            .write(|m| m.set_u8(observer_record(user) + HAS_RESULT, 1))?;
        self.cx
            .call(self.call(READ_COMMAND).args([user.index() as u32]))
            .await?;
        Ok(())
    }

    fn frame_step(&self) -> Result<(f32, f32), EntryError> {
        Ok(self
            .cx
            .read(|m| -> Result<_, MemFault> { Ok((f32_at(m, OBSERVER_DT)?, f32_at(m, ZERO)?)) })?)
    }

    async fn advance(&mut self, user: LocalUser) -> Result<(), EntryError> {
        self.cx
            .call(self.call(ADVANCE).edi(user.index() as u32))
            .await?;
        Ok(())
    }

    async fn place(&mut self, user: LocalUser) -> Result<(), EntryError> {
        self.cx
            .call(self.call(PLACE).args([user.index() as u32]))
            .await?;
        Ok(())
    }

    async fn listener(&mut self, user: LocalUser) -> Result<(), EntryError> {
        self.cx
            .call(self.call(LISTENER).eax(user.index() as u32))
            .await?;
        Ok(())
    }

    fn cluster(&self, user: LocalUser) -> Result<Option<i16>, EntryError> {
        use crate::visibility_setup::locate;
        self.cx.read(|m| {
            if m.u16(BSP_INDEX)? == u16::MAX {
                return Ok(None);
            }
            let position = observer_record(user) + POSITION;
            let point = [
                f32_at(m, position)?,
                f32_at(m, position + 4)?,
                f32_at(m, position + 8)?,
            ];
            let (_, cluster) = locate(m, point).unwrap_or_else(|reason| {
                panic!("observer cluster lookup failed: {}", reason.name())
            });
            Ok((cluster != u16::MAX).then_some(cluster as i16))
        })
    }

    fn resources_suspended(&self) -> Result<bool, EntryError> {
        Ok(self.cx.read(|m| -> Result<_, MemFault> {
            let state = m.u32(TIMED_STATE)?;
            Ok(state != 0 && m.u8(state.wrapping_add(5))? != 0)
        })?)
    }

    fn predict_resources(&self) -> Result<bool, EntryError> {
        Ok(self.cx.read(|m| m.u8(PREDICT_CLUSTER))? != 0)
    }

    async fn resources(&mut self, request: ResourceRequest) -> Result<(), EntryError> {
        let (target, cluster) = match request {
            ResourceRequest::Predict(cluster) => (PREDICT, cluster),
            ResourceRequest::Update(cluster) => (UPDATE, cluster.unwrap_or(-1)),
        };
        self.cx
            .call(self.call(target).eax(cluster as i32 as u32))
            .await?;
        Ok(())
    }

    fn finish_observer(&mut self) -> Result<(), EntryError> {
        Ok(self.cx.write(|m| m.set_u8(PREDICT_CLUSTER, 0))?)
    }
}

/// Retail's `camera_set` (`0x0016c2f0`) calls the director with 0 and the
/// observer with `0x38d1b717` (1e-4) at once. Both are async guest-calling
/// entries, which the synchronous script leaf cannot run, so the leaf queues
/// them: the next director entry runs `director(0.0)` before its own update
/// and the next observer entry runs `observer(1e-4)` before its own, both
/// before the frame reads the camera. Each pair keeps its order, but the
/// two entries are not interleaved as in retail.
static IMMEDIATE_DIRECTOR: AtomicBool = AtomicBool::new(false);
static IMMEDIATE_OBSERVER: AtomicBool = AtomicBool::new(false);
const IMMEDIATE_OBSERVER_DT: u32 = 0x38d1_b717;

pub fn queue_immediate() {
    IMMEDIATE_DIRECTOR.store(true, Ordering::SeqCst);
    IMMEDIATE_OBSERVER.store(true, Ordering::SeqCst);
}

pub async fn director(cx: Cx) -> EntryResult {
    if IMMEDIATE_DIRECTOR.swap(false, Ordering::SeqCst) {
        camera::director(&mut Frame { cx: &cx }, 0.0).await?;
    }
    camera::director(&mut Frame { cx: &cx }, f32::from_bits(cx.arg(0)?)).await?;
    Ok(Ret::new(0, 4))
}

pub async fn observer(cx: Cx) -> EntryResult {
    if IMMEDIATE_OBSERVER.swap(false, Ordering::SeqCst) {
        camera::observer(&mut Frame { cx: &cx }, f32::from_bits(IMMEDIATE_OBSERVER_DT)).await?;
    }
    camera::observer(&mut Frame { cx: &cx }, f32::from_bits(cx.arg(0)?)).await?;
    Ok(Ret::new(0, 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vehicle_camera_receives_the_director_cursor_for_each_local_user() {
        for (index, user) in LocalUser::ALL.into_iter().enumerate() {
            let cursor = 0x4e8c9a + index as u32 * 0x140;
            let call = camera_call(0x23cbb0, user, 0x8000, 0x802c);
            assert_eq!(call.ebx, Some(cursor));
            assert_eq!(call.esi, Some(index as u32));
            assert_eq!(call.edi, Some(0x80d8));
            assert_eq!(call.eax, Some(0x8000));
            assert_eq!(call.ecx, Some(cursor - 0x46));
            assert_eq!(call.edx, Some(0x802c));
            assert_eq!(call.args.as_slice(), &[cursor - 0x46, 0x8000, 0x802c]);
        }
    }
}
