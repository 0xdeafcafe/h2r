//! Decodes the layout-directed inline records and their serialized children.

use crate::layout::{Cursor, Layout, group, identity, word};
use crate::{Definition, Definitions, Error, Field, Struct, Tag, TagRef, Value, invalid};

const MAX_DEPTH: usize = 96;

struct Record<'a> {
    fields: Vec<Member<'a>>,
    width: usize,
}

struct Member<'a> {
    name: &'a str,
    ty: String,
    definition: &'a str,
    width: usize,
    kind: Kind,
}

enum Kind {
    Scalar,
    Child,
    Resource(usize),
    Block { limit: usize, record: usize },
    Array { count: usize, record: usize },
    Struct(usize),
    EmptyStruct,
    Skip,
}

struct Decoder<'a> {
    layout: Layout<'a>,
    def: &'a Definition,
    records: Vec<Option<Record<'a>>>,
    // Limits trees even if the input declares huge arrays of zero-width fields.
    nodes_left: usize,
}

impl<'a> Decoder<'a> {
    fn prepare(&mut self, index: usize, depth: usize) -> Result<(), Error> {
        if depth >= MAX_DEPTH {
            return Err(invalid("nested layout is too deep or recursive"));
        }
        let cached = self
            .records
            .get(index)
            .ok_or_else(|| invalid("invalid struct index"))?;
        if cached.is_some() {
            return Ok(());
        }
        let (name, start) = self.layout.structure(index)?;
        let schema = self.def.struct_def(name);
        let mut schema_at = 0;
        let mut result = Record {
            fields: Vec::new(),
            width: 0,
        };
        for field_index in start.. {
            let wire = self.layout.field(field_index)?;
            if wire.ty.starts_with("terminator") {
                break;
            }
            let wire_ty = wire.ty.replace(' ', "_");
            let ty = match wire_ty.as_str() {
                "short_integer_bounds" => "short_bounds",
                "pageable_resource" => "tag_resource",
                "api_interop" => "tag_interop",
                other => other,
            };
            // This zero-width inline struct is emitted as an unnamed custom
            // field in the scenario layout, but retains its child wrapper.
            if name == "scenario_effect_scenery_block"
                && ty == "custom"
                && wire.name.is_empty()
                && let Some(field) = schema.and_then(|schema| schema.fields.get(schema_at))
                && field.name == "effect scenery data"
                && field.ty == "struct"
                && self
                    .def
                    .struct_def(&field.definition)
                    .is_some_and(|spec| spec.size == 0)
            {
                schema_at += 1;
                result.fields.push(Member {
                    name: &field.name,
                    ty: field.ty.clone(),
                    definition: &field.definition,
                    width: 0,
                    kind: Kind::EmptyStruct,
                });
                continue;
            }
            let source = schema.and_then(|schema| {
                let (offset, field) =
                    schema.fields[schema_at..]
                        .iter()
                        .enumerate()
                        .find(|(_, field)| {
                            field.ty == ty && field.name.trim_end_matches('^') == wire.name
                        })?;
                schema_at += offset + 1;
                Some(field)
            });
            let mut width = wire.width;
            let kind = match ty {
                "pad" | "skip" | "useless_pad" => {
                    width = wire.arg;
                    Kind::Skip
                }
                "block" => {
                    let (limit, record) = self.layout.block(wire.arg)?;
                    Kind::Block { limit, record }
                }
                "tag_resource" => Kind::Resource(wire.arg),
                "array" => {
                    let (count, record) = self.layout.array(wire.arg)?;
                    self.prepare(record, depth + 1)?;
                    let spec = self.records[record].as_ref().unwrap();
                    width = product(count, spec.width)?;
                    Kind::Array { count, record }
                }
                "struct" => {
                    self.prepare(wire.arg, depth + 1)?;
                    let spec = self.records[wire.arg].as_ref().unwrap();
                    width = spec.width;
                    Kind::Struct(wire.arg)
                }
                _ if wire.child => Kind::Child,
                _ => Kind::Scalar,
            };
            result.width = result
                .width
                .checked_add(width)
                .ok_or_else(|| invalid("struct width overflow"))?;
            result.fields.push(Member {
                name: wire.name,
                ty: ty.to_owned(),
                definition: source.map_or("", |field| field.definition.as_str()),
                width,
                kind,
            });
        }
        if let Some(schema) = schema {
            if result.width != schema.size {
                return Err(invalid(format!(
                    "{name}: stored width {}, definition width {}",
                    result.width, schema.size
                )));
            }
        }
        self.records[index] = Some(result);
        Ok(())
    }

    fn spend(&mut self, count: usize) -> Result<(), Error> {
        self.nodes_left = self
            .nodes_left
            .checked_sub(count)
            .ok_or_else(|| invalid("tag exceeds decoded tree budget"))?;
        Ok(())
    }

    fn block(
        &mut self,
        index: usize,
        count: usize,
        body: &'a [u8],
        depth: usize,
    ) -> Result<Vec<Struct>, Error> {
        let mut bytes = Cursor { bytes: body };
        let header = bytes.take(8)?;
        if word(header) as usize != count {
            return Err(invalid(format!(
                "block inline count {count} disagrees with child count {}",
                word(header)
            )));
        }
        self.prepare(index, 0)?;
        let width = self.records[index].as_ref().unwrap().width;
        let mut slab = Cursor {
            bytes: bytes.take(product(count, width)?)?,
        };
        let wrap = match word(&header[4..]) {
            0 => true,
            1 if bytes.bytes.is_empty() => false,
            1 => return Err(invalid("inline-only block contains child bytes")),
            flag => return Err(invalid(format!("unknown block storage flag {flag}"))),
        };
        self.spend(count)?;
        let mut elements = Vec::new();
        elements
            .try_reserve_exact(count)
            .map_err(|error| invalid(format!("block allocation: {error}")))?;
        for _ in 0..count {
            elements.push(self.record(index, slab.take(width)?, &mut bytes, depth, wrap)?);
        }
        bytes.finish("block")?;
        Ok(elements)
    }

    fn record(
        &mut self,
        index: usize,
        inline: &'a [u8],
        children: &mut Cursor<'a>,
        depth: usize,
        wrap: bool,
    ) -> Result<Struct, Error> {
        if depth >= MAX_DEPTH {
            return Err(invalid("tag records are nested too deeply"));
        }
        let spec = self.records[index].as_ref().unwrap();
        let field_count = spec.fields.len();
        self.spend(field_count)?;
        if wrap {
            let (magic, duplicate, body) = children.chunk()?;
            if magic != b"tsgt" || duplicate as usize != body.len() {
                return Err(invalid(format!(
                    "expected struct child directory, found {:?}",
                    magic
                )));
            }
            let mut wrapped = Cursor { bytes: body };
            let record = self.fields(index, inline, &mut wrapped, depth, field_count)?;
            wrapped.finish("struct children")?;
            Ok(record)
        } else {
            self.fields(index, inline, children, depth, field_count)
        }
    }

    fn fields(
        &mut self,
        index: usize,
        inline: &'a [u8],
        children: &mut Cursor<'a>,
        depth: usize,
        field_count: usize,
    ) -> Result<Struct, Error> {
        let mut inline = Cursor { bytes: inline };
        let mut fields = Vec::with_capacity(field_count);
        for field_index in 0..field_count {
            let field = &self.records[index].as_ref().unwrap().fields[field_index];
            let bytes = inline.take(field.width)?;
            if matches!(field.kind, Kind::Skip) {
                continue;
            }
            let name = field.name;
            let ty = field.ty.clone();
            let definition = field.definition;
            let value = self
                .value(index, field_index, bytes, children, depth + 1)
                .map_err(|error| invalid(format!("{name} ({ty}): {error}")))?;
            fields.push(Field {
                name: name.to_owned(),
                ty,
                definition: definition.to_owned(),
                value,
            });
        }
        inline.finish("inline record")?;
        Ok(Struct { fields })
    }

    fn value(
        &mut self,
        index: usize,
        field: usize,
        bytes: &'a [u8],
        children: &mut Cursor<'a>,
        depth: usize,
    ) -> Result<Value, Error> {
        let field = &self.records[index].as_ref().unwrap().fields[field];
        match field.kind {
            Kind::Scalar => Ok(scalar(&field.ty, bytes)),
            Kind::Resource(resource) => {
                let serialized = children.bytes;
                let (magic, _, body) = children.chunk()?;
                match magic {
                    b"c\0gt" if body.is_empty() => {
                        let mut raw = bytes.to_vec();
                        raw.extend_from_slice(&serialized[..12]);
                        Ok(Value::Raw(raw))
                    }
                    b"crgt" => {
                        let record = self.layout.resource(resource)?;
                        self.prepare(record, 0)?;
                        let mut contents = Cursor { bytes: body };
                        let inline = contents.expect(b"tdgt")?;
                        let value = self.record(record, inline, &mut contents, depth, true)?;
                        contents.finish("pageable resource")?;
                        Ok(Value::Struct(Box::new(value)))
                    }
                    _ => Err(invalid(format!(
                        "invalid pageable resource chunk {magic:?}"
                    ))),
                }
            }
            Kind::Child => match field.ty.as_str() {
                "tag_reference" => {
                    let body = children.expect(b"frgt")?;
                    let reference = if body.is_empty() {
                        TagRef::default()
                    } else if body.len() >= 4 {
                        TagRef {
                            group: group(body),
                            path: text(&body[4..]),
                        }
                    } else {
                        return Err(invalid("short tag reference"));
                    };
                    Ok(Value::TagReference(reference))
                }
                "string_id" => {
                    let body = children.expect(b"isgt")?;
                    if bytes.len() != 4 {
                        return Err(invalid("string ID inline slot must be four bytes"));
                    }
                    Ok(Value::StringIdText {
                        id: word(bytes),
                        bytes: body.to_vec(),
                    })
                }
                "data" => {
                    let body = children.expect(b"adgt")?;
                    if bytes.len() < 4 || word(bytes) as usize != body.len() {
                        return Err(invalid("inline data size disagrees with child length"));
                    }
                    Ok(Value::Data(body.to_vec()))
                }
                _ => {
                    let remaining = children.bytes;
                    children.chunk()?;
                    let mut raw = bytes.to_vec();
                    raw.extend_from_slice(&remaining[..remaining.len() - children.bytes.len()]);
                    Ok(Value::Raw(raw))
                }
            },
            Kind::Block { limit, record } => {
                if bytes.len() < 4 {
                    return Err(invalid("block field is shorter than its inline count"));
                }
                let count = word(bytes) as usize;
                if count > limit {
                    return Err(invalid(format!(
                        "block count {count} exceeds limit {limit}"
                    )));
                }
                Ok(Value::Block(self.block(
                    record,
                    count,
                    children.expect(b"lbgt")?,
                    depth,
                )?))
            }
            Kind::Array { count, record } => {
                let width = self.records[record].as_ref().unwrap().width;
                let mut bytes = Cursor { bytes };
                self.spend(count)?;
                let mut items = Vec::new();
                for _ in 0..count {
                    items.push(self.record(record, bytes.take(width)?, children, depth, false)?);
                }
                Ok(Value::Array(items))
            }
            Kind::Struct(record) => Ok(Value::Struct(Box::new(
                self.record(record, bytes, children, depth, true)?,
            ))),
            Kind::EmptyStruct => {
                Cursor {
                    bytes: children.expect(b"tsgt")?,
                }
                .finish("empty inline struct")?;
                Ok(Value::Struct(Box::default()))
            }
            Kind::Skip => unreachable!(),
        }
    }
}

fn product(count: usize, width: usize) -> Result<usize, Error> {
    count
        .checked_mul(width)
        .ok_or_else(|| invalid("inline size overflow"))
}

fn text(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn reals<const N: usize>(bytes: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_bits(word(&bytes[i * 4..])))
}

fn scalar(ty: &str, bytes: &[u8]) -> Value {
    // The metadata width is authoritative, including for fields the tree
    // cannot represent. Guard conversions before reading their bytes.
    match (ty, bytes.len()) {
        ("real" | "angle" | "real_fraction" | "real fraction", 4) => {
            Value::Real(reals::<1>(bytes)[0])
        }
        ("real_point_2d" | "real point 2d" | "real_vector_2d" | "real vector 2d", 8) => {
            Value::Point2(reals(bytes))
        }
        ("real_point_3d" | "real point 3d" | "real_vector_3d" | "real vector 3d", 12) => {
            Value::Point3(reals(bytes))
        }
        ("real_plane_3d" | "real plane 3d", 16) => Value::Plane3(reals(bytes)),
        ("real_plane_2d" | "real plane 2d", 12) => Value::Plane2(reals(bytes)),
        ("real_quaternion" | "real quaternion", 16) => Value::Quaternion(reals(bytes)),
        ("real_euler_angles_2d" | "real euler angles 2d", 8) => Value::Euler2(reals(bytes)),
        ("real_euler_angles_3d" | "real euler angles 3d", 12) => Value::Euler3(reals(bytes)),
        (
            "real_bounds" | "angle_bounds" | "fraction_bounds" | "real bounds" | "angle bounds"
            | "fraction bounds",
            8,
        ) => Value::Bounds(reals(bytes)),
        ("short_bounds" | "short integer bounds", 4) => Value::Bounds([
            i16::from_le_bytes(bytes[..2].try_into().unwrap()) as f32,
            i16::from_le_bytes(bytes[2..].try_into().unwrap()) as f32,
        ]),
        ("rectangle_2d", 8) => Value::Rectangle2(std::array::from_fn(|i| {
            i16::from_le_bytes(bytes[i * 2..i * 2 + 2].try_into().unwrap())
        })),
        ("rgb_color" | "argb_color" | "rgb color" | "argb color", 4) => Value::Color(word(bytes)),
        ("real_rgb_color", 12) => Value::RealRgb(reals(bytes)),
        ("real_argb_color", 16) => Value::RealArgb(reals(bytes)),
        ("tag", 4) => Value::TagGroup([bytes[3], bytes[2], bytes[1], bytes[0]]),
        ("string_id" | "string id", 4) => Value::StringId(word(bytes)),
        ("string" | "long_string" | "long string", _) => Value::Str(text(bytes)),
        (
            "byte_integer" | "word_integer" | "dword_integer" | "byte integer" | "word integer"
            | "dword integer",
            1 | 2 | 4,
        ) => Value::Integer(unsigned(bytes) as i64),
        (ty, 1 | 2 | 4 | 8) if ty.ends_with("_flags") || ty.ends_with(" flags") => {
            Value::Flags(unsigned(bytes))
        }
        (ty, width @ (1 | 2 | 4 | 8))
            if ["integer", "enum", "block_index", "block index"]
                .iter()
                .any(|suffix| ty.ends_with(suffix)) =>
        {
            let shift = 64 - width * 8;
            Value::Integer(((unsigned(bytes) << shift) as i64) >> shift)
        }
        _ => Value::Raw(bytes.to_vec()),
    }
}

fn unsigned(bytes: &[u8]) -> u64 {
    let mut buffer = [0; 8];
    buffer[..bytes.len()].copy_from_slice(bytes);
    u64::from_le_bytes(buffer)
}

/// Decode a tag's bulk payload with its class definition.
pub fn decode(payload: &[u8], def: &Definition) -> Result<Tag, Error> {
    let (group, version) = identity(payload)?;
    if group != def.group || version != def.version {
        return Err(invalid(format!(
            "payload is {group} v{version}, definition is {} v{}",
            def.group, def.version
        )));
    }
    let (layout, data) = Layout::read(payload)?;
    let root = def
        .root_struct()
        .ok_or_else(|| invalid("definition has no root struct"))?;
    let root_index = layout.root()?;
    if layout.structure(root_index)?.0 != root.name {
        return Err(invalid(
            "payload and definition have different root structs",
        ));
    }
    let mut decoder = Decoder {
        records: (0..layout.struct_count()).map(|_| None).collect(),
        layout,
        def,
        // A byte-valued block may need one struct and one field per byte.
        // Allow metadata overhead while bounding zero-width expansions.
        nodes_left: payload.len().saturating_mul(3),
    };
    let mut data = Cursor { bytes: data };
    let mut roots = decoder.block(root_index, 1, data.expect(b"lbgt")?, 0)?;
    data.finish("tag data")?;
    Ok(Tag {
        group,
        version,
        root: roots.pop().unwrap(),
    })
}

/// Resolve a tag asset's bulk sibling and decode it with the matching class.
pub fn read_tag(
    container: &mut campaign_evolved_map::Container,
    name: &str,
    defs: &Definitions,
) -> Result<Tag, Error> {
    let stem = name
        .strip_suffix(".uasset")
        .ok_or_else(|| invalid("tag asset name must end in .uasset"))?;
    if container.package(name).is_none() {
        return Err(invalid(format!("tag asset {name:?} does not exist")));
    }
    let payload = container.read_package(&format!("{stem}.ubulk"))?;
    let (group, _) = identity(&payload)?;
    let def = defs
        .get(&group)
        .ok_or_else(|| invalid(format!("no definition for tag group {group:?}")))?;
    decode(&payload, def).map_err(|error| invalid(format!("{name}: {error}")))
}
