//! The frame's director and observer walk the four local seats in order.
//! A camera service may change the mapping, so each seat reads it at use.

use std::future::Future;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalUser(usize);

impl LocalUser {
    pub const ALL: [Self; 4] = [Self(0), Self(1), Self(2), Self(3)];

    pub fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DirectorSetup {
    Player { changed: u8 },
    Flying { changed: u8 },
    ResetFirstPerson,
    Keep,
}

impl DirectorSetup {
    pub fn select(mode: u32, changed: u8) -> Self {
        match mode {
            0 | 1 => Self::Player { changed },
            2 => Self::Flying { changed },
            4 if changed != 0 => Self::ResetFirstPerson,
            _ => Self::Keep,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CommandTransition {
    Keep,
    Cut,
    ExtendTo(f32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CameraKind {
    Inactive,
    FirstPerson,
    Scripted,
    Other,
}

pub trait LocalSeats {
    type Error;
    fn local_users(&self) -> Result<[u32; 4], Self::Error>;
}

fn mapped(users: [u32; 4], user: LocalUser) -> bool {
    users[user.index()] != u32::MAX
}

pub trait DirectorServices: LocalSeats {
    fn begin_director(&mut self, elapsed: f32) -> Result<(), Self::Error>;
    fn begin_seat(&mut self, user: LocalUser) -> Result<DirectorSetup, Self::Error>;
    fn setup(
        &mut self,
        user: LocalUser,
        setup: DirectorSetup,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn camera_kind(&self, user: LocalUser) -> Result<CameraKind, Self::Error>;
    fn command(
        &mut self,
        user: LocalUser,
        run_camera: bool,
    ) -> impl Future<Output = Result<Option<f32>, Self::Error>> + Send;
    fn blend(&self, user: LocalUser) -> Result<f32, Self::Error>;
    fn cut_threshold(&self) -> Result<f32, Self::Error>;
    fn store_blend(&mut self, user: LocalUser, remaining: f32) -> Result<(), Self::Error>;
    fn submit(
        &mut self,
        user: LocalUser,
        transition: Option<CommandTransition>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Frame-rate update of the director. A scripted camera runs only for the
/// first mapped user, and it resolves that user again after mode setup.
pub async fn director<H: DirectorServices + Send>(
    host: &mut H,
    elapsed: f32,
) -> Result<(), H::Error> {
    host.begin_director(elapsed)?;
    for user in LocalUser::ALL {
        if !mapped(host.local_users()?, user) {
            continue;
        }
        let setup = host.begin_seat(user)?;
        host.setup(user, setup).await?;
        let run_camera = match host.camera_kind(user)? {
            CameraKind::Inactive => false,
            CameraKind::Scripted => {
                let users = host.local_users()?;
                LocalUser::ALL.into_iter().find(|&seat| mapped(users, seat)) == Some(user)
            }
            CameraKind::FirstPerson | CameraKind::Other => true,
        };
        let transition = match host.command(user, run_camera).await? {
            Some(duration) => {
                let blend = host.blend(user)?;
                let mut transition = CommandTransition::Keep;
                if blend != 0.0 {
                    let mut remaining = blend;
                    if host.cut_threshold()? > blend
                        && host.camera_kind(user)? == CameraKind::FirstPerson
                    {
                        transition = CommandTransition::Cut;
                        remaining = 0.0;
                    } else if duration.partial_cmp(&blend) != Some(std::cmp::Ordering::Greater) {
                        // An unordered comparison follows the extension path.
                        transition = CommandTransition::ExtendTo(blend);
                    }
                    let next = remaining - elapsed;
                    host.store_blend(user, if next < 0.0 { 0.0 } else { next })?;
                }
                Some(transition)
            }
            None => None,
        };
        host.submit(user, transition).await?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceRequest {
    Predict(i16),
    Update(Option<i16>),
}

pub trait ObserverServices: LocalSeats {
    fn begin_observer(&mut self, elapsed: f32) -> Result<(), Self::Error>;
    fn read_command(
        &mut self,
        user: LocalUser,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn frame_step(&self) -> Result<(f32, f32), Self::Error>;
    fn advance(&mut self, user: LocalUser) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn place(&mut self, user: LocalUser) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn listener(&mut self, user: LocalUser)
    -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn cluster(
        &mut self,
        user: LocalUser,
    ) -> impl Future<Output = Result<Option<i16>, Self::Error>> + Send;
    fn resources_suspended(&self) -> Result<bool, Self::Error>;
    fn predict_resources(&self) -> Result<bool, Self::Error>;
    fn resources(
        &mut self,
        request: ResourceRequest,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn finish_observer(&mut self) -> Result<(), Self::Error>;
}

/// Process the command, smoothing, placement, sound listener, and resource
/// request for each mapped seat. The frame's prediction latch is consumed
/// even on frames with no mapped seats.
pub async fn observer<H: ObserverServices + Send>(
    host: &mut H,
    elapsed: f32,
) -> Result<(), H::Error> {
    host.begin_observer(elapsed)?;
    for user in LocalUser::ALL {
        if !mapped(host.local_users()?, user) {
            continue;
        }
        host.read_command(user).await?;
        let (step, zero) = host.frame_step()?;
        if step != zero {
            host.advance(user).await?;
        }
        host.place(user).await?;
        host.listener(user).await?;
        let cluster = host.cluster(user).await?;
        if host.resources_suspended()? {
            continue;
        }
        let request = if host.predict_resources()? {
            let Some(cluster) = cluster else { continue };
            ResourceRequest::Predict(cluster)
        } else {
            ResourceRequest::Update(cluster)
        };
        host.resources(request).await?;
    }
    host.finish_observer()
}
