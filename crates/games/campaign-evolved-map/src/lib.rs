//! Halo: Campaign Evolved (Unreal Engine 5, project `Meteorite`) container
//! reader: the IoStore `.utoc`/`.ucas` pairs and the legacy `.pak` files of
//! the game's install.
//!
//! A container set is `<name>.utoc` (the table of contents) next to
//! `<name>.ucas` (the chunk data). [`Container::open`] reads both: the toc's
//! fixed 144-byte header, the chunk id, offset/length and compressed-block
//! tables, the compression-method names, the directory index (the file tree,
//! when the container is indexed) and the per-chunk hashes. [`Container`]
//! lists the files the directory index names and reads any chunk's bytes
//! decompressed: a chunk's blocks are found by its offset in the
//! block-indexed uncompressed domain, and `Oodle` blocks (Kraken family) are
//! decoded by `lztans`.
//!
//! The level containers of the install are named `pakchunk<N>-Windows` for
//! the Halo CE level ids; the sibling `.pak` files of the same names are
//! empty stubs. The large `pakchunk<N>.pak` (N `1` to `13`) hold Wwise
//! `.wem` audio; [`Pak`] reads their footers, index and full directory
//! index and extracts entries.
//!
//! A tag asset serializes as a Zen package ([`ZenPackage`], the `.uasset`)
//! whose export is a thin wrapper; the tag's own bytes are the `.ubulk`
//! chunk, framed by the game's tag registry ([`TagFraming`]): the group
//! code, the definition version and the string table of field names the
//! records key into.
//!
//! No game data is in this crate or its tests: the unit tests build invented
//! containers in memory, and the tests on the owner's install skip without
//! `CAMPAIGN_EVOLVED_PAKS`. `docs/games/campaign-evolved/containers.md` has the format.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod definition;
pub mod directory;
pub mod finder;
pub mod dependencies;
pub mod texture;
pub mod reference_skeleton;
pub mod nanite;
pub mod skeletal_mesh;
pub mod reflection;
pub mod bindings;
pub mod script_objects;
pub mod mesh_materials;
pub mod blueprint_schema;
pub mod project_config;
pub mod nanite_resource;
pub mod static_mesh;
mod package;
mod pak;
mod tag;
mod ucas;
mod utoc;

#[cfg(test)]
mod package_tests;
#[cfg(test)]
mod pak_tests;
#[cfg(test)]
mod real_tests;
#[cfg(test)]
mod tag_tests;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

pub use definition::{ArrayDefinition, BlockDefinition, Definition, DefinitionError, EnumDefinition, FieldDefinition, StructDefinition};
pub use package::{ExportEntry, ObjectIndex, ObjectRef, ZenPackage};
pub use pak::{Pak, PakEntry};
pub use tag::TagFraming;
pub use ucas::Ucas;
pub use utoc::{Chunk, ChunkKind, ContainerHeader, Toc};

/// A malformed, unsupported or unreadable Campaign Evolved container.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The backing stream failed.
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    /// A length or count ran past the end of its table.
    #[error("{0}")]
    Truncated(&'static str),
    /// The file is not the format this reader expects.
    #[error("{0}")]
    Format(&'static str),
    /// A chunk's bytes are stored in a form this reader cannot decode.
    #[error("compression method {0} is not supported")]
    UnsupportedMethod(u32),
    /// The block decoder refused the chunk's bytes.
    #[error("block decode: {0}")]
    Decode(String),
}

/// An opened `.utoc`/`.ucas` container pair.
#[derive(Debug)]
pub struct Container {
    /// The parsed table of contents.
    pub toc: Toc,
    ucas: Ucas,
}

impl Container {
    /// Opens the container whose `.utoc` is `utoc` (the `.ucas` is its
    /// sibling) and reads its tables.
    pub fn open(utoc: &std::path::Path) -> Result<Container, Error> {
        let toc = Toc::read(&std::fs::read(utoc)?)?;
        let mut ucas_path = std::path::PathBuf::from(utoc);
        ucas_path.set_extension("ucas");
        let ucas = Ucas::open(&ucas_path, toc.compressed())?;
        Ok(Container { toc, ucas })
    }

    /// The container's id, or [`None`] for the global container, which has
    /// none.
    pub fn id(&self) -> Option<u64> {
        self.toc.header.container_id_checked
    }

    /// The mount point the directory index names, like
    /// `../../../Meteorite/Content/Levels/Halo1/Solo/C40/Cinematic/`.
    pub fn mount_point(&self) -> &str {
        &self.toc.mount_point
    }

    /// The files the directory index lists, in index order, with the chunk
    /// each reads from.
    pub fn packages(&self) -> &[Package] {
        &self.toc.packages
    }

    /// Finds a file by its mount-relative name (`LS_m08_TB-cin01_intro`,
    /// not the mount point).
    pub fn package(&self, name: &str) -> Option<&Package> {
        self.toc.packages.iter().find(|p| p.name == name)
    }

    /// Reads a chunk's bytes decompressed. `index` is the chunk's position
    /// in [`Toc::chunks`], which is the directory index's user data.
    pub fn read_chunk(&mut self, index: usize) -> Result<Vec<u8>, Error> {
        self.ucas.read_chunk(&self.toc, index)
    }

    /// Reads a file listed by the directory index, by mount-relative name.
    pub fn read_package(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        let chunk = self.package(name).ok_or(Error::Format("no such package"))?.chunk;
        self.read_chunk(chunk as usize)
    }

    /// Reads at most `limit` decompressed bytes from a package.
    pub fn read_package_prefix(&mut self, name: &str, limit: usize) -> Result<Vec<u8>, Error> {
        let chunk = self.package(name).ok_or(Error::Format("no such package"))?.chunk;
        self.ucas.read_chunk_prefix(&self.toc, chunk as usize, limit)
    }

    /// Reads one chunk's prefix without decompressing the rest of the file.
    pub fn read_chunk_prefix(&mut self, index: usize, limit: usize) -> Result<Vec<u8>, Error> {
        self.ucas.read_chunk_prefix(&self.toc, index, limit)
    }
}

/// A file the directory index lists.
#[derive(Debug, Clone)]
pub struct Package {
    /// The file's mount-relative name, without the mount point.
    pub name: String,
    /// The chunk (index into [`Toc::chunks`]) the file's bytes read from.
    pub chunk: u32,
    /// The decompressed size of the file, from the chunk's length.
    pub size: u64,
}
