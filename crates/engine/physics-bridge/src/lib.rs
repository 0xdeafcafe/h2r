//! Havok callbacks that are still invoked through the guest calling convention.
mod convex;
mod islands;
mod listeners;
mod streams;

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
];
