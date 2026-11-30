//! The data points a feature registers by name for UI data to read and
//! write (docs/rewrites/ui-prim/ui-primitives.md, "Data points"; slice B2).
//!
//! A point is a name and a function the feature owns. A screen, a row's
//! `when` or a primitive reads it by name; a name no feature registered
//! is a named error ([`PointError::Unbound`]), never a silent default.
//!
//! | Kind | Registered with | Read with |
//! |---|---|---|
//! | `value` | [`Points::value`] | [`Points::get`] |
//! | `list` | [`Points::list`] | [`Points::rows`] |
//! | `point` | [`Points::point`] | [`Points::position`] |
//! | `setter` | [`Points::setter`] | [`Points::set`] writes |
//! | `action` | [`Points::action`] | [`Points::action_id`] |
//!
//! `focus` is not registered: the hosting list gives it as `$item.focused`.
//! [`Points::frame`] reads every value, list and point once into a
//! [`Frame`], the [`crate::Values`] one layout reads.
//!
//! ```ignore
//! points::global().value("pause.game_setup", || Value::Bool(offered()))?;
//! let on = points::global().get_bool("pause.game_setup")?;
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use crate::layout::{PointRead, Values};

/// What a `value` point carries (ui-primitives.md: "a number, fraction,
/// bool or string").
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Bool(bool),
    Text(String),
}

impl Value {
    /// The number a length reads: a bool is 1 or 0, a string none.
    pub fn as_number(&self) -> Option<f32> {
        match self {
            Value::Number(n) => Some(*n as f32),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Value::Text(_) => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }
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

/// One row of a `list` point: its named fields (the `card::bound` shape).
pub type Row = BTreeMap<String, Value>;

/// The kinds a point has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Value,
    List,
    Point,
    Setter,
    Action,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Value => "value",
            Self::List => "list",
            Self::Point => "point",
            Self::Setter => "setter",
            Self::Action => "action",
        })
    }
}

/// Why a point was not read, written or registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PointError {
    /// No feature registered this name.
    Unbound(String),
    /// The name is taken by a point already (of any kind).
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
type ListFn = Arc<dyn Fn() -> Vec<Row> + Send + Sync>;
type PointFn = Arc<dyn Fn() -> Option<[f32; 2]> + Send + Sync>;
type SetterFn = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Default)]
struct Tables {
    values: BTreeMap<String, ValueFn>,
    lists: BTreeMap<String, ListFn>,
    points: BTreeMap<String, PointFn>,
    setters: BTreeMap<String, SetterFn>,
    actions: BTreeMap<String, u32>,
}

impl Tables {
    fn taken(&self, name: &str) -> bool {
        self.values.contains_key(name)
            || self.lists.contains_key(name)
            || self.points.contains_key(name)
            || self.setters.contains_key(name)
            || self.actions.contains_key(name)
    }
}

/// The registry: names to the functions features gave. One name has one
/// owner, whatever its kind.
#[derive(Default)]
pub struct Points {
    tables: Mutex<Tables>,
}

impl Points {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Tables> {
        self.tables.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Registers a `value` point; a second registration of the name is an
    /// error, so two features cannot answer one name.
    pub fn value(&self, name: &str, read: impl Fn() -> Value + Send + Sync + 'static) -> Result<(), PointError> {
        let mut t = self.lock();
        if t.taken(name) {
            return Err(PointError::Duplicate(name.to_owned()));
        }
        t.values.insert(name.to_owned(), Arc::new(read));
        Ok(())
    }

    /// Registers, or replaces, a `value` point: for a feature built again
    /// in one process.
    pub fn set_value(&self, name: &str, read: impl Fn() -> Value + Send + Sync + 'static) {
        self.lock().values.insert(name.to_owned(), Arc::new(read));
    }

    /// Registers a `list` point: its rows this tick.
    pub fn list(&self, name: &str, read: impl Fn() -> Vec<Row> + Send + Sync + 'static) -> Result<(), PointError> {
        let mut t = self.lock();
        if t.taken(name) {
            return Err(PointError::Duplicate(name.to_owned()));
        }
        t.lists.insert(name.to_owned(), Arc::new(read));
        Ok(())
    }

    /// Registers a `point` point: a screen position in canvas pixels, or
    /// `None` while the point is not on the screen (a world point behind
    /// the camera). `object_menu::follow` is the first.
    pub fn point(&self, name: &str, read: impl Fn() -> Option<[f32; 2]> + Send + Sync + 'static) -> Result<(), PointError> {
        let mut t = self.lock();
        if t.taken(name) {
            return Err(PointError::Duplicate(name.to_owned()));
        }
        t.points.insert(name.to_owned(), Arc::new(read));
        Ok(())
    }

    /// Registers a `setter` point: where a press writes a value back.
    pub fn setter(&self, name: &str, write: impl Fn(Value) + Send + Sync + 'static) -> Result<(), PointError> {
        let mut t = self.lock();
        if t.taken(name) {
            return Err(PointError::Duplicate(name.to_owned()));
        }
        t.setters.insert(name.to_owned(), Arc::new(write));
        Ok(())
    }

    /// Registers an `action` point: the id on the `act:` table a press
    /// sends.
    pub fn action(&self, name: &str, id: u32) -> Result<(), PointError> {
        let mut t = self.lock();
        if t.taken(name) {
            return Err(PointError::Duplicate(name.to_owned()));
        }
        t.actions.insert(name.to_owned(), id);
        Ok(())
    }

    /// Whether a point of `kind` is registered under `name`.
    pub fn knows(&self, kind: Kind, name: &str) -> bool {
        let t = self.lock();
        match kind {
            Kind::Value => t.values.contains_key(name),
            Kind::List => t.lists.contains_key(name),
            Kind::Point => t.points.contains_key(name),
            Kind::Setter => t.setters.contains_key(name),
            Kind::Action => t.actions.contains_key(name),
        }
    }

    /// The registered names of a kind, in order.
    pub fn names(&self, kind: Kind) -> Vec<String> {
        let t = self.lock();
        match kind {
            Kind::Value => t.values.keys().cloned().collect(),
            Kind::List => t.lists.keys().cloned().collect(),
            Kind::Point => t.points.keys().cloned().collect(),
            Kind::Setter => t.setters.keys().cloned().collect(),
            Kind::Action => t.actions.keys().cloned().collect(),
        }
    }

    /// The value now. The function runs outside the registry's lock, so it
    /// may read other points.
    pub fn get(&self, name: &str) -> Result<Value, PointError> {
        let read = self.lock().values.get(name).cloned().ok_or_else(|| PointError::Unbound(name.to_owned()))?;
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

    /// The rows of list `name` now.
    pub fn rows(&self, name: &str) -> Result<Vec<Row>, PointError> {
        let read = self.lock().lists.get(name).cloned().ok_or_else(|| PointError::Unbound(name.to_owned()))?;
        Ok(read())
    }

    /// Point `name`'s screen position now; `Ok(None)` is registered and off
    /// the screen.
    pub fn position(&self, name: &str) -> Result<Option<[f32; 2]>, PointError> {
        let read = self.lock().points.get(name).cloned().ok_or_else(|| PointError::Unbound(name.to_owned()))?;
        Ok(read())
    }

    /// Writes `value` through setter `name`.
    pub fn set(&self, name: &str, value: Value) -> Result<(), PointError> {
        let write = self.lock().setters.get(name).cloned().ok_or_else(|| PointError::Unbound(name.to_owned()))?;
        write(value);
        Ok(())
    }

    /// The action id of `name`.
    pub fn action_id(&self, name: &str) -> Result<u32, PointError> {
        self.lock().actions.get(name).copied().ok_or_else(|| PointError::Unbound(name.to_owned()))
    }

    /// Every value, list and point read once: what one layout reads. A
    /// list's `focused` field is the hosting list's, when its rows carry it.
    pub fn frame(&self) -> Frame {
        let (values, lists, points) = {
            let t = self.lock();
            (t.values.clone(), t.lists.clone(), t.points.clone())
        };
        Frame {
            values: values.into_iter().map(|(n, f)| (n, f())).collect(),
            lists: lists.into_iter().map(|(n, f)| (n, f())).collect(),
            points: points.into_iter().map(|(n, f)| (n, f())).collect(),
        }
    }
}

/// One tick's reads of the registry, as the values a layout reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub values: BTreeMap<String, Value>,
    pub lists: BTreeMap<String, Vec<Row>>,
    pub points: BTreeMap<String, Option<[f32; 2]>>,
}

impl Values for Frame {
    fn number(&self, name: &str) -> Option<f32> {
        self.values.get(name).and_then(Value::as_number)
    }

    fn text(&self, name: &str) -> Option<String> {
        self.values.get(name).and_then(Value::as_text).map(str::to_owned)
    }

    fn rows(&self, list: &str) -> Option<usize> {
        self.lists.get(list).map(Vec::len)
    }

    fn item_number(&self, list: &str, row: usize, field: &str) -> Option<f32> {
        self.lists.get(list)?.get(row)?.get(field)?.as_number()
    }

    fn item_text(&self, list: &str, row: usize, field: &str) -> Option<String> {
        self.lists.get(list)?.get(row)?.get(field)?.as_text().map(str::to_owned)
    }

    fn point(&self, name: &str) -> PointRead {
        match self.points.get(name) {
            None => PointRead::Unbound,
            Some(None) => PointRead::Hidden,
            Some(Some(at)) => PointRead::At(*at),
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
        assert_eq!(p.rows("nope"), Err(PointError::Unbound("nope".into())));
        assert_eq!(p.position("nope"), Err(PointError::Unbound("nope".into())));
        assert_eq!(p.set("nope", 1.into()), Err(PointError::Unbound("nope".into())));
        assert_eq!(p.action_id("nope"), Err(PointError::Unbound("nope".into())));
        assert!(!p.knows(Kind::Value, "nope"));
    }

    #[test]
    fn a_name_has_one_owner_of_any_kind() {
        let p = Points::new();
        p.value("a", || 1.into()).unwrap();
        assert_eq!(p.value("a", || 2.into()), Err(PointError::Duplicate("a".into())));
        assert_eq!(p.list("a", Vec::new), Err(PointError::Duplicate("a".into())));
        assert_eq!(p.action("a", 4), Err(PointError::Duplicate("a".into())));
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

    #[test]
    fn lists_points_setters_and_actions_register_and_answer() {
        let p = Points::new();
        p.list("marks", || vec![Row::from([("at".to_owned(), 0.2.into()), ("kind".to_owned(), "kill".into())])]).unwrap();
        p.point("floating.at", || Some([10.0, 20.0])).unwrap();
        p.point("floating.behind", || None).unwrap();
        let seen = Arc::new(Mutex::new(None));
        let s = Arc::clone(&seen);
        p.setter("seek", move |v| *s.lock().unwrap() = Some(v)).unwrap();
        p.action("close", 9).unwrap();

        assert_eq!(p.rows("marks").unwrap().len(), 1);
        assert_eq!(p.position("floating.at"), Ok(Some([10.0, 20.0])));
        assert_eq!(p.position("floating.behind"), Ok(None));
        p.set("seek", 0.5.into()).unwrap();
        assert_eq!(*seen.lock().unwrap(), Some(Value::Number(0.5)));
        assert_eq!(p.action_id("close"), Ok(9));
        assert_eq!(p.names(Kind::List), ["marks"]);
        assert!(p.knows(Kind::Setter, "seek") && p.knows(Kind::Action, "close"));
    }

    #[test]
    fn a_frame_is_the_values_one_layout_reads() {
        let p = Points::new();
        p.value("position", || 0.25.into()).unwrap();
        p.value("label", || "hi".into()).unwrap();
        p.list("marks", || vec![Row::from([("at".to_owned(), 0.2.into())]), Row::from([("at".to_owned(), 0.8.into())])]).unwrap();
        p.point("here", || Some([1.0, 2.0])).unwrap();
        p.point("gone", || None).unwrap();
        let f = p.frame();
        assert_eq!(f.number("position"), Some(0.25));
        assert_eq!(f.text("label").as_deref(), Some("hi"));
        assert_eq!(f.rows("marks"), Some(2));
        assert_eq!(f.item_number("marks", 1, "at"), Some(0.8));
        assert_eq!(f.item_number("marks", 2, "at"), None);
        assert_eq!(f.point("here"), PointRead::At([1.0, 2.0]));
        assert_eq!(f.point("gone"), PointRead::Hidden);
        assert_eq!(f.point("none"), PointRead::Unbound);
    }
}
