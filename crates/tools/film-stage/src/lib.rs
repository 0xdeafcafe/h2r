//! One moment of a short film as plain data, and what can be worked out of
//! it without a screen (docs/tools/film-stage/film-stage.md).
//!
//! ```text
//!  film document ─(at a time)─> Moment ─┬─> film-view: a picture of any size
//!                                       └─> Bodies: what is under the mouse,
//!                                           where a dragged prop would stand
//! ```
//!
//! Lengths are the game's world units (one is ten feet, 3.048 m), z is up,
//! angles are degrees. A thing that faces 0 faces +x, and 90 faces +y.
//! Everything of a moment is on the stage: a level is moved under it.

pub mod body;
pub mod face;
pub mod lens;
pub mod light;
pub mod math;
pub mod moment;
pub mod pick;

pub use body::{Bone, Bones, Tip};
pub use lens::View;
pub use moment::{
    Ambient, Backdrop, BonePose, BoneTurn, Camera, Doing, Expression, Fade, Focus, Hand, Id, Layer, Light, LightKind, Look, Moment,
    Mouth, Part, Person, Prop, Reach, Shake, Target,
};
pub use pick::{Bodies, Hit, Solid, What};
