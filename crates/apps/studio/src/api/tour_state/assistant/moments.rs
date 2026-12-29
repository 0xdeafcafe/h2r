//! The assistant's panel at the moments its drawing holds, with the words,
//! the numbers and the order the drawing has, so that a picture of the panel
//! can be laid over it. No program is behind any of them.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::assistant::connect::Links;
use crate::assistant::conversation::{Changed, Choice, Conversation, Cost, Entry, Row, Way, Went};
use crate::assistant::labels::Label;
use crate::assistant::wire::{Ask, Message, Wants};
use crate::assistant::{Assistant, steps};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Moment {
    /// Four steps in, five seconds after it was sent.
    Working,
    /// The answer and a change to keep or take back.
    Answered,
    /// The steps folded open, one of them to its request, and a question.
    Opened,
    /// The question alone, after the answer.
    Asking,
    /// It stopped with an error, and the message is still there to send.
    Failed,
    /// Nothing was said yet.
    Empty,
}

impl Moment {
    pub(crate) const ALL: [Self; 6] = [Self::Working, Self::Answered, Self::Opened, Self::Asking, Self::Failed, Self::Empty];

    /// The conversation it is in.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Working => "tour-stand-in-working",
            Self::Answered => "tour-stand-in-answered",
            Self::Opened => "tour-stand-in-opened",
            Self::Asking => "tour-stand-in-asking",
            Self::Failed => "tour-stand-in-failed",
            Self::Empty => "tour-stand-in-empty",
        }
    }
}

const ASKED: &str = "Give players some cover on the way in from the gulch, well clear of the doorway.";
const ANSWER: &str = "Three rocks break up the sightline from the ridge. There\u{2019}s still room for a Warthog between them and the base.";

fn you(text: &str) -> Entry {
    Entry::You { message: Message::text(text), turn: None }
}

fn said(id: &str, text: &str) -> Entry {
    Entry::Said { id: id.into(), text: text.into() }
}

/// One use of a tool of ick's, over from second `from` to second `to`.
fn used(id: &str, tool: &str, with: Value, went: Went, text: &str, [from, to]: [u64; 2]) -> Entry {
    // Any time does: only how long it took shows.
    const BEGAN: u64 = 1_700_000_000_000;
    Entry::Used {
        id: id.into(),
        tool: format!("mcp__studio__{tool}"),
        with,
        went,
        text: text.into(),
        pictures: Vec::new(),
        changed: None,
        yours: None,
        began: BEGAN + from * 1000,
        ended: if went == Went::Working { 0 } else { BEGAN + to * 1000 },
    }
}

/// The turn before, which every moment but the open and the empty one has
/// above it.
fn before() -> Vec<Entry> {
    vec![
        you("Move the red flag up onto the roof."),
        used("roof", "read", json!({"id": "The roof"}), Went::Well, "Read.", [0, 1]),
        used("ramps", "read", json!({"id": "Both ramps"}), Went::Well, "Read.", [1, 2]),
        used("flag", "change", json!({"label": "Move the red flag onto the roof"}), Went::Well, "Moved.", [2, 4]),
        said("flag-is", "It\u{2019}s on the roof beside the lift. Both ramps are clear."),
    ]
}

/// The first steps of the turn, as far as `n` of them.
fn steps_of(n: usize, moved: &str, last: Went, pictures: [&Path; 2]) -> Vec<Entry> {
    let way = json!({"method": "world.trace", "label": "the way in from the gulch", "params": {"from": [12.4, -86.0, 1.1], "to": [40.2, -74.8, 1.6]}});
    let metres = "Done.\n<studio-data>\n{\"result\":{\"metres\":41}}\n</studio-data>";
    let mut all = vec![
        used("base", "read", json!({"id": "Red base"}), Went::Well, "3 placed.", [0, 1]),
        used("way", "call", way, Went::Well, metres, [1, 3]),
        used("rock", "change", json!({"label": "a rock by the doorway", "dry_run": true, "edits": [{"id": "Rock", "position": [24.0, -80.0, 1.2]}]}), Went::Badly, "Blocked the door.", [3, 4]),
        used("moved", "change", json!({"label": moved, "dry_run": true, "edits": [{"id": "Rock", "position": [24.0, -80.0, 1.2]}]}), Went::Well, "", [4, 6]),
        used("fits", "check", json!({"what": "a Warthog still fits"}), Went::Well, "Fits.", [6, 7]),
        used("seen", "picture", json!({}), Went::Well, "", [7, 9]),
    ];
    if let Some(Entry::Used { pictures: taken, .. }) = all.last_mut() {
        *taken = pictures.map(Path::to_path_buf).to_vec();
    }
    all.truncate(n);
    if let Some(Entry::Used { went, ended, .. }) = all.last_mut()
        && last == Went::Working
    {
        (*went, *ended) = (last, 0);
    }
    all
}

/// Moment `at` in a panel of its own, with the pictures it shows.
pub(crate) fn moment(app: &mut App, at: Moment, step: Option<u64>) -> Result<(Assistant, tempfile::TempDir), String> {
    let files = super::folder(app)?;
    let comparison = super::comparison(files.path())?;
    let [a, b] = comparison.paths.clone();
    let taken = [a.as_path(), b.as_path()];
    let cover = |kept: bool| {
        let rows = ["Approach rock", "Ridge rock", "Doorway rock"].map(|path| Row { path: path.into(), was: "Empty".into(), now: "Rock".into(), refused: None });
        let mut card = used("rocks", "change", json!({"label": "3 rocks added"}), Went::Well, "3 rocks added.", [9, 9]);
        if let Entry::Used { changed, .. } = &mut card {
            *changed = Some(Changed { subject: "Red base".into(), comparison: Some(comparison.clone()), step, kept, rows: rows.into(), ..Changed::default() });
        }
        card
    };
    let mut entries = match at {
        Moment::Working => {
            let mut all = before();
            all.push(you(ASKED));
            all.extend(steps_of(4, "Move it: the doorway was blocked", Went::Working, taken));
            all
        }
        Moment::Answered => {
            let mut all = before();
            all.push(you(ASKED));
            all.extend(steps_of(6, "Move it clear of the doorway", Went::Well, taken));
            all.extend([said("cover", ANSWER), cover(false)]);
            all
        }
        Moment::Opened | Moment::Asking => {
            let mut all = vec![you(ASKED)];
            all.extend(steps_of(6, "Move it clear of the doorway", Went::Well, taken));
            all.extend([said("cover", ANSWER), cover(true), you("Now play it with four bots.")]);
            all
        }
        Moment::Failed => {
            let mut all = before();
            all.push(you(ASKED));
            all.extend(steps_of(3, "", Went::Badly, taken));
            all.push(Entry::Note { text: "Claude stopped before it was done. Nothing was changed.".into(), bad: true });
            all
        }
        Moment::Empty => Vec::new(),
    };
    if at == Moment::Opened {
        // What is open is known by its name, and the next moment is shut.
        for entry in &mut entries {
            if let Entry::Used { id, .. } = entry {
                id.insert_str(0, "opened-");
            }
        }
    }
    let chat = Conversation {
        id: at.id().into(),
        title: if at == Moment::Empty { String::new() } else { "Cover at red base".into() },
        choice: Choice::new(Way::Claude, crate::app::rush_session::Harness::Claude),
        about: app.assistant_about(),
        cost: Cost { usd: if at == Moment::Empty { 0.0 } else { 0.42 }, tokens: 0 },
        entries,
        ..Conversation::default()
    };
    let bots = Ask {
        id: "tour-stand-in-bots".into(),
        wants: Wants::Leave {
            what: "Start a game with four bots?".into(),
            detail: "It plays coagulation with your draft in ick\u{2019}s own window.".into(),
            always: true,
        },
    };
    let mut assistant = Assistant::default();
    assistant.links = Links::signed_in_stand_in();
    assistant.show_tour_conversation(chat, matches!(at, Moment::Opened | Moment::Asking).then_some(bots));
    let label = |kind, short: &str, long: &str| Label { kind, short: short.into(), long: long.into() };
    assistant.stand_in_labels = Some(vec![
        label("Map", "coagulation", "Map open: coagulation"),
        label("Selection", "Red base", "Selected in the level: Red base"),
    ]);
    match at {
        Moment::Working => assistant.tour_talk(at.id()).since = Instant::now().checked_sub(Duration::from_secs(5)),
        Moment::Failed => assistant.tour_talk(at.id()).held = true,
        Moment::Opened => assistant.opens = vec![steps::fold("opened-base"), "opened-way".into()],
        _ => {}
    }
    Ok((assistant, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::steps::{Part, parts, sentence, span};

    fn of(at: Moment) -> Vec<Entry> {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(dir.path().to_owned());
        let (assistant, _files) = moment(&mut app, at, None).unwrap();
        assistant.get(at.id()).unwrap().entries.clone()
    }

    /// The one line of each group, and how long it took.
    fn lines(entries: &[Entry]) -> Vec<(String, String)> {
        parts(entries, false)
            .into_iter()
            .filter_map(|p| match p {
                Part::Steps(of) => Some((sentence(entries, of.clone()), steps::lasted(entries, of).map(span).unwrap_or_default())),
                Part::One(_) => None,
            })
            .collect()
    }

    #[test]
    fn the_moments_say_what_the_drawing_says() {
        let line = |words: &str, time: &str| (words.to_owned(), time.to_owned());
        let turn = line("Looked at 3 things, tried 2 places", "9 s");
        assert_eq!(lines(&of(Moment::Answered)), [line("Looked at 2 things, moved 1", "4 s"), turn.clone()]);
        assert_eq!(lines(&of(Moment::Opened)), [turn]);

        let working = of(Moment::Working);
        let Some(Part::Steps(now)) = parts(&working, true).pop() else { panic!("no steps at its end") };
        let now = steps::steps(&working, now);
        assert_eq!((now.len(), now[3].now.as_str()), (4, "Moving it: the doorway was blocked"));
        assert_eq!(now.iter().map(steps::Step::bad).collect::<Vec<_>>(), [false, false, true, false]);

        let opened = of(Moment::Opened);
        let each: Vec<_> = steps::steps(&opened, 1..7).into_iter().map(|s| (s.done, s.came)).collect();
        let drawn = [
            ("Looked at Red base", "3 things"),
            ("Measured the way in from the gulch", "41 m"),
            ("Tried a rock by the doorway", "Blocked the door"),
            ("Moved it clear of the doorway", ""),
            ("Checked a Warthog still fits", "Fits"),
            ("Took 2 pictures", ""),
        ];
        assert_eq!(each, drawn.map(|(did, came)| (did.to_owned(), came.to_owned())));
    }
}
