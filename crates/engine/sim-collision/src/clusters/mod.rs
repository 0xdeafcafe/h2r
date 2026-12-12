//! The structure's clusters: the portal-graph flood, the object spatial
//! visit and the leaf-to-cluster table (docs/engine/sim-collision/sim-rewrite-collision.md).

pub mod flood;
pub mod objects;
pub mod structure;

pub use flood::{Flood, FloodQuery, Topology, TopologyKey};
pub use objects::{Visit, VisitQuery};
pub use structure::{LeafTable, Structure, TableVersion};
