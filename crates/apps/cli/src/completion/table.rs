//! The usage grammar uses lower-case literals for verbs, angle brackets or
//! capitals for arguments and square brackets for optional words.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Table {
    verbs: BTreeMap<String, Self>,
    options: BTreeMap<String, OptionKind>,
    tag_positions: BTreeSet<usize>,
    qualified: bool,
}

#[derive(Clone, Copy, Default, PartialOrd, Ord, PartialEq, Eq)]
enum OptionKind {
    #[default]
    Switch,
    Value,
    Tag,
}

pub(super) struct Request<'a> {
    pub words: BTreeSet<String>,
    pub tags: bool,
    pub qualified_tags: bool,
    pub prefix: &'a str,
}

struct Word {
    text: String,
    optional: usize,
}

fn words(form: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut optional = 0usize;
    let mut angle = false;
    for c in form.chars().chain(std::iter::once(' ')) {
        if c == '<' {
            angle = true;
        }
        if !angle && (c.is_whitespace() || matches!(c, '[' | ']')) {
            if !text.is_empty() {
                out.push(Word {
                    text: std::mem::take(&mut text),
                    optional,
                });
            }
            match c {
                '[' => optional += 1,
                ']' => optional = optional.saturating_sub(1),
                _ => {}
            }
        } else {
            text.push(c);
        }
        if c == '>' {
            angle = false;
        }
    }
    out
}

fn verb(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c))
}

fn tag_argument(word: &str) -> bool {
    word.trim_matches(['<', '>'])
        .to_ascii_lowercase()
        .split([' ', '|'])
        .any(|part| matches!(part, "tag" | "scenario"))
}

impl Table {
    pub fn from_forms(forms: &[&str]) -> Self {
        let mut table = Self::default();
        for form in forms {
            let tokens = words(form);
            table.add(&tokens, 0, false, &mut Vec::new());
        }
        table
    }

    fn add(&mut self, words: &[Word], position: usize, positional: bool, path: &mut Vec<String>) {
        let Some((word, rest)) = words.split_first() else {
            return;
        };
        let text = word.text.as_str();
        if text.starts_with(['(', '{']) || text == "--" {
            return;
        }
        // "[--env KEY=VALUE]..." repeats the option; the form goes on.
        if text == "..." {
            self.add(rest, position, positional, path);
            return;
        }
        let choices = text.split('|').collect::<Vec<_>>();
        if choices.iter().all(|s| s.starts_with('-') && s.len() > 1) {
            let value = rest.first().filter(|next| {
                next.optional == word.optional
                    && !next.text.starts_with(['-', '|', '('])
                    && next.text != "..."
            });
            for flag in choices {
                let kind = if flag == "--tag" {
                    OptionKind::Tag
                } else if value.is_some() {
                    OptionKind::Value
                } else {
                    OptionKind::Switch
                };
                let entry = self.options.entry(flag.to_owned()).or_default();
                *entry = (*entry).max(kind);
            }
            self.add(
                &rest[usize::from(value.is_some())..],
                position,
                positional,
                path,
            );
        } else if !positional && word.optional == 0 && choices.iter().all(|s| verb(s)) {
            for choice in choices {
                path.push(choice.to_owned());
                self.verbs
                    .entry(choice.to_owned())
                    .or_default()
                    .add(rest, position, false, path);
                path.pop();
            }
        } else if text == "|" {
            // Alternatives of the last verb ("host status | update") are
            // expanded into separate forms when the table is generated.
            self.add(rest, position, positional, path);
        } else {
            if tag_argument(text)
                || (text == "<id|name>" && path.last().is_some_and(|s| s == "tag" || s == "refs"))
            {
                self.tag_positions.insert(position);
                self.qualified |= path.iter().any(|s| s == "edits");
            }
            self.add(rest, position + 1, true, path);
        }
    }

    pub fn lookup<'a>(&self, words: &'a [String]) -> Request<'a> {
        let (prefix, before) = words
            .split_last()
            .map_or(("", &[][..]), |(p, w)| (p.as_str(), w));
        let mut request = Request {
            words: BTreeSet::new(),
            prefix,
            tags: false,
            qualified_tags: false,
        };
        let mut node = self;
        let mut options = BTreeMap::from([
            ("--help".to_owned(), OptionKind::Switch),
            ("-h".to_owned(), OptionKind::Switch),
        ]);
        options.extend(node.options.clone());
        let mut positional = 0;
        let mut pending = OptionKind::Switch;
        let mut end_options = false;
        for word in before {
            if pending != OptionKind::Switch {
                pending = OptionKind::Switch;
            } else if word == "--" {
                end_options = true;
            } else if !end_options && word.starts_with('-') {
                pending = options.get(word).copied().unwrap_or_default();
            } else if !end_options
                && positional == 0
                && let Some(next) = node.verbs.get(word)
            {
                node = next;
                options.extend(node.options.clone());
            } else {
                positional += 1;
            }
        }
        if pending == OptionKind::Switch {
            if !end_options && prefix.starts_with('-') {
                request
                    .words
                    .extend(options.keys().filter(|s| s.starts_with(prefix)).cloned());
            } else {
                if positional == 0 && !end_options {
                    request
                        .words
                        .extend(node.verbs.keys().filter(|s| s.starts_with(prefix)).cloned());
                }
                request.tags = node.tag_positions.contains(&positional);
            }
        } else {
            request.tags = pending == OptionKind::Tag;
        }
        request.qualified_tags = node.qualified;
        request
    }
}
