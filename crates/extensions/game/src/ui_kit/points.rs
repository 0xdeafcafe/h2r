//! The data points a feature registers by name for UI data to read
//! (docs/game/ui-primitives.md, "Data points"; slice B2).
//!
//! A point is a name and a function the feature owns. A screen, a row's
//! `when` or a primitive reads it by name; a name no feature registered
//! is a named error ([`PointError::Unbound`]), never a silent default.
//! Only the `value` kind is here; `list`, `point` and `setter` join the
//! same [`Points`] with the rest of the slice.
//!
//! ```ignore
//! points::global().value("pause.game_setup", || Value::Bool(offered()))?;
//! let on = points::global().get_bool("pause.game_setup")?;
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

/// What a `value` point carries (ui-primitives.md: "a number, fraction,
/// bool or string").
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Bool(bool),
    Text(String),
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Self::Number(v)
    }
}

impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Self::Number(f64::from(v))
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::Text(v.to_owned())
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

/// The kinds a point has; the doc's table lists four, built one slice at
/// a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Value,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Value => "value",
        })
    }
}

/// Why a point was not read or not registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PointError {
    /// No feature registered this name.
    Unbound(String),
    /// The name is taken by a point already.
    Duplicate(String),
    /// The point holds another type than the read asked for.
    Type { name: String, wanted: &'static str },
}

impl fmt::Display for PointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unbound(n) => write!(f, "no feature registered the data point `{n}`"),
            Self::Duplicate(n) => write!(f, "the data point `{n}` is registered twice"),
            Self::Type { name, wanted } => write!(f, "the data point `{name}` is not a {wanted}"),
        }
    }
}

impl std::error::Error for PointError {}

type ValueFn = Arc<dyn Fn() -> Value + Send + Sync>;

/// The registry: names to the functions features gave.
#[derive(Default)]
pub struct Points {
    values: Mutex<BTreeMap<String, ValueFn>>,
}

impl Points {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, ValueFn>> {
        self.values.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Registers a `value` point; a second registration of the name is an
    /// error, so two features cannot answer one name.
    pub fn value(
        &self,
        name: &str,
        read: impl Fn() -> Value + Send + Sync + 'static,
    ) -> Result<(), PointError> {
        let mut values = self.lock();
        if values.contains_key(name) {
            return Err(PointError::Duplicate(name.to_owned()));
        }
        values.insert(name.to_owned(), Arc::new(read));
        Ok(())
    }

    /// Registers, or replaces, a `value` point: for a feature built again
    /// in one process.
    pub fn set_value(&self, name: &str, read: impl Fn() -> Value + Send + Sync + 'static) {
        self.lock().insert(name.to_owned(), Arc::new(read));
    }

    /// Whether a point of `kind` is registered under `name`.
    pub fn knows(&self, kind: Kind, name: &str) -> bool {
        match kind {
            Kind::Value => self.lock().contains_key(name),
        }
    }

    /// The registered names of a kind, in order.
    pub fn names(&self, kind: Kind) -> Vec<String> {
        match kind {
            Kind::Value => self.lock().keys().cloned().collect(),
        }
    }

    /// The value now. The function runs outside the registry's lock, so it
    /// may read other points.
    pub fn get(&self, name: &str) -> Result<Value, PointError> {
        let read = self
            .lock()
            .get(name)
            .cloned()
            .ok_or_else(|| PointError::Unbound(name.to_owned()))?;
        Ok(read())
    }

    pub fn get_bool(&self, name: &str) -> Result<bool, PointError> {
        match self.get(name)? {
            Value::Bool(b) => Ok(b),
            _ => Err(PointError::Type { name: name.to_owned(), wanted: "bool" }),
        }
    }

    pub fn get_number(&self, name: &str) -> Result<f64, PointError> {
        match self.get(name)? {
            Value::Number(n) => Ok(n),
            _ => Err(PointError::Type { name: name.to_owned(), wanted: "number" }),
        }
    }

    pub fn get_text(&self, name: &str) -> Result<String, PointError> {
        match self.get(name)? {
            Value::Text(t) => Ok(t),
            _ => Err(PointError::Type { name: name.to_owned(), wanted: "string" }),
        }
    }
}

static GLOBAL: LazyLock<Points> = LazyLock::new(Points::new);

/// The registry the game's features share.
pub fn global() -> &'static Points {
    &GLOBAL
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    #[test]
    fn a_registered_value_is_read_each_time() {
        let p = Points::new();
        let flag = Arc::new(AtomicBool::new(false));
        let f = Arc::clone(&flag);
        p.value("x.on", move || f.load(Ordering::SeqCst).into()).unwrap();
        assert_eq!(p.get_bool("x.on"), Ok(false));
        flag.store(true, Ordering::SeqCst);
        assert_eq!(p.get_bool("x.on"), Ok(true));
    }

    #[test]
    fn an_unregistered_name_is_named_never_defaulted() {
        let p = Points::new();
        assert_eq!(p.get("nope"), Err(PointError::Unbound("nope".into())));
        assert!(!p.knows(Kind::Value, "nope"));
    }

    #[test]
    fn a_name_has_one_owner() {
        let p = Points::new();
        p.value("a", || 1.into()).unwrap();
        assert_eq!(p.value("a", || 2.into()), Err(PointError::Duplicate("a".into())));
        assert_eq!(p.get_number("a"), Ok(1.0));
        p.set_value("a", || 3.into());
        assert_eq!(p.get_number("a"), Ok(3.0));
    }

    #[test]
    fn a_read_of_the_wrong_type_is_an_error() {
        let p = Points::new();
        p.value("t", || "hi".into()).unwrap();
        assert_eq!(p.get_text("t").as_deref(), Ok("hi"));
        assert!(matches!(p.get_bool("t"), Err(PointError::Type { .. })));
        assert!(matches!(p.get_number("t"), Err(PointError::Type { .. })));
        assert_eq!(p.names(Kind::Value), ["t"]);
    }
}
