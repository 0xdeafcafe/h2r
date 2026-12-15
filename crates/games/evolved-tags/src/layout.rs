//! Reads the embedded layout and its section and field directories.

use crate::{Error, invalid};

pub(crate) fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

pub(crate) fn group(bytes: &[u8]) -> String {
    let code = [bytes[3], bytes[2], bytes[1], bytes[0]];
    String::from_utf8_lossy(&code).into_owned()
}

pub(crate) struct Cursor<'a> {
    pub(crate) bytes: &'a [u8],
}

impl<'a> Cursor<'a> {
    pub(crate) fn take(&mut self, size: usize) -> Result<&'a [u8], Error> {
        let (head, rest) = self
            .bytes
            .split_at_checked(size)
            .ok_or_else(|| invalid(format!("need {size} bytes, have {}", self.bytes.len())))?;
        self.bytes = rest;
        Ok(head)
    }

    pub(crate) fn chunk(&mut self) -> Result<(&'a [u8], u32, &'a [u8]), Error> {
        let header = self.take(12)?;
        let body = self.take(word(&header[8..]) as usize)?;
        Ok((&header[..4], word(&header[4..]), body))
    }

    pub(crate) fn expect(&mut self, magic: &[u8; 4]) -> Result<&'a [u8], Error> {
        let (found, _, body) = self.chunk()?;
        if found != magic {
            return Err(invalid(format!(
                "expected {}, found {:?}",
                String::from_utf8_lossy(magic),
                found
            )));
        }
        Ok(body)
    }

    pub(crate) fn finish(self, context: &str) -> Result<(), Error> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(invalid(format!(
                "{context}: {} unconsumed bytes",
                self.bytes.len()
            )))
        }
    }
}

pub(crate) fn identity(payload: &[u8]) -> Result<(String, u32), Error> {
    if payload.len() < 0xa4 || &payload[0x3c..0x44] != b"MALB!gat" {
        return Err(invalid("invalid tag header"));
    }
    Ok((group(&payload[0x30..]), word(&payload[0x34..])))
}

pub(crate) struct Layout<'a> {
    strings: &'a [u8],
    types: &'a [u8],
    fields: &'a [u8],
    structs: &'a [u8],
    blocks: &'a [u8],
    arrays: &'a [u8],
    resources: &'a [u8],
}

pub(crate) struct WireField<'a> {
    pub(crate) name: &'a str,
    pub(crate) ty: &'a str,
    pub(crate) width: usize,
    pub(crate) child: bool,
    pub(crate) arg: usize,
}

fn entry(bytes: &[u8], width: usize, index: usize) -> Result<&[u8], Error> {
    let start = index
        .checked_mul(width)
        .filter(|&start| start < bytes.len())
        .ok_or_else(|| invalid(format!("layout index {index} out of range")))?;
    bytes
        .get(start..start + width)
        .ok_or_else(|| invalid("truncated layout entry"))
}

impl<'a> Layout<'a> {
    pub(crate) fn read(payload: &'a [u8]) -> Result<(Self, &'a [u8]), Error> {
        let mut file = Cursor {
            bytes: &payload[0xa4..],
        };
        let mut layout = Cursor {
            bytes: file.expect(b"ylgt")?,
        };
        let strings = layout.expect(b"*rts")?;
        for magic in [b"x+zs", b"][zs", b"nbsc", b"mntd"] {
            layout.expect(magic)?;
        }
        let arrays = layout.expect(b"!rra")?;
        let types = layout.expect(b"tfgt")?;
        let fields = layout.expect(b"sarg")?;
        let blocks = layout.expect(b"2vlb")?;
        let resources = layout.expect(b"2vcr")?;
        layout.expect(b"[==]")?;
        let structs = layout.expect(b"4vts")?;
        layout.finish("layout")?;
        let data = file.expect(b"tadb")?;
        file.finish("payload")?;
        for (table, width) in [
            (arrays, 12),
            (types, 12),
            (fields, 12),
            (blocks, 12),
            (resources, 12),
            (structs, 28),
        ] {
            if table.len() % width != 0 {
                return Err(invalid("misaligned layout table"));
            }
        }
        Ok((
            Self {
                strings,
                types,
                fields,
                structs,
                blocks,
                arrays,
                resources,
            },
            data,
        ))
    }

    fn string(&self, offset: u32) -> Result<&'a str, Error> {
        let rest = self
            .strings
            .get(offset as usize..)
            .ok_or_else(|| invalid("string offset out of range"))?;
        let end = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| invalid("unterminated layout string"))?;
        std::str::from_utf8(&rest[..end]).map_err(|error| invalid(error.to_string()))
    }

    pub(crate) fn structure(&self, index: usize) -> Result<(&'a str, usize), Error> {
        let row = entry(self.structs, 28, index)?;
        Ok((self.string(word(&row[16..]))?, word(&row[20..]) as usize))
    }

    pub(crate) fn field(&self, index: usize) -> Result<WireField<'a>, Error> {
        let field = entry(self.fields, 12, index)?;
        let ty = entry(self.types, 12, word(&field[4..]) as usize)?;
        Ok(WireField {
            name: self.string(word(field))?,
            ty: self.string(word(ty))?,
            width: word(&ty[4..]) as usize,
            child: word(&ty[8..]) != 0,
            arg: word(&field[8..]) as usize,
        })
    }

    pub(crate) fn block(&self, index: usize) -> Result<(usize, usize), Error> {
        let row = entry(self.blocks, 12, index)?;
        Ok((word(&row[4..]) as usize, word(&row[8..]) as usize))
    }

    pub(crate) fn root(&self) -> Result<usize, Error> {
        let last = (self.blocks.len() / 12)
            .checked_sub(1)
            .ok_or_else(|| invalid("layout has no root block"))?;
        Ok(self.block(last)?.1)
    }

    pub(crate) fn array(&self, index: usize) -> Result<(usize, usize), Error> {
        let row = entry(self.arrays, 12, index)?;
        Ok((word(&row[4..]) as usize, word(&row[8..]) as usize))
    }

    pub(crate) fn resource(&self, index: usize) -> Result<usize, Error> {
        let row = entry(self.resources, 12, index)?;
        Ok(word(&row[8..]) as usize)
    }

    pub(crate) fn struct_count(&self) -> usize {
        self.structs.len() / 28
    }
}
