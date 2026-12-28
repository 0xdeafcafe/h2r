use std::ops::Range;

use regex::{Captures, Error, Regex, RegexBuilder};

use crate::buffer::{Buffer, Selection, is_word};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    pub in_selection: bool,
}

impl Buffer {
    /// Retain the current nonempty selections for subsequent find-in-selection actions.
    pub fn set_find_scope(&mut self) {
        self.find_scope = None;
        self.find_scope_pinned = true;
        self.retain_find_scope(FindOptions {
            in_selection: true,
            ..FindOptions::default()
        });
    }

    pub fn clear_find_scope(&mut self) {
        self.find_scope = None;
        self.find_scope_pinned = false;
    }
    /// Find non-overlapping matches in source coordinates.
    pub fn find_all(&self, needle: &str, options: FindOptions) -> Result<Vec<Range<usize>>, Error> {
        self.search(needle, options, |range, _| range)
    }

    /// Select the next or previous match, wrapping at the ends of the search scope.
    pub fn find_next(
        &mut self,
        needle: &str,
        options: FindOptions,
        backwards: bool,
    ) -> Result<bool, Error> {
        let matches = self.find_all(needle, options)?;
        let current = self.primary().range();
        let found = if backwards {
            matches
                .iter()
                .rfind(|range| range.end <= current.start && **range != current)
                .or_else(|| matches.last())
        } else {
            matches
                .iter()
                .find(|range| range.start >= current.end && **range != current)
                .or_else(|| matches.first())
        };
        let Some(range) = found else { return Ok(false) };
        self.retain_find_scope(options);
        self.set_cursors_for_search(vec![Selection {
            anchor: range.start,
            head: range.end,
        }]);
        Ok(true)
    }

    /// Replace the selected match, or the next match if the selection does not already match.
    pub fn replace_one(
        &mut self,
        needle: &str,
        replacement: &str,
        options: FindOptions,
    ) -> Result<bool, Error> {
        let mut matches = self.replacement_edits(needle, replacement, options)?;
        let current = self.primary().range();
        let index = matches
            .iter()
            .position(|(range, _)| *range == current)
            .or_else(|| {
                matches
                    .iter()
                    .position(|(range, _)| range.start >= current.end)
            })
            .or_else(|| (!matches.is_empty()).then_some(0));
        let Some(index) = index else { return Ok(false) };
        let (range, value) = matches.swap_remove(index);
        let cursor = Selection::at(range.start + value.len());
        self.retain_find_scope(options);
        self.replace_with_cursors(range, &value, vec![cursor]);
        Ok(true)
    }

    /// Replace all matches in one undo step. Returns the number of matches.
    pub fn replace_all(
        &mut self,
        needle: &str,
        replacement: &str,
        options: FindOptions,
    ) -> Result<usize, Error> {
        let edits = self.replacement_edits(needle, replacement, options)?;
        let count = edits.len();
        self.retain_find_scope(options);
        self.edit_many(edits);
        Ok(count)
    }

    fn replacement_edits(
        &self,
        needle: &str,
        replacement: &str,
        options: FindOptions,
    ) -> Result<Vec<(Range<usize>, String)>, Error> {
        self.search(needle, options, |range, captures| {
            let value = if options.regex {
                let mut value = String::new();
                captures.expand(replacement, &mut value);
                value
            } else {
                replacement.to_owned()
            };
            (range, value)
        })
    }

    fn search<T>(
        &self,
        needle: &str,
        options: FindOptions,
        mut matched: impl FnMut(Range<usize>, Captures<'_>) -> T,
    ) -> Result<Vec<T>, Error> {
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let query = build_regex(needle, options)?;
        let text = self.text();
        let mut found = Vec::new();
        let mut last = None;
        for scope in self.search_scopes(options) {
            for captures in query.captures_iter(&text[scope.clone()]) {
                let Some(hit) = captures.get(0) else { continue };
                let range = scope.start + hit.start()..scope.start + hit.end();
                if last.as_ref() != Some(&range)
                    && (!options.whole_word || whole_word(text, &range))
                {
                    last = Some(range.clone());
                    found.push(matched(range, captures));
                }
            }
        }
        Ok(found)
    }

    fn search_scopes(&self, options: FindOptions) -> Vec<Range<usize>> {
        if options.in_selection {
            let mut scopes = self.find_scope.clone().unwrap_or_else(|| {
                self.cursors()
                    .iter()
                    .filter(|cursor| !cursor.is_empty())
                    .map(|cursor| cursor.range())
                    .collect()
            });
            scopes.sort_unstable_by_key(|range| range.start);
            let mut merged = Vec::<Range<usize>>::new();
            for scope in scopes {
                if let Some(last) = merged.last_mut()
                    && scope.start < last.end
                {
                    last.end = last.end.max(scope.end);
                } else {
                    merged.push(scope);
                }
            }
            merged
        } else {
            std::iter::once(0..self.text().len()).collect()
        }
    }

    fn retain_find_scope(&mut self, options: FindOptions) {
        if options.in_selection {
            self.find_scope = Some(self.search_scopes(options));
        } else {
            self.clear_find_scope();
        }
    }
}

fn build_regex(needle: &str, options: FindOptions) -> Result<Regex, Error> {
    let literal;
    let pattern = if options.regex {
        needle
    } else {
        literal = regex::escape(needle);
        &literal
    };
    RegexBuilder::new(pattern)
        .case_insensitive(!options.case_sensitive)
        .multi_line(true)
        .build()
}

fn whole_word(text: &str, range: &Range<usize>) -> bool {
    !text[..range.start].chars().next_back().is_some_and(is_word)
        && !text[range.end..].chars().next().is_some_and(is_word)
}
