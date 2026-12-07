use crate::{Error, GuestMemory, Result, Storage, Xapi, memory};

pub const LAUNCH_DATA_SIZE: usize = 3072;

/// ERROR_NOT_SUPPORTED: what XLaunchNewImageA returns to a game whose
/// dashboard request the host answered in place ([`Xapi::on_dashboard`]).
pub const DASHBOARD_REFUSED: u32 = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchRequest {
    /// None means dashboard; the host runner decides how to fulfill it.
    pub path: Option<String>,
    pub data: Option<Box<[u8; LAUNCH_DATA_SIZE]>>,
}

impl<StorageBackend: Storage> Xapi<StorageBackend> {
    /// Queue the host transition for XLaunchNewImageA (0x002d07f2).
    /// Incoming XGetLaunchInfo (0x002d0915) remains generated over LaunchDataPage.
    pub fn launch_new_image(
        &mut self,
        memory: &impl GuestMemory,
        path_address: u32,
        data_address: u32,
    ) -> Result<()> {
        if self.launch_request.is_some() {
            return Err(Error::Win32(170));
        }
        let path = if path_address == 0 {
            None
        } else {
            let path = memory::ansi(memory, path_address, 260)?;
            if path.is_empty() {
                return Err(Error::INVALID_PARAMETER);
            }
            Some(path)
        };
        let data = if data_address == 0 {
            None
        } else {
            Some(Box::new(memory::read(memory, data_address)?))
        };
        self.launch_request = Some(LaunchRequest { path, data });
        Ok(())
    }

    /// Answer every dashboard request (null path) in place instead of
    /// stopping the guest: `hook` is called with the request, and
    /// XLaunchNewImageA then returns [`DASHBOARD_REFUSED`] to its caller, so
    /// the game stays in the menu it was in. Requests that name an image
    /// still stop for the runner ([`Xapi::take_launch_request`]).
    pub fn on_dashboard(&mut self, hook: impl FnMut(&LaunchRequest) + Send + 'static) {
        self.dashboard = Some(Box::new(hook));
    }

    /// Hands a queued dashboard request to the hook; true when it did, and
    /// the request is consumed.
    pub(crate) fn answer_dashboard(&mut self) -> bool {
        let Some(hook) = self.dashboard.as_mut() else { return false };
        if !self.launch_request.as_ref().is_some_and(|r| r.path.is_none()) {
            return false;
        }
        let request = self.launch_request.take().expect("checked above");
        hook(&request);
        true
    }

    /// Runner consumes this after Outcome::Launch, then stops/reloads the guest.
    /// Never continue at the original return PC after accepting a launch.
    pub fn take_launch_request(&mut self) -> Option<LaunchRequest> {
        self.launch_request.take()
    }
}
