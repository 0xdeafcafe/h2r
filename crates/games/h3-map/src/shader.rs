//! Compiled Xenos shaders in `pixl` and `vtsh` tags.
//!
//! Each element of a shader tag's `compiled_shaders` block carries a
//! `runtime_shader` pointer, the tag's constant table and its register
//! count. The pointer names the D3D shader object the game hands the GPU:
//!
//! ```text
//! runtime_shader --> [ D3D shader: 0x28 bytes (pixel), 0x368 (vertex) ]
//!                    [   +0x10: data address --------------------------]--> literals | microcode
//!                    [ XDK container header (xenos_ucode::container)   ]
//! ```
//!
//! An entry point (`static_sh`, `dynamic_light`, ...) selects a range of the
//! block through `entry_points` (pixel: `start_index`, `count` per entry
//! point; vertex: the same per vertex type, per entry point). See
//! `docs/games/h3/materials.md`.

use std::fmt::Write as _;
use std::io::{Read, Seek};

use xenos_ucode::container::Container;
use xenos_ucode::{Program, ShaderKind};

use crate::tag::{Struct, Tag};
use crate::{Error, FourCc, H3Map, Result, TagId};

/// Size of the D3D shader object before the container header.
pub fn object_size(kind: ShaderKind) -> u32 {
    match kind {
        ShaderKind::Pixel => 0x28,
        ShaderKind::Vertex => 0x368,
    }
}

/// The shader kind of a group: `pixl` or `vtsh`.
pub fn kind_of(group: FourCc) -> Option<ShaderKind> {
    match &group.0.to_be_bytes() {
        b"pixl" => Some(ShaderKind::Pixel),
        b"vtsh" => Some(ShaderKind::Vertex),
        _ => None,
    }
}

/// One row of a compiled shader's constant table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constant {
    /// The parameter's string id.
    pub name: u32,
    /// First register.
    pub register_start: u32,
    /// Registers used.
    pub register_count: u32,
    /// Register file: 0 bool, 1 int, 2 float, 3 sampler; 4 to 7 the vertex
    /// stage's.
    pub register_set: u32,
}

impl Constant {
    /// The register's prefix in the disassembly: `b`, `i`, `c` or `s`.
    pub fn prefix(&self) -> &'static str {
        match self.register_set & 3 {
            0 => "b",
            1 => "i",
            2 => "c",
            _ => "s",
        }
    }
}

/// A compiled shader read from the map.
#[derive(Debug, Clone)]
pub struct Compiled {
    /// Vertex or pixel.
    pub kind: ShaderKind,
    /// The container header.
    pub container: Container,
    /// Literal constants followed by microcode.
    pub data: Vec<u8>,
    /// The tag's constant table for this shader.
    pub constants: Vec<Constant>,
    /// The tag's general-purpose register count.
    pub gprs: u32,
}

fn ucode_err(e: xenos_ucode::Error) -> Error {
    Error::Invalid(format!("shader: {e}"))
}

impl Compiled {
    /// The microcode words.
    pub fn microcode(&self) -> Result<Vec<u32>> {
        self.container.microcode(&self.data).map_err(ucode_err)
    }

    /// The decoded program.
    pub fn program(&self) -> Result<Program> {
        Program::decode(&self.microcode()?, self.kind).map_err(ucode_err)
    }

    /// The text: the constant table with names from `name`, the literal
    /// registers, then the program.
    pub fn text(&self, name: impl Fn(u32) -> Option<String>) -> Result<String> {
        let mut s = String::new();
        let mut constants = self.constants.clone();
        constants.sort_by_key(|c| (c.register_set & 3, c.register_start));
        for c in &constants {
            let n = name(c.name).unwrap_or_else(|| format!("{:#010x}", c.name));
            let p = c.prefix();
            let regs = if c.register_count > 1 {
                format!(
                    "{p}{}..{p}{}",
                    c.register_start,
                    c.register_start + c.register_count - 1
                )
            } else {
                format!("{p}{}", c.register_start)
            };
            let _ = writeln!(s, "; {regs:<12} {n}");
        }
        match self.container.literal_registers(&self.data, self.kind) {
            Some(lits) => {
                for (r, v) in lits {
                    let _ = writeln!(s, "; c{r:<11} = ({}, {}, {}, {})", v[0], v[1], v[2], v[3]);
                }
            }
            None if self.container.literal_bytes > 0 => {
                let _ = writeln!(
                    s,
                    "; {} bytes of literal constants, registers not read",
                    self.container.literal_bytes
                );
            }
            None => {}
        }
        let _ = writeln!(s, "; {} general-purpose registers", self.gprs);
        if self.kind == ShaderKind::Pixel {
            // The microcode names the unified files; the table above names
            // the stage's own registers.
            let _ = writeln!(
                s,
                "; pixel stage: microcode b<n> is table b<n-128>, i<n> is i<n-16>"
            );
        }
        let _ = write!(s, "{}", self.program()?);
        Ok(s)
    }
}

impl<R: Read + Seek> H3Map<R> {
    /// Reads the compiled shader of one `compiled_shaders` element; `None`
    /// for a null `runtime_shader`.
    pub fn compiled_shader(
        &mut self,
        element: &Struct,
        kind: ShaderKind,
    ) -> Result<Option<Compiled>> {
        let ptr = element
            .int("runtime_shader")
            .ok_or_else(|| Error::Invalid("no runtime_shader".into()))? as u32;
        if ptr == 0 {
            return Ok(None);
        }
        let object = self.read_tag_addr(ptr, object_size(kind) as usize)?;
        let data_addr = u32::from_be_bytes(object[0x10..0x14].try_into().unwrap());
        let head_at = ptr + object_size(kind);
        let size = Container::peek_size(&self.read_tag_addr(head_at, 8)?).map_err(ucode_err)?;
        let container =
            Container::parse(&self.read_tag_addr(head_at, size as usize)?).map_err(ucode_err)?;
        let data = self.read_tag_addr(data_addr, container.data_size as usize)?;
        let constants = element
            .block("xenon_constants")
            .unwrap_or(&[])
            .iter()
            .map(|c| Constant {
                name: c.int("constant_name").unwrap_or(0) as u32,
                register_start: c.int("register_start").unwrap_or(0) as u32,
                register_count: c.int("register_count").unwrap_or(0) as u32,
                register_set: c.int("register_set").unwrap_or(0) as u32,
            })
            .collect();
        let gprs = element.int("general_purpose_registers").unwrap_or(0) as u32;
        Ok(Some(Compiled {
            kind,
            container,
            data,
            constants,
            gprs,
        }))
    }

    /// Every compiled shader of a `pixl` or `vtsh` tag, in block order.
    pub fn compiled_shaders(&mut self, id: TagId) -> Result<(Tag, Vec<Option<Compiled>>)> {
        let kind = kind_of(self.tag_group(id)?)
            .ok_or_else(|| Error::Invalid("not a pixl or vtsh tag".into()))?;
        let tag = self.read_typed(id)?;
        let elements = tag.root.block("compiled_shaders").unwrap_or(&[]).to_vec();
        let mut out = Vec::with_capacity(elements.len());
        for e in &elements {
            out.push(self.compiled_shader(e, kind)?);
        }
        Ok((tag, out))
    }
}

/// The `compiled_shaders` indices a `pixl` tag gives an entry point (its
/// number in the `entry_point` enum); empty if it has none.
pub fn pixel_entry_point(pixl: &Tag, entry_point: usize) -> std::ops::Range<usize> {
    let Some(e) = pixl
        .root
        .block("entry_points")
        .and_then(|b| b.get(entry_point))
    else {
        return 0..0;
    };
    let start = e.int("start_index").unwrap_or(0) as usize;
    start..start + e.int("count").unwrap_or(0) as usize
}
