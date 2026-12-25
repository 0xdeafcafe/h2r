//! Havok callbacks that are still invoked through the guest calling convention.
mod collections;
mod constraints;
mod convex;
mod havok_broadphase;
mod havok_clock;
mod havok_console;
mod havok_debug_writer;
mod havok_hinge;
mod havok_io;
mod havok_limited_hinge;
mod havok_math;
mod havok_memory;
mod havok_prismatic;
mod havok_stdio;
mod havok_stiff_spring;
mod islands;
mod joint_frames;
mod listeners;
mod shape_math;
mod shapes;
mod sphere_contacts;
mod sphere_geometry;
mod streams;
mod world;
mod world_queries;
mod world_setup;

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
    Family {
        feature: "host:havok_sphere_contacts",
        name: "Havok sphere and welded contacts",
        sites: &sphere_contacts::SITES,
        callees: &sphere_contacts::CALLEES,
        references: &sphere_contacts::REFERENCES,
    },
    Family {
        feature: "host:havok_shape_queries",
        name: "Havok shape queries",
        sites: &world_queries::SITES,
        callees: &world_queries::CALLEES,
        references: &world_queries::REFERENCES,
    },
    Family {
        feature: "host:havok_sphere_geometry",
        name: "Havok sphere geometry",
        sites: &sphere_geometry::SITES,
        callees: &sphere_geometry::CALLEES,
        references: &sphere_geometry::REFERENCES,
    },
    Family {
        feature: "host:havok_world_setup",
        name: "Havok world setup",
        sites: &world_setup::SITES,
        callees: &world_setup::CALLEES,
        references: &world_setup::REFERENCES,
    },
    Family {
        feature: "host:havok_io",
        name: "Havok output and monitor streams",
        sites: &havok_io::SITES,
        callees: &havok_io::CALLEES,
        references: &havok_io::REFERENCES,
    },
    Family {
        feature: "host:havok_math",
        name: "Havok transform and rotation math",
        sites: &havok_math::SITES,
        callees: &havok_math::CALLEES,
        references: &havok_math::REFERENCES,
    },
    Family {
        feature: "host:havok_memory",
        name: "Havok allocator and stack areas",
        sites: &havok_memory::SITES,
        callees: &havok_memory::CALLEES,
        references: &havok_memory::REFERENCES,
    },
    Family {
        feature: "host:havok_stiff_spring",
        name: "Havok stiff spring joints",
        sites: &havok_stiff_spring::SITES,
        callees: &havok_stiff_spring::CALLEES,
        references: &havok_stiff_spring::REFERENCES,
    },
    Family {
        feature: "host:havok_hinge",
        name: "Havok hinge joints",
        sites: &havok_hinge::SITES,
        callees: &havok_hinge::CALLEES,
        references: &havok_hinge::REFERENCES,
    },
    Family {
        feature: "host:havok_broadphase",
        name: "Havok broad-phase handler lifetime",
        sites: &havok_broadphase::SITES,
        callees: &[],
        references: &[],
    },
    Family {
        feature: "host:havok_prismatic",
        name: "Havok prismatic joints",
        sites: &havok_prismatic::SITES,
        callees: &havok_prismatic::CALLEES,
        references: &havok_prismatic::REFERENCES,
    },
    Family {
        feature: "host:havok_limited_hinge",
        name: "Havok limited hinge joints",
        sites: &havok_limited_hinge::SITES,
        callees: &havok_limited_hinge::CALLEES,
        references: &havok_limited_hinge::REFERENCES,
    },
    Family {
        feature: "host:havok_clock",
        name: "Havok system clock",
        sites: &havok_clock::SITES,
        callees: &havok_clock::CALLEES,
        references: &havok_clock::REFERENCES,
    },
    Family {
        feature: "host:havok_stdio",
        name: "Havok standard I/O",
        sites: &havok_stdio::SITES,
        callees: &havok_stdio::CALLEES,
        references: &havok_stdio::REFERENCES,
    },
    Family {
        feature: "host:havok_console",
        name: "Havok default console",
        sites: &havok_console::SITES,
        callees: &havok_console::CALLEES,
        references: &havok_console::REFERENCES,
    },
    Family {
        feature: "host:havok_debug_writer",
        name: "Havok debug writer",
        sites: &havok_debug_writer::SITES,
        callees: &havok_debug_writer::CALLEES,
        references: &havok_debug_writer::REFERENCES,
    },
];
