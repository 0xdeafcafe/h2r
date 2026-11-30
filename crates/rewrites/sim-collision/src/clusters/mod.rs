//! The structure's clusters: the portal-graph flood, the object spatial
//! visit and the leaf-to-cluster table (docs/rewrites/sim-collision/sim-rewrite-collision.md).

#[cfg(feature = "runtime-glue")]
pub mod abi;
#[cfg(feature = "runtime-glue")]
pub mod cluster;
pub mod flood;
pub mod objects;
pub mod structure;
#[cfg(feature = "runtime-glue")]
pub mod topology;

pub use flood::{Flood, FloodQuery, Topology, TopologyKey};
pub use objects::{Visit, VisitQuery};
pub use structure::{LeafTable, Structure, TableVersion};
