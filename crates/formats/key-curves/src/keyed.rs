//! A value that has keys only when somebody gave it some.

use std::{fmt, marker::PhantomData};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{
        self, IntoDeserializer, MapAccess, SeqAccess, Visitor,
        value::{MapAccessDeserializer, SeqAccessDeserializer},
    },
};

use crate::{Curve, Key, Problem, Value};

/// A property of something on a timeline. In a file, a fixed one is just
/// its value (`focal: 35`) and a keyed one is a curve (`focal: {keys: [..]}`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Keyed<V> {
    /// The same all the time.
    Fixed(V),
    /// Changes by keys.
    Curve(Curve<V>),
}

impl<V: Default> Default for Keyed<V> {
    fn default() -> Self {
        Keyed::Fixed(V::default())
    }
}

impl<V: Value> Keyed<V> {
    /// The value at a time.
    pub fn at(&self, t: f64) -> V {
        match self {
            Keyed::Fixed(v) => *v,
            Keyed::Curve(c) => c.at(t),
        }
    }

    /// The value at a time that comes round every `every`, as the hours of a
    /// day do: after the last key it goes on to the first of the next round,
    /// so where one round ends and the next begins is no jump.
    pub fn at_round(&self, t: f64, every: f64) -> V {
        let Keyed::Curve(curve) = self else {
            return self.at(t);
        };
        let (first, last) = curve.span();
        if (first..=last).contains(&t) || curve.keys().len() < 2 {
            return curve.at(t);
        }
        let rounds = [-every, 0.0, every].into_iter().flat_map(|by| {
            curve.keys().iter().map(move |k| Key {
                at: k.at + by,
                ..*k
            })
        });
        // Keys at the start and at the end are one time; the first of them
        // is dropped, so the last of a round leads into the next.
        let mut keys: Vec<Key<V>> = Vec::new();
        for key in rounds {
            if keys.last().is_none_or(|was| key.at > was.at) {
                keys.push(key);
            }
        }
        Curve::new(keys).map_or_else(|_| curve.at(t), |c| c.at(t))
    }

    /// Whether it has keys.
    pub fn is_keyed(&self) -> bool {
        matches!(self, Keyed::Curve(_))
    }

    pub fn curve(&self) -> Option<&Curve<V>> {
        match self {
            Keyed::Fixed(_) => None,
            Keyed::Curve(c) => Some(c),
        }
    }

    pub fn curve_mut(&mut self) -> Option<&mut Curve<V>> {
        match self {
            Keyed::Fixed(_) => None,
            Keyed::Curve(c) => Some(c),
        }
    }

    /// What changing the value in a panel does with the playhead at `t`: a
    /// keyed one gets a key there, a fixed one changes everywhere.
    pub fn set(&mut self, t: f64, value: V) -> Result<(), Problem> {
        match self {
            Keyed::Fixed(v) => {
                if !value.is_finite() {
                    return Err(Problem::NotFinite { at: t });
                }
                *v = value;
            }
            Keyed::Curve(c) => {
                c.set(t, value)?;
            }
        }
        Ok(())
    }

    /// Puts a key at `t` with the value it has there. A fixed value becomes
    /// a curve.
    pub fn key(&mut self, t: f64) -> Result<(), Problem> {
        let value = self.at(t);
        match self {
            Keyed::Fixed(_) => *self = Keyed::Curve(Curve::one(t, value)?),
            Keyed::Curve(c) => {
                if c.insert(t).is_none() {
                    c.set(t, value)?;
                }
            }
        }
        Ok(())
    }

    /// Takes the key at exactly `t` away, and says whether there was one.
    /// Without its last key it is fixed at that key's value.
    pub fn unkey(&mut self, t: f64) -> bool {
        let Keyed::Curve(c) = self else { return false };
        let Some(i) = c.key_at(t) else { return false };
        let value = c.keys()[i].value;
        if !c.remove(i) {
            *self = Keyed::Fixed(value);
        }
        true
    }

    /// Takes every key away and fixes it at the value it has at `t`.
    pub fn fix(&mut self, t: f64) {
        *self = Keyed::Fixed(self.at(t));
    }
}

impl<V> From<V> for Keyed<V> {
    fn from(value: V) -> Self {
        Keyed::Fixed(value)
    }
}

impl<'de, V: Value + Deserialize<'de>> Deserialize<'de> for Keyed<V> {
    /// A map is a curve and anything else is the value, so a mistake inside
    /// a curve is reported as that mistake.
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Either<V>(PhantomData<V>);

        impl<'de, V: Value + Deserialize<'de>> Visitor<'de> for Either<V> {
            type Value = Keyed<V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a value, or a curve with keys")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Keyed<V>, A::Error> {
                Curve::deserialize(MapAccessDeserializer::new(map)).map(Keyed::Curve)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Keyed<V>, A::Error> {
                fixed(V::deserialize(SeqAccessDeserializer::new(seq))?)
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Keyed<V>, E> {
                number(v)
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Keyed<V>, E> {
                number(v)
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Keyed<V>, E> {
                number(v)
            }
        }

        /// Names the error type, which the compiler can't work out.
        fn number<'de, V, E>(v: impl IntoDeserializer<'de, E>) -> Result<Keyed<V>, E>
        where
            V: Value + Deserialize<'de>,
            E: de::Error,
        {
            fixed(V::deserialize(v.into_deserializer())?)
        }

        fn fixed<V: Value, E: de::Error>(value: V) -> Result<Keyed<V>, E> {
            if value.is_finite() {
                Ok(Keyed::Fixed(value))
            } else {
                Err(E::custom("the value isn't a finite number"))
            }
        }

        from.deserialize_any(Either(PhantomData))
    }
}
