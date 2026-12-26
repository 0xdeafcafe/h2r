//! What a drawn object tells its shader, as the program's `GraphObject`
//! holds it (`graph.wgsl`).

/// One object's block. The colours are in the values the game's textures
/// hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectBlock {
    /// The camera, in the world.
    pub eye: [f32; 3],
    pub seconds: f32,
    /// The light from everywhere but the main light: its mean, then how it
    /// grows along x, y and z.
    pub light: [[f32; 3]; 4],
    /// The way to the main light, one unit long.
    pub key_direction: [f32; 3],
    pub key_colour: [f32; 3],
    /// Primary to quaternary.
    pub colours: [[f32; 3]; 4],
    /// 1 whole, 0 dead.
    pub health: f32,
    /// 1 full, 0 down.
    pub shield: f32,
    /// The functions the program asks for ([`super::Program::functions`]),
    /// in its order.
    pub functions: [f32; super::MAX_FUNCTIONS],
}

impl Default for ObjectBlock {
    /// An unhurt object in a plain room, lit from above and to one side:
    /// what a preview starts from.
    fn default() -> Self {
        Self {
            eye: [3.0, 0.0, 0.0],
            seconds: 0.0,
            light: [[0.35; 3], [0.0; 3], [0.0; 3], [0.15; 3]],
            key_direction: [0.6, 0.48, 0.64],
            key_colour: [0.8; 3],
            colours: [[1.0; 3]; 4],
            health: 1.0,
            shield: 1.0,
            functions: [0.0; super::MAX_FUNCTIONS],
        }
    }
}

impl ObjectBlock {
    pub const SIZE: usize = 224;

    /// The block as the buffer holds it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut rows: Vec<[f32; 4]> = Vec::with_capacity(Self::SIZE / 16);
        let wide = |[x, y, z]: [f32; 3], w: f32| [x, y, z, w];
        rows.push(wide(self.eye, self.seconds));
        rows.extend(self.light.map(|c| wide(c, 0.0)));
        rows.push(wide(self.key_direction, 0.0));
        rows.push(wide(self.key_colour, 0.0));
        rows.extend(self.colours.map(|c| wide(c, 1.0)));
        rows.push([self.health, self.shield, 0.0, 0.0]);
        for four in self.functions.chunks(4) {
            let mut row = [0.0; 4];
            row[..four.len()].copy_from_slice(four);
            rows.push(row);
        }
        rows.iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }
}
