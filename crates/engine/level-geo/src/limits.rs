//! The counts a level's geometry may reach (docs/engine/wide-geometry.md,
//! "Rules and limits"). [`GeoLimits::RETAIL`] is what the guest's packed
//! fields and pools hold; a wide map names its own in its `wgeo` tag.
//! Nothing in this crate writes a retail number in place: readers take
//! their bounds from a `GeoLimits`.

/// The most of each element a level holds. Every field is a count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GeoLimits {
    /// Vertices in one render section. Retail: `0x10000`, as every index is
    /// a `u16` below the section's vertex count (`tags::geometry::Section`'s
    /// `indices: Vec<u16>`, crates/formats/tags/src/geometry.rs 685-700;
    /// `decode_section` refuses an index past the streams).
    pub section_vertices: u32,
    /// Largest first index or index count a part or subpart of one render
    /// section names. Retail: `0xffff`, the `u16` `first_index` (+6) and
    /// `index_count` (+8) of `tags::geometry::Part`
    /// (crates/formats/tags/src/geometry.rs 504-520).
    pub section_indices: u32,
    /// Parts in one render section. Retail: `0x10000`, as a subpart names its
    /// part with a `u16` (`tags::geometry::Subpart::part`, +6) and
    /// `tags::geometry::Section::parts` holds them in index order
    /// (crates/formats/tags/src/geometry.rs 504-520, 685-700).
    pub section_parts: u32,
    /// Collision surfaces in one BSP. Retail: `0x8000`, the largest index a
    /// flagged `u16` holds (`MAX_FLAGGED`, crates/games/h1-convert/src/collision.rs
    /// 15-42, which narrows "surfaces" to it).
    pub surfaces: u32,
    /// Collision planes in one BSP. Retail: `0x8000`, as surfaces: a surface's
    /// plane is a flagged `u16` (`flagged`, crates/games/h1-convert/src/collision.rs
    /// 15-42).
    pub planes: u32,
    /// Collision edges in one BSP. Retail: `0xffff`, a plain `u16` index with
    /// `0xffff` none (`index16`, crates/games/h1-convert/src/collision.rs 15-42).
    pub edges: u32,
    /// Collision vertices in one BSP. Retail: `0xffff`, a plain `u16` index
    /// with `0xffff` none (`index16`, crates/games/h1-convert/src/collision.rs
    /// 15-42).
    pub vertices: u32,
    /// Clusters in one structure. Retail: `0x200`, the guest's visible-cluster
    /// bits (`Limits::CLUSTERS`, crates/engine/scene-extract/src/visibility/flood.rs
    /// 41-57 and below). A wide map keeps it at or under 32,767 while a lifted
    /// function reads a location's `i16` cluster.
    pub clusters: u32,
    /// Portals in one structure. Retail: `0x200`, the 16-word open-portal mask
    /// (E `0x00210df7`; `MAX_PORTALS`, crates/games/h1-convert/src/clusters.rs).
    pub portals: u32,
    /// Clusters one view's portal flood reaches. Retail: `128`, the region
    /// list (`MAX_REGIONS`, crates/engine/scene-extract/src/visibility/flood.rs
    /// 41-57).
    pub visible_clusters: u32,
}

impl GeoLimits {
    /// What retail's packed fields and pools hold.
    pub const RETAIL: Self = Self {
        section_vertices: 0x1_0000,
        section_indices: 0xffff,
        section_parts: 0x1_0000,
        surfaces: 0x8000,
        planes: 0x8000,
        edges: 0xffff,
        vertices: 0xffff,
        clusters: 0x200,
        portals: 0x200,
        visible_clusters: 128,
    };
}

impl Default for GeoLimits {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// The `wgeo` blocks this build has a Rust reader for
/// (docs/engine/wide-geometry.md, "Admission"). A map whose `wgeo` tag
/// places a block with no reader here is refused at load
/// (`wgeo::Root::admit`), so no map loads half wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GeoCaps {
    /// Render sections from the `render` block.
    pub render: bool,
    /// The structure's collision BSPs, and its instanced geometry
    /// definitions', from a `collision` block: the queries, the volume
    /// search and its records answer a wide BSP, and the loader installs
    /// the block.
    pub collision: bool,
    /// The Rust readers of a wide hit's ids, which replace the lifted
    /// readers of a hit record's leaf, surface and plane words. A
    /// `collision` block needs them as well
    /// (docs/engine/wide-geometry.md, "Admission").
    pub hit_readers: bool,
    /// Havok on the wide collidables: the key pass `0x1eece0` and the child
    /// getter `0x1ef950` answer type 7 keys ([`crate::physics`]) from the
    /// installed level and never run their lifted bodies on a wide map. A
    /// `collision` block needs it as well: its guest BSPs are empty, so
    /// the level shape has nothing else to collide with
    /// (docs/engine/wide-geometry.md, "Admission").
    pub physics: bool,
    /// The readers of a collision plane by guest address answer a wide BSP:
    /// the object portal sphere test `0x14a370`
    /// (`engine::sim_physics::spatial::portal`) reads a portal's plane from
    /// the structure collision BSP's plane array (`bsp + 0xc`), which a
    /// wide `sbsp` keeps empty, so it takes the plane from the installed
    /// wide BSP the header names. A `collision` block needs it as well (docs/engine/wide-geometry.md, "What reads the
    /// emptied collision").
    pub guest_planes: bool,
    /// Decals built on wide surfaces.
    pub decals: bool,
    /// The lightmap sample under a wide hit: the structure hit `0x14ac60`
    /// (`engine::sim_lightmap::object::ray`) finds the triangle through the
    /// `lit` block's leaf run ([`crate::lit`]) and the section the
    /// lightmap store holds for the owner. A `lit` block needs it, and the
    /// hit readers (docs/engine/wide-geometry.md, "Lightmap leaf runs").
    pub lit: bool,
}

impl GeoCaps {
    /// What this build reads: the render block, and the collision block's
    /// queries and loader. A map that places a collision block is still
    /// refused: its hit readers and its physics are built and not yet
    /// checked against the game.
    pub const BUILT: Self = Self {
        render: true,
        collision: true,
        // Built (`sim_hit_readers`), off until their differentials against
        // `0x10cf80` and `0x1fa3a0` have run.
        hit_readers: false,
        // Built (`sim_collision_bridge::mopp::wide_keys`), off until the
        // disc polygon sweep has run and a wide twin's program keys type 7
        // and stands a body in a game (docs/engine/wide-geometry.md, W4).
        physics: false,
        // Built (the portal sphere test `0x14a370`'s wide arm), off until its
        // test has run.
        guest_planes: false,
        // Built (`sim_bridge::sim_decal_build::world::Wide`), off until its
        // tests have run and a decal lands on a wide twin in a game.
        decals: false,
        // Built (`engine::sim_lightmap::object::ray`'s wide arm), off until
        // its tests have run.
        lit: false,
    };
}
