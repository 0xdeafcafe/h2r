//! What the Index has of a node's edges, as the groups of its Links column:
//! `node.column` and the panes of a tag's links read it.

use serde_json::{Value, json};

use crate::app::graph::{Address, Index};

/// The groups of a column, in the order they are drawn.
pub(crate) struct Groups<'a> {
    pub(crate) out: Vec<Value>,
    pub(crate) ix: Option<&'a Index>,
}

impl Groups<'_> {
    pub(crate) fn push(&mut self, edge: &str, ty: Option<&str>, count: usize, items: &[Address]) {
        if count == 0 {
            return;
        }
        self.out.push(json!({
            "edge": edge,
            "type": ty,
            "count": count,
            "items": items.iter().map(|a| super::chip(a, self.ix)).collect::<Vec<_>>(),
        }));
    }
}

/// The Index's edges of a node, as groups.
pub(crate) fn index_groups(ix: &Index, a: &Address, limit: usize, g: &mut Groups) {
    let Some((out, inn)) = ix.links(a, limit) else {
        return;
    };
    let (out, inn) = (out.json(None), inn.json(None));
    let sides = [
        (&out, "uses", "uses"),
        (&out, "holds", "holds"),
        (&inn, "uses", "used by"),
        (&inn, "holds", "held by"),
        (&out, "in", "in maps"),
        (&inn, "in", "holds"),
    ];
    for (side, edge, label) in sides {
        let Some(types) = side[edge].as_object() else {
            continue;
        };
        for (ty, v) in types {
            let items: Vec<Address> = v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().and_then(|t| Address::parse(t).ok()))
                .collect();
            g.push(label, Some(ty), v["count"].as_u64().unwrap_or(0) as usize, &items);
        }
    }
}
