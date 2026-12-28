//! What a person does, by the part of them that does it. Two things of one
//! lane are never at once: the newer takes its time from the older.

use short_film::{Action, ActionKind, Hand, Span};

use crate::LEAST;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane {
    Body,
    Head,
    LeftHand,
    RightHand,
    Face,
}

pub fn lane_of(what: &ActionKind) -> Lane {
    match what {
        ActionKind::Play { .. } | ActionKind::Walk { .. } | ActionKind::Hug { .. } => Lane::Body,
        ActionKind::Look { .. } => Lane::Head,
        ActionKind::Reach { hand: Hand::Left, .. } => Lane::LeftHand,
        ActionKind::Reach { hand: Hand::Right, .. } => Lane::RightHand,
        ActionKind::Face { .. } => Lane::Face,
    }
}

/// `span` of `lane` with nothing in it. What was there ends before it, or
/// starts after it. A walk is not cut in two: it would be walked twice.
pub(crate) fn clear(actions: &mut Vec<Action>, lane: Lane, span: Span) {
    let mut out = Vec::with_capacity(actions.len() + 1);
    for action in actions.drain(..) {
        if lane_of(&action.what) != lane || action.span.to <= span.from || action.span.from >= span.to {
            out.push(action);
            continue;
        }
        let before = span.from - action.span.from;
        let after = action.span.to - span.to;
        let twice = before >= LEAST && matches!(action.what, ActionKind::Walk { .. });
        if after >= LEAST && !twice {
            out.push(Action { span: Span { from: span.to, to: action.span.to }, what: action.what.clone() });
        }
        if before >= LEAST {
            out.push(Action { span: Span { from: action.span.from, to: span.from }, what: action.what });
        }
    }
    *actions = out;
}

/// Put `action` in, over what its lane has there.
pub(crate) fn lay(actions: &mut Vec<Action>, action: Action) {
    clear(actions, lane_of(&action.what), action.span);
    actions.push(action);
    actions.sort_by(|a, b| a.span.from.total_cmp(&b.span.from));
}
