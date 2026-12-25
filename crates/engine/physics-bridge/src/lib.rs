//! Havok callbacks that are still invoked through the guest calling convention.
mod collections;
mod constraints;
mod convex;
mod islands;
mod listeners;
mod shape_math;
mod shapes;
mod streams;
mod world;

#[cfg(test)]
use callback_tests as harness;
use guest_callback::site::{self as callback_abi, Family};

pub static FAMILIES: &[Family] = &[
    Family {
        feature: "host:havok_convex_shape",
        name: "Havok convex shapes",
        sites: &convex::SITES,
        callees: &convex::CALLEES,
        references: &convex::REFERENCES,
    },
    Family {
        feature: "host:havok_simulation_island",
        name: "Havok simulation island",
        sites: &islands::SITES,
        callees: &islands::CALLEES,
        references: &islands::REFERENCES,
    },
    Family {
        feature: "host:havok_world_listeners",
        name: "Havok world listeners",
        sites: &listeners::SITES,
        callees: &listeners::CALLEES,
        references: &listeners::REFERENCES,
    },
    Family {
        feature: "host:havok_stream_reader",
        name: "Havok stream reader",
        sites: &streams::SITES,
        callees: &streams::CALLEES,
        references: &streams::REFERENCES,
    },
    Family {
        feature: "host:havok_collections",
        name: "Havok collections and collision filters",
        sites: &collections::SITES,
        callees: &collections::CALLEES,
        references: &collections::REFERENCES,
    },
    Family {
        feature: "host:havok_constraints",
        name: "Havok constraints and contacts",
        sites: &constraints::SITES,
        callees: &constraints::CALLEES,
        references: &constraints::REFERENCES,
    },
    Family {
        feature: "host:havok_shapes",
        name: "Havok primitive shapes",
        sites: &shapes::SITES,
        callees: &shapes::CALLEES,
        references: &shapes::REFERENCES,
    },
    Family {
        feature: "host:havok_world_objects",
        name: "Havok world objects",
        sites: &world::SITES,
        callees: &world::CALLEES,
        references: &world::REFERENCES,
    },
];
