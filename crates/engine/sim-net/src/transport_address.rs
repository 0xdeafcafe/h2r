//! Transport addresses and the platform's socket addresses. A transport
//! address is in host byte order, a socket address in network byte order.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

/// The 16-bit groups of an IPv6 address.
pub const GROUPS: u32 = 8;
/// The words of a transport address: the address, then its port and length.
const ADDRESS_WORDS: u32 = 5;

impl Family {
    /// The bytes of the address itself, which a transport address records.
    pub const fn address_length(self) -> u16 {
        match self {
            Self::V4 => 4,
            Self::V6 => 16,
        }
    }

    /// The bytes of the whole socket address.
    pub const fn socket_length(self) -> u32 {
        match self {
            Self::V4 => 0x10,
            Self::V6 => 0x1c,
        }
    }

    /// The platform's address family number.
    pub const fn platform_family(self) -> u16 {
        match self {
            Self::V4 => 2,
            Self::V6 => 23,
        }
    }

    fn from_address_length(length: i16) -> Option<Self> {
        [Self::V4, Self::V6]
            .into_iter()
            .find(|family| i32::from(family.address_length()) == i32::from(length))
    }

    fn from_socket_length(length: u32) -> Option<Self> {
        [Self::V4, Self::V6]
            .into_iter()
            .find(|family| family.socket_length() == length)
    }
}

/// An address read in one form and stored in the other.
pub trait AddressCopy {
    type Error;
    fn ipv4(&mut self) -> Result<u32, Self::Error>;
    fn store_ipv4(&mut self, address: u32) -> Result<(), Self::Error>;
    fn group(&mut self, group: u32) -> Result<u16, Self::Error>;
    fn store_group(&mut self, group: u32, value: u16) -> Result<(), Self::Error>;
    fn port(&mut self, family: Family) -> Result<u16, Self::Error>;
    /// Stores the port and the length that goes with the family.
    fn store_port(&mut self, family: Family, port: u16) -> Result<(), Self::Error>;
}

pub trait SocketAddressCopy: AddressCopy {
    fn clear_socket_length(&mut self) -> Result<(), Self::Error>;
    fn address_length(&mut self) -> Result<i16, Self::Error>;
    fn store_family(&mut self, family: Family) -> Result<(), Self::Error>;
}

pub trait TransportAddressCopy: AddressCopy {
    /// Clears one word of the transport address.
    fn clear_word(&mut self, word: u32) -> Result<(), Self::Error>;
}

fn copy_swapped<C: AddressCopy>(copy: &mut C, family: Family) -> Result<(), C::Error> {
    match family {
        Family::V4 => {
            let address = copy.ipv4()?;
            copy.store_ipv4(address.swap_bytes())?;
        }
        Family::V6 => {
            for group in 0..GROUPS {
                let value = copy.group(group)?;
                copy.store_group(group, value.swap_bytes())?;
            }
        }
    }
    let port = copy.port(family)?;
    copy.store_port(family, port.swap_bytes())
}

/// Builds the socket address of a transport address, if it holds an address.
pub fn to_socket_address<C: SocketAddressCopy>(copy: &mut C) -> Result<Option<Family>, C::Error> {
    copy.clear_socket_length()?;
    let family = Family::from_address_length(copy.address_length()?);
    if let Some(family) = family {
        copy.store_family(family)?;
        copy_swapped(copy, family)?;
    }
    Ok(family)
}

/// Builds the transport address of a socket address of `length` bytes, or
/// clears it when no family has that length.
pub fn to_transport_address<C: TransportAddressCopy>(
    copy: &mut C,
    length: u32,
) -> Result<Option<Family>, C::Error> {
    let family = Family::from_socket_length(length);
    match family {
        Some(family) => copy_swapped(copy, family)?,
        None => {
            for word in 0..ADDRESS_WORDS {
                copy.clear_word(word)?;
            }
        }
    }
    Ok(family)
}
