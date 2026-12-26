//! The vertices of a screen-space quad.

/// Four vertices of five words each.
pub const QUAD_WORDS: u32 = 20;

/// A caller's vertices and the buffer they go to.
pub trait QuadVertices {
    type Error;
    /// Copy the word `at` words from where each starts; the one `next`
    /// words from there follows.
    fn copy_word(&mut self, at: i32, next: i32) -> Result<(), Self::Error>;
}

/// Fill the buffer with the caller's quad, from its first word upwards or
/// downwards in memory. Always succeeds unless memory does not.
pub fn build_vertices<Q: QuadVertices>(quad: &mut Q, descending: bool) -> Result<bool, Q::Error> {
    let step = if descending { -1 } else { 1 };
    for word in 0..QUAD_WORDS as i32 {
        quad.copy_word(word * step, (word + 1) * step)?;
    }
    Ok(true)
}
