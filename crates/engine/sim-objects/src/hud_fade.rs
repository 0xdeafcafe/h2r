//! Selection of the HUD fade value for a local output user.

/// Which fade value an output user reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeSource {
    User(u8),
    Unassigned,
    OutsideLocalUsers,
}

/// The four local users each have a fade value. Other indices take the
/// default full-opacity value.
pub fn source_for_output_user(user: i32) -> FadeSource {
    if user < 0 {
        FadeSource::Unassigned
    } else if user >= crate::hud_aux::USERS as i32 {
        FadeSource::OutsideLocalUsers
    } else {
        FadeSource::User(user as u8)
    }
}
