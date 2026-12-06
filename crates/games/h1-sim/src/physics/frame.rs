//! `0x81900` (**E**): the body frame the staged path works in.

use h1_contract::physics::phys::Phys;

use super::matrix::Matrix;
use super::{Pose, ld, st};

/// The frame `0x81900` fills (`0x3c` bytes on the stack of `0x84d40`): the
/// object's handle (`+0x00`), its `phys` (`+0x04`) and the matrix of the
/// model's origin (`+0x08`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub handle: u32,
    pub matrix: Matrix,
}

impl Frame {
    /// `0x81900` for an object with no parent: the vehicle update
    /// `0x39450` skips an object whose parent (`+0xcc`) is set, so the
    /// parent branches of `0x8ba10` and `0x8b970` never reach the step.
    ///
    /// Forward and up are the object's (`0x8b970`); left is `up x forward`,
    /// each component one rounding; the position is the object's (the
    /// centre of mass, `0x8ba10`) moved by the centre of mass negated
    /// through the matrix (`0xb5ea0`), so the matrix places the model's
    /// origin.
    pub fn new(handle: u32, pose: &Pose, phys: &Phys) -> Frame {
        let f = pose.forward.map(ld);
        let u = pose.up.map(ld);
        let left = [st(u[1] * f[2] - u[2] * f[1]), st(f[0] * u[2] - f[2] * u[0]), st(f[1] * u[0] - f[0] * u[1])];
        let mut matrix = Matrix {
            scale: 1.0,
            rotation: [
                pose.forward[0],
                pose.forward[1],
                pose.forward[2],
                left[0],
                left[1],
                left[2],
                pose.up[0],
                pose.up[1],
                pose.up[2],
            ],
            position: pose.position,
        };
        matrix.position = matrix.transform(phys.center_of_mass.map(|c| -c));
        Frame { handle, matrix }
    }
}
