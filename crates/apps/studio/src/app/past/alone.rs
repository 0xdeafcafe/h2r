//! What History does not have in the browser: other agents, Git, and maps
//! that another took the place of.

use std::collections::VecDeque;

use super::act::{Marks, Verdict};
use super::kept::{Kept, Of, Reader};
use super::read::Source;
use super::{Art, Detail, Entry, Thing};
use crate::App;

#[derive(Clone, Debug, Default)]
pub(super) struct Commits;

/// There is no other Studio that could draw what an entry changed.
#[derive(Clone, Debug, Default)]
pub(super) struct Shots;

/// A map made in a page has its number in its name where that is taken.
#[derive(Clone, Debug, Default)]
pub(super) struct Maps;

impl Maps {
    pub fn read(_: &std::path::Path) -> Result<Self, String> {
        Ok(Self)
    }

    pub fn is_after(&self, _: u64, _: &Marks) -> bool {
        false
    }

    pub fn marks(&self) -> Marks {
        Marks::new()
    }

    pub fn entries(&self) -> Vec<(Entry, Source)> {
        Vec::new()
    }
}

/// Journals read as they are asked for: there is no other thread.
#[derive(Clone, Debug, Default)]
pub(super) struct Coming(VecDeque<(String, Result<Kept, String>)>);

impl Coming {
    pub fn read(&mut self, list: Vec<Of>) -> Result<(), String> {
        self.0 = list.into_iter().map(|of| (of.package.clone(), Reader::new(of).step(usize::MAX))).collect();
        Ok(())
    }

    pub fn take(&mut self) -> Vec<(String, Result<Kept, String>)> {
        self.0.drain(..).collect()
    }

    pub fn wait(&mut self) -> Option<(String, Result<Kept, String>)> {
        self.0.pop_front()
    }
}

const NOTHING: &str = "Nothing waits here";

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn past_reviews_rev(&mut self, _: bool) -> (u64, usize, usize) {
        (0, 0, 0)
    }

    pub(super) fn past_drawn(&mut self) {}

    pub(super) fn past_draw(&mut self, _: &str, _: &str) {}

    pub(super) fn past_ask(&mut self, _: &str, _: &str, _: &Thing, _: bool) -> Option<Result<(), String>> {
        None
    }

    pub(super) fn past_ask_small(&mut self, _: &str, _: &[Thing]) {}

    pub(super) fn past_reviews(&mut self) -> Vec<(Entry, Source)> {
        Vec::new()
    }

    pub(super) fn past_review_detail(&mut self, _: u64) -> Detail {
        Detail::default()
    }

    pub(super) fn past_review_picture(&self, _: u64) -> Option<Art> {
        None
    }

    pub(super) fn past_verdict(&mut self, _: &str, _: Verdict) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_review_again(&mut self, _: u64) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_review_leave_out(&mut self, _: u64, _: usize, _: bool) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_open_review(&mut self, _: u64) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_map_rename(&mut self, _: u64, _: &str) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_map_detail(&self, _: u64) -> Detail {
        Detail::default()
    }

    pub(super) fn past_map_undo(&mut self, _: u64) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_map_open(&mut self, _: u64) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_maps_since(&self, _: &Source, _: &str) -> Vec<Thing> {
        Vec::new()
    }

    pub(super) fn past_maps_go(&mut self, _: &Source, _: &str, _: Option<&Thing>) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    pub(super) fn past_commits_rev(&mut self) -> u64 {
        0
    }

    pub(super) fn past_commit_entries(&self) -> Vec<(Entry, Source)> {
        Vec::new()
    }

    pub(super) fn past_commit_detail(&self, _: &str, _: &str) -> Detail {
        Detail::default()
    }
}
