//! Typed records over retail-layout bytes (docs/rewrites/sim-world/sim-world-design.md,
//! "`record!`"): what the typed arms of [`record!`](crate::record!) share.
//!
//! A record is declared once with its size and a storage:
//!
//! | `storage` | The type holds | Getter | Save |
//! |---|---|---|---|
//! | `bytes` | `[u8; SIZE]` in retail layout (`pub bytes`) | decodes at the field's offset | the bytes |
//! | `fields` | one Rust field per line (private) | returns the field | the fields in declaration order |
//!
//! Both storages give the same getters, setters, `FIELDS`, `UNTYPED`,
//! `Default` and `sim_world::Record`, so flipping a record from `bytes` to
//! `fields` changes one word in its declaration. The bytes no field names
//! are the record's [`UNTYPED`](RecordImage::UNTYPED) remainder: `bytes`
//! storage carries them unchanged, `fields` storage refuses to compile
//! while any remain.

use crate::field::FieldInfo;

/// What every typed record offers whichever way it stores its state.
pub trait RecordImage: Sized {
    /// The type's name, as declared.
    const NAME: &'static str;
    /// The retail structure's size in bytes.
    const SIZE: usize;
    /// Leading bytes a pool owns (its salt word) and the record never
    /// holds: zero in the record, left out of its save.
    const SALT_BYTES: usize;
    /// Bytes no field names (and that are not [`SALT_BYTES`](Self::SALT_BYTES)).
    /// `sim-bridge/untyped-bytes.toml` bounds it; it only falls.
    const UNTYPED: usize;
    /// Every declared field, in declaration order.
    const FIELDS: &'static [FieldInfo];
    /// The record from a retail image of exactly [`SIZE`](Self::SIZE)
    /// bytes. `bytes` storage keeps the untyped bytes; `fields` storage has
    /// none. The salt prefix is dropped.
    fn from_retail(b: &[u8]) -> Self;
    /// The retail image: [`SIZE`](Self::SIZE) bytes, the salt prefix zero.
    fn to_retail(&self) -> Vec<u8>;
}

/// Checks a declaration at compile time and returns its untyped bytes:
/// fields sit inside `salt..size`, no two overlap, and `full` (the
/// `fields` storage) leaves nothing untyped.
pub const fn check(size: u32, salt: u32, fields: &[FieldInfo], full: bool) -> u32 {
    let mut named = 0;
    let mut i = 0;
    while i < fields.len() {
        let f = fields[i];
        assert!(
            f.offset >= salt,
            "a field starts inside the pool's salt bytes"
        );
        assert!(
            f.offset + f.size <= size,
            "a field ends past the record's size"
        );
        let mut j = 0;
        while j < i {
            let g = fields[j];
            assert!(
                f.offset >= g.offset + g.size || g.offset >= f.offset + f.size,
                "two fields overlap"
            );
            j += 1;
        }
        named += f.size;
        i += 1;
    }
    let untyped = size - salt - named;
    assert!(
        !full || untyped == 0,
        "fields storage needs every byte named: declare the rest, or padding as a [u8; n] field"
    );
    untyped
}

/// The constants and the [`RecordImage`] impl both storages share.
#[doc(hidden)]
#[macro_export]
macro_rules! __record_consts {
    ($name:ident, $size:literal, $salt:expr, $full:expr; $( $field:ident @ $off:tt : $t:ty ),*) => {
        $crate::view::paste::paste! {
            #[allow(dead_code)]
            impl $name {
                /// The retail structure's size in bytes.
                pub const SIZE: usize = $size;
                /// Leading bytes the pool's salt word owns.
                pub const SALT_BYTES: usize = $salt;
                /// Every declared field, in declaration order.
                pub const FIELDS: &'static [$crate::FieldInfo] = &[$(
                    $crate::FieldInfo {
                        name: stringify!($field),
                        offset: ($off) as u32,
                        size: <$t as $crate::Field>::SIZE as u32,
                    }
                ),*];
                /// Bytes no field names: the ratchet's number.
                pub const UNTYPED: usize = $crate::record::check(
                    $size, ($salt) as u32, Self::FIELDS, $full,
                ) as usize;
                $(
                    #[doc = concat!("Offset of `", stringify!($field), "`.")]
                    pub const [<$field:upper>]: $crate::Off<$t> = $crate::Off::new(($off) as u32);
                )*
            }

            impl $crate::record::RecordImage for $name {
                const NAME: &'static str = stringify!($name);
                const SIZE: usize = $size;
                const SALT_BYTES: usize = $salt;
                const UNTYPED: usize = $name::UNTYPED;
                const FIELDS: &'static [$crate::FieldInfo] = $name::FIELDS;
                fn from_retail(b: &[u8]) -> Self {
                    assert_eq!(b.len(), $size, "a retail image is the record's size");
                    $name::__from_retail(b)
                }
                fn to_retail(&self) -> Vec<u8> {
                    self.__to_retail()
                }
            }
        }
    };
}

/// The `bytes` arm of `record!`.
#[doc(hidden)]
#[macro_export]
macro_rules! __record_bytes {
    (
        $(#[$m:meta])* $vis:vis struct $name:ident : $size:literal, $salt:expr;
        { $( $(#[$fm:meta])* $field:ident @ $off:tt : $t:ty ),* }
    ) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        $vis struct $name {
            /// The record in retail layout, the salt prefix zero.
            pub bytes: [u8; $size],
        }

        impl Default for $name {
            fn default() -> Self {
                Self { bytes: [0; $size] }
            }
        }

        $crate::__record_consts!($name, $size, $salt, false; $( $field @ $off : $t ),*);

        $crate::view::paste::paste! {
            #[allow(dead_code)]
            impl $name {
                $(
                    $(#[$fm])*
                    #[inline]
                    pub fn $field(&self) -> $t {
                        let at = ($off) as usize;
                        <$t as $crate::Field>::decode(&self.bytes[at..at + <$t as $crate::Field>::SIZE])
                    }
                    #[doc = concat!("Sets `", stringify!($field), "`.")]
                    #[inline]
                    pub fn [<set_ $field>](&mut self, v: $t) {
                        let at = ($off) as usize;
                        <$t as $crate::Field>::encode(v, &mut self.bytes[at..at + <$t as $crate::Field>::SIZE]);
                    }
                )*
                fn __from_retail(b: &[u8]) -> Self {
                    let mut s = Self::default();
                    s.bytes[($salt)..].copy_from_slice(&b[($salt)..]);
                    s
                }
                fn __to_retail(&self) -> Vec<u8> {
                    self.bytes.to_vec()
                }
            }
        }

        impl ::sim_world::Record for $name {
            fn write(&self, w: &mut ::sim_world::Writer) {
                w.bytes(&self.bytes[($salt)..]);
            }
            fn read(r: &mut ::sim_world::Reader<'_>) -> Result<Self, ::sim_world::RestoreError> {
                let mut s = Self::default();
                s.bytes[($salt)..].copy_from_slice(r.take($size - ($salt))?);
                Ok(s)
            }
        }
    };
}

/// The `fields` arm of `record!`.
#[doc(hidden)]
#[macro_export]
macro_rules! __record_fields {
    (
        $(#[$m:meta])* $vis:vis struct $name:ident : $size:literal;
        { $( $(#[$fm:meta])* $field:ident @ $off:tt : $t:ty ),* }
    ) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        $vis struct $name {
            $( $field: $t, )*
        }

        impl Default for $name {
            fn default() -> Self {
                Self::__from_retail(&[0; $size])
            }
        }

        $crate::__record_consts!($name, $size, 0, true; $( $field @ $off : $t ),*);

        $crate::view::paste::paste! {
            #[allow(dead_code)]
            impl $name {
                $(
                    $(#[$fm])*
                    #[inline]
                    pub fn $field(&self) -> $t {
                        self.$field
                    }
                    #[doc = concat!("Sets `", stringify!($field), "`.")]
                    #[inline]
                    pub fn [<set_ $field>](&mut self, v: $t) {
                        self.$field = v;
                    }
                )*
                fn __from_retail(b: &[u8]) -> Self {
                    Self {
                        $( $field: {
                            let at = ($off) as usize;
                            <$t as $crate::Field>::decode(&b[at..at + <$t as $crate::Field>::SIZE])
                        }, )*
                    }
                }
                fn __to_retail(&self) -> Vec<u8> {
                    let mut out = vec![0u8; $size];
                    $( {
                        let at = ($off) as usize;
                        <$t as $crate::Field>::encode(self.$field, &mut out[at..at + <$t as $crate::Field>::SIZE]);
                    } )*
                    out
                }
            }
        }

        impl ::sim_world::Record for $name {
            fn write(&self, w: &mut ::sim_world::Writer) {
                $( {
                    let mut buf = [0u8; $crate::MAX_FIELD];
                    let n = <$t as $crate::Field>::SIZE;
                    <$t as $crate::Field>::encode(self.$field, &mut buf[..n]);
                    w.bytes(&buf[..n]);
                } )*
            }
            fn read(r: &mut ::sim_world::Reader<'_>) -> Result<Self, ::sim_world::RestoreError> {
                Ok(Self {
                    $( $field: <$t as $crate::Field>::decode(r.take(<$t as $crate::Field>::SIZE)?), )*
                })
            }
        }
    };
}

#[cfg(test)]
mod tests;
