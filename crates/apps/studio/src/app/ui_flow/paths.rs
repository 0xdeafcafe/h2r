//! The ways from one screen to another: each goes through a screen once,
//! and the shortest come first.

use std::collections::VecDeque;

use super::{ANYWHERE, Graph, Kind, To};

/// One press of a way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub from: usize,
    /// The link it takes; none is B, back to a screen that opened it.
    pub link: Option<usize>,
    pub to: usize,
}

/// The ways there are, and whether there are more than were asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ways {
    pub ways: Vec<Vec<Step>>,
    pub more: bool,
}

/// How many steps of the search are taken at the most, over all lengths:
/// the graph has loops, and a pair far apart has thousands of ways.
const WORK: usize = 200_000;

/// The steps out of every screen. Of several links to one screen, the first
/// is taken: they are one way. B goes back only where no button goes too.
fn steps(graph: &Graph) -> Vec<Vec<Step>> {
    let mut out: Vec<Vec<Step>> = vec![Vec::new(); graph.screens.len()];
    let mut add = |step: Step| {
        let steps: &mut Vec<Step> = &mut out[step.from];
        if step.from != step.to && !steps.iter().any(|s| s.to == step.to) {
            steps.push(step);
        }
    };
    for (n, l) in graph.links.iter().enumerate() {
        if let To::Screen(to) = l.to {
            add(Step { from: l.from, link: Some(n), to });
        }
    }
    for l in &graph.links {
        if let To::Screen(on) = l.to
            && graph.screens[l.from].kind != Kind::Place
            && graph.goes_back(on)
        {
            add(Step { from: on, link: None, to: l.from });
        }
    }
    out
}

/// Every way from `from` to `to`, `most` at the most.
pub fn between(graph: &Graph, from: usize, to: usize, most: usize) -> Ways {
    let mut found = Ways::default();
    if from == to {
        return found;
    }
    let steps = steps(graph);
    let left = distances(&steps, to);
    let Some(least) = left[from] else { return found };
    let mut work = 0;
    // Nothing is longer than through every screen once.
    for long in least..graph.screens.len() {
        let mut on = vec![false; graph.screens.len()];
        on[from] = true;
        // What opens anywhere is a start, not a place on the way.
        if let Some(any) = graph.at(ANYWHERE) {
            on[any] = true;
        }
        let mut walk = Walk { steps: &steps, left: &left, to, most, work: &mut work, on, way: Vec::new(), found: &mut found };
        if !walk.go(from, long) {
            found.more = true;
            break;
        }
    }
    found
}

/// How many steps each screen is from `to`, at the least.
fn distances(steps: &[Vec<Step>], to: usize) -> Vec<Option<usize>> {
    let mut back: Vec<Vec<usize>> = vec![Vec::new(); steps.len()];
    for s in steps.iter().flatten() {
        back[s.to].push(s.from);
    }
    let mut left = vec![None; steps.len()];
    left[to] = Some(0);
    let mut open = VecDeque::from([to]);
    while let Some(n) = open.pop_front() {
        for from in &back[n] {
            if left[*from].is_none() {
                left[*from] = left[n].map(|d| d + 1);
                open.push_back(*from);
            }
        }
    }
    left
}

struct Walk<'a> {
    steps: &'a [Vec<Step>],
    left: &'a [Option<usize>],
    to: usize,
    most: usize,
    work: &'a mut usize,
    on: Vec<bool>,
    way: Vec<Step>,
    found: &'a mut Ways,
}

impl Walk<'_> {
    /// Finds the ways of exactly `long` more steps from `at`. Whether the
    /// search may go on.
    fn go(&mut self, at: usize, long: usize) -> bool {
        if at == self.to {
            if long == 0 {
                if self.found.ways.len() == self.most {
                    return false;
                }
                self.found.ways.push(self.way.clone());
            }
            return true;
        }
        let steps = self.steps;
        for step in &steps[at] {
            if self.on[step.to] || self.left[step.to].is_none_or(|d| d + 1 > long) {
                continue;
            }
            *self.work += 1;
            if *self.work > WORK {
                return false;
            }
            self.on[step.to] = true;
            self.way.push(*step);
            let on = self.go(step.to, long - 1);
            self.way.pop();
            self.on[step.to] = false;
            if !on {
                return false;
            }
        }
        true
    }
}
