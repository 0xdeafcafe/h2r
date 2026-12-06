//! Geometry shared by the player BSP switch and script volume queries.

/// The matrix for a volume's local axes and origin.
pub fn axes(up: [u32; 3], forward: [u32; 3], position: [u32; 3], one: u32) -> [u32; 13] {
    let [fx, fy, fz] = forward.map(f32::from_bits);
    let [ux, uy, uz] = up.map(f32::from_bits);
    [
        one,
        forward[0],
        forward[1],
        forward[2],
        (fz * uy - uz * fy).to_bits(),
        (uz * fx - fz * ux).to_bits(),
        (fy * ux - fx * uy).to_bits(),
        up[0],
        up[1],
        up[2],
        position[0],
        position[1],
        position[2],
    ]
}

/// Test the centre against the box in its own axes, with strict bounds.
pub fn contains(matrix: [u32; 13], extents: [f32; 3], centre: [f32; 3], one: f32) -> bool {
    let t = matrix.map(f32::from_bits);
    let scale = t[0];
    if scale == 0.0 {
        return false;
    }
    let mut d = [centre[0] - t[10], centre[1] - t[11], centre[2] - t[12]];
    if scale != one {
        let inverse = one / scale;
        d = d.map(|v| inverse * v);
    }
    (0..3).all(|axis| {
        let base = 1 + 3 * axis;
        let v = (t[base + 2] * d[2] + t[base + 1] * d[1]) + t[base] * d[0];
        v > 0.0 && extents[axis] > v
    })
}
