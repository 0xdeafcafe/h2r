//! The yes/no traits a game engine reports by flag number.

/// The one flag the Juggernaut and Slayer engines have set.
const JUGGERNAUT_AND_SLAYER_FLAG: u32 = 1;

/// Whether the Juggernaut or Slayer engine has `flag` set.
pub fn juggernaut_and_slayer_have_flag(flag: u32) -> bool {
    flag == JUGGERNAUT_AND_SLAYER_FLAG
}
