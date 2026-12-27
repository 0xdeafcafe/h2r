//! The palettes a level is filled from: Rocks, Trees and plants, Animals,
//! Human, Covenant, Forerunner, Flood, Vehicles, Weapons, Lights and effects
//! (docs/apps/studio/level-palettes.md).
//!
//! Two sources go in. The tags a map can place, as [`Evidence`]: [`sort`]
//! reads what the tag is, then its model's materials, and its path last. And
//! a level's own geometry: [`loose`] finds the rocks and plants that stand
//! in it as separate objects. [`Catalogue`] holds both, each thing once with
//! every map it is in. A thing with no palette is kept, with the reason.
//!
//! No file access here: the caller decodes the maps.

pub mod browse;
pub mod catalogue;
pub mod evidence;
pub mod footing;
pub mod loose;
pub mod maker;
pub mod names;
pub mod shelf;
pub mod sort;
pub mod text;

pub use browse::{Filter, Route, Similar, Within};
pub use catalogue::{Catalogue, Entry, Source, Spot};
pub use evidence::{Evidence, Kind, Moves, Need, Team};
pub use footing::Footing;
pub use loose::{Loose, Stands, Subject, loose};
pub use maker::Look;
pub use shelf::Shelf;
pub use sort::{Aside, Palette, Place, Sorted, sort};
/// What a level's own rock is cut by, to be stood in another level.
pub use structure_pack::Recipe;
pub use text::Show;
