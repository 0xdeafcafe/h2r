//! Publish the full-screen notice consumed by the back-buffer blit.

/// Packed pairs of signed pixel coordinates, in display order.
#[derive(Clone, Copy)]
pub struct Bounds {
    pub top_left: u32,
    pub bottom_right: u32,
}

pub trait Display {
    type Error;

    fn select_image(&mut self, image: u32) -> Result<(), Self::Error>;
    fn requested_scale(&mut self) -> Result<i32, Self::Error>;
    fn set_bounds(&mut self, bounds: Bounds) -> Result<(), Self::Error>;
    fn set_scale(&mut self, scale: i32) -> Result<(), Self::Error>;
}

/// Snapshot both corners before selecting the image. The scale may alias
/// the image slot, so sample it only after publishing the image.
pub fn publish<D: Display>(display: &mut D, image: u32, bounds: Bounds) -> Result<(), D::Error> {
    display.select_image(image)?;
    let scale = display.requested_scale()?;
    display.set_bounds(bounds)?;
    display.set_scale(scale)
}
