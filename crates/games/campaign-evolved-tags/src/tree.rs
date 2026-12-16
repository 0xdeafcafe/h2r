//! Typed values read from a Campaign Evolved tag.

/// A decoded tag and its root structure.
#[derive(Clone, Debug)]
pub struct Tag {
    pub group: String,
    pub version: u32,
    pub root: Struct,
}

/// Fields in definition order, with pads and terminators omitted.
#[derive(Clone, Debug, Default)]
pub struct Struct {
    pub fields: Vec<Field>,
}

impl Struct {
    /// Find the first field with this bare name.
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.name == name)
    }

    /// Find the value of the first field with this bare name.
    pub fn get(&self, name: &str) -> Option<&Value> {
        Some(&self.field(name)?.value)
    }

    /// Read a block's elements. Empty blocks return an empty slice.
    pub fn block(&self, name: &str) -> Option<&[Struct]> {
        match self.get(name)? {
            Value::Block(elements) => Some(elements),
            _ => None,
        }
    }

    /// Read a fixed-count array's elements.
    pub fn array(&self, name: &str) -> Option<&[Struct]> {
        match self.get(name)? {
            Value::Array(elements) => Some(elements),
            _ => None,
        }
    }

    /// Read an inline structure.
    pub fn structure(&self, name: &str) -> Option<&Struct> {
        match self.get(name)? {
            Value::Struct(value) => Some(value),
            _ => None,
        }
    }

    /// Read a tag reference. A null reference has an empty path.
    pub fn reference(&self, name: &str) -> Option<&TagRef> {
        match self.get(name)? {
            Value::TagReference(value) => Some(value),
            _ => None,
        }
    }

    /// Read a variable-length data field.
    pub fn data(&self, name: &str) -> Option<&[u8]> {
        match self.get(name)? {
            Value::Data(value) => Some(value),
            _ => None,
        }
    }

    /// Read a string field.
    pub fn string(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Str(value) => Some(value),
            _ => None,
        }
    }

    /// Read the inline numeric ID, whether or not serialized text is present.
    /// Numeric IDs can be zero in cooked source tags whose `isgt` child
    /// carries the actual node, marker or region name.
    pub fn string_id(&self, name: &str) -> Option<u32> {
        match self.get(name)? {
            Value::StringId(id) | Value::StringIdText { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// Read a string ID's serialized text when it is valid UTF-8.
    /// No encoding is guessed and no bytes are replaced. An empty child is
    /// `Some("")`; an inline-only ID or non-UTF-8 body is `None`. The
    /// original bytes remain available in [`Value::StringIdText`].
    pub fn string_id_text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::StringIdText { bytes, .. } => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }

    /// Read an integer, enum or block index.
    pub fn integer(&self, name: &str) -> Option<i64> {
        match self.get(name)? {
            Value::Integer(value) => Some(*value),
            _ => None,
        }
    }

    /// Read a real, angle or fraction.
    pub fn real(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Value::Real(value) => Some(*value),
            _ => None,
        }
    }

    /// Read a 3D point or vector.
    pub fn point3(&self, name: &str) -> Option<[f32; 3]> {
        match self.get(name)? {
            Value::Point3(value) => Some(*value),
            _ => None,
        }
    }

    /// Read flags or block flags.
    pub fn flags(&self, name: &str) -> Option<u64> {
        match self.get(name)? {
            Value::Flags(value) => Some(*value),
            _ => None,
        }
    }
}

/// One named field, with its source type and definition.
#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: String,
    pub definition: String,
    pub value: Value,
}

/// The value of one field in the tag.
#[derive(Clone, Debug)]
pub enum Value {
    Integer(i64),
    Real(f32),
    Point2([f32; 2]),
    Point3([f32; 3]),
    Plane3([f32; 4]),
    Plane2([f32; 3]),
    Quaternion([f32; 4]),
    Euler2([f32; 2]),
    Euler3([f32; 3]),
    Bounds([f32; 2]),
    /// The four signed coordinates of an integer rectangle in stored order.
    Rectangle2([i16; 4]),
    Color(u32),
    /// Floating-point red, green and blue components in stored order.
    RealRgb([f32; 3]),
    /// Floating-point alpha, red, green and blue components in stored order.
    RealArgb([f32; 4]),
    /// Four-character tag group in display order, preserving sentinel bytes.
    TagGroup([u8; 4]),
    Flags(u64),
    /// An inline numeric string ID with no serialized text child.
    StringId(u32),
    /// An inline numeric ID and the exact bytes of its `isgt` child.
    /// The body has no length prefix or NUL terminator. Keep it byte-exact
    /// so a converter can refuse an unsupported encoding without losing data.
    StringIdText {
        id: u32,
        bytes: Vec<u8>,
    },
    Str(String),
    TagReference(TagRef),
    Block(Vec<Struct>),
    Array(Vec<Struct>),
    Struct(Box<Struct>),
    Data(Vec<u8>),
    /// An uninterpreted field's bytes as stored.
    Raw(Vec<u8>),
}

/// A reference to a tag's path and group code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagRef {
    pub path: String,
    pub group: String,
}
