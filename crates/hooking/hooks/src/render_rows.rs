//! Extension points in a native frame, after records are built, before
//! each view is extracted, and after the last view.
use std::sync::Arc;
use runtime::Runtime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    Start,
    View,
    ViewEnd,
    End,
}

#[derive(Clone, Copy, Debug)]
pub struct Records {
    pub base: u32,
    pub count: u32,
}

pub type Callback = dyn Fn(&Runtime, &mut Records) + Send + Sync;

#[derive(Clone)]
pub struct Row {
    pub feature: &'static str,
    pub at: At,
    pub label: &'static str,
    pub(crate) run: Arc<Callback>,
}

pub fn run(rt: &Runtime, at: At, records: &mut Records) {
    if let Some(rows) = rt.read_dispatch(|d| d.plan_data::<Vec<Row>>()) {
        for row in rows.iter().filter(|row| row.at == at) {
            (row.run)(rt, records);
        }
    }
}
