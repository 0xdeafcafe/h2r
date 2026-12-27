//! What is wrong with how the screens link: those nothing comes to, those
//! with no way back, links to a screen that is not there, and presses
//! nobody has read.

use serde::Serialize;

use super::{Graph, Kind, To, area};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wrong {
    /// A link names a screen there is none of.
    Missing,
    /// No way in from the start of the game or from any moment of it.
    Unreached,
    /// B does nothing on it, and no button leaves it.
    NoWayBack,
    /// Nobody has read where the press goes.
    Unread,
}

impl Wrong {
    pub const ALL: [Self; 4] = [Self::Missing, Self::Unreached, Self::NoWayBack, Self::Unread];

    pub fn words(self) -> &'static str {
        match self {
            Self::Missing => "Goes to a screen that isn't there",
            Self::Unreached => "Nothing opens it",
            Self::NoWayBack => "No way back",
            Self::Unread => "Not known where it goes",
        }
    }

    /// It is broken, and not only unknown.
    pub fn error(self) -> bool {
        matches!(self, Self::Missing | Self::NoWayBack)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub what: Wrong,
    pub screen: usize,
    pub link: Option<usize>,
    pub text: String,
}

/// Everything found, the worst first. Samples are not looked at: they show
/// the kit's parts, and nothing in the game opens them.
pub fn check(graph: &Graph) -> Vec<Finding> {
    let reached = graph.reached();
    let samples = area("samples");
    let mut out = Vec::new();
    for (n, link) in graph.links.iter().enumerate() {
        let screen = &graph.screens[link.from];
        let mut found = |what, text| out.push(Finding { what, screen: link.from, link: Some(n), text });
        match &link.to {
            To::Missing(id) => found(Wrong::Missing, format!("{}: \"{}\" goes to {id}, and there is no such screen", screen.name, link.words)),
            To::Unread => found(Wrong::Unread, format!("{}: nobody has read where \"{}\" goes", screen.name, link.words)),
            _ => {}
        }
    }
    for (n, screen) in graph.screens.iter().enumerate() {
        if screen.kind == Kind::Place || screen.area == samples {
            continue;
        }
        let mut found = |what, text| out.push(Finding { what, screen: n, link: None, text });
        if !reached.contains(&n) {
            let by: Vec<&str> = graph.openers(n).map(|(_, l)| graph.screens[l.from].name.as_str()).collect();
            found(
                Wrong::Unreached,
                match by.first() {
                    None => format!("{}: no screen, press or moment opens it", screen.name),
                    Some(by) => format!("{}: only {by} opens it, and nothing opens that", screen.name),
                },
            );
        }
        let leaves = |to: &To| matches!(to, To::Back | To::Missing(_) | To::Unread) || matches!(to, To::Screen(t) if *t != n);
        if !graph.goes_back(n) && !graph.out(n).any(|(_, l)| leaves(&l.to)) {
            found(Wrong::NoWayBack, format!("{}: B does nothing on it, and no button leaves it", screen.name));
        }
    }
    out.sort_by_key(|f| f.what);
    out
}
