//! Physical controller input shared by the game and the front end.

#[derive(Clone, Copy)]
pub enum Pad {
    Local(u32),
    Shared,
}

pub trait Controllers {
    type Error;

    fn connected(&mut self, slot: u32, already_down: bool) -> Result<bool, Self::Error>;
    fn button(&mut self, pad: Pad, button: u32) -> Result<bool, Self::Error>;
}

/// A shared pad supplies every connected controller's button state. Keep
/// sampling all four ports even after a hit, including repeated shared reads.
pub fn any_button_down<T: Controllers>(
    input: &mut T,
    shared: bool,
    button: u32,
) -> Result<bool, T::Error> {
    let mut down = false;
    for slot in 0..4 {
        if input.connected(slot, down)? {
            let pad = if shared {
                Pad::Shared
            } else {
                Pad::Local(slot)
            };
            down |= input.button(pad, button)?;
        }
    }
    Ok(down)
}
