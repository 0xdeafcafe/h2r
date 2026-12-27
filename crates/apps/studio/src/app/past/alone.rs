//! What History does not have in the browser: other agents, and Git.

use super::act::Verdict;
use super::read::Source;
use super::{Art, Detail, Entry};
use crate::App;

#[derive(Clone, Debug, Default)]
pub(super) struct Commits;

const NOTHING: &str = "Nothing waits here";

impl App {
    pub(super) fn past_reviews_rev(&mut self, _: bool) -> (u64, usize, usize) {
        (0, 0, 0)
    }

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

    pub(super) fn past_review_leave_out(&mut self, _: u64, _: usize, _: bool) -> Result<(), String> {
        Err(NOTHING.into())
    }

    pub(super) fn past_open_review(&mut self, _: u64) -> Result<(), String> {
        Err(NOTHING.into())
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
