//! The assistant's panel at the moments its drawing holds, with the words,
//! the numbers and the order the drawing has, so that a picture of the panel
//! can be laid over it. No program is behind any of them.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::app::dates;
use crate::app::rush_session::Harness;
use crate::assistant::broke::{Again, Broke};
use crate::assistant::connect::{Links, SIGNED_IN, Standing};
use crate::assistant::conversation::{About, Changed, Choice, Conversation, Cost, Entry, Row, STOPPED, Way, Went};
use crate::assistant::labels::Label;
use crate::assistant::wire::{Ask, Message, Question, Wants};
use crate::assistant::{Assistant, steps};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Moment {
    /// Nothing was said yet.
    Empty,
    /// Three lines in the box, with a picture.
    Writing,
    /// The list, with one that waits, one at work and one not read.
    Conversations,
    /// Sent a second ago: its program starts.
    Starting,
    /// Four steps in, eight seconds after it was sent, with a message behind it.
    Working,
    /// The first words of the answer.
    Answering,
    /// The answer and a change to keep or take back.
    Answered,
    /// Read further up, while two answers came.
    Further,
    /// A yes that is asked for.
    Asking,
    /// A question with three answers.
    Question,
    /// It was stopped with a change made.
    Stopped,
    /// The connection went, and it is tried again in a while.
    Lost,
    /// The plan is used up.
    UsedUp,
    SignedOut,
    /// Nobody can answer yet.
    Nobody,
    /// The steps folded open, one of them to its request, and a yes that is
    /// asked for.
    Opened,
    /// It stopped with an error, and the message is still there to send.
    Failed,
}

impl Moment {
    pub(crate) const ALL: [Self; 17] = [
        Self::Empty,
        Self::Writing,
        Self::Conversations,
        Self::Starting,
        Self::Working,
        Self::Answering,
        Self::Answered,
        Self::Further,
        Self::Asking,
        Self::Question,
        Self::Stopped,
        Self::Lost,
        Self::UsedUp,
        Self::SignedOut,
        Self::Nobody,
        Self::Opened,
        Self::Failed,
    ];

    /// The conversation it is in.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Empty => "tour-stand-in-empty",
            Self::Writing => "tour-stand-in-writing",
            Self::Conversations => "tour-stand-in-conversations",
            Self::Starting => "tour-stand-in-starting",
            Self::Working => "tour-stand-in-working",
            Self::Answering => "tour-stand-in-answering",
            Self::Answered => "tour-stand-in-answered",
            Self::Further => "tour-stand-in-further",
            Self::Asking => "tour-stand-in-asking",
            Self::Question => "tour-stand-in-question",
            Self::Stopped => "tour-stand-in-stopped",
            Self::Lost => "tour-stand-in-lost",
            Self::UsedUp => "tour-stand-in-used-up",
            Self::SignedOut => "tour-stand-in-signed-out",
            Self::Nobody => "tour-stand-in-nobody",
            Self::Opened => "tour-stand-in-opened",
            Self::Failed => "tour-stand-in-failed",
        }
    }

    /// Nothing was said in it.
    fn is_new(self) -> bool {
        matches!(self, Self::Empty | Self::Writing | Self::Nobody)
    }

    /// The panel shows the conversation, and not the list.
    pub(crate) fn is_shown(self) -> bool {
        self != Self::Conversations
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

/// A turn before the one that is drawn.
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

/// A change for the better, of `rows`.
fn change(id: &str, label: &str, changed: Changed, at: u64) -> Entry {
    let mut card = used(id, "change", json!({"label": label}), Went::Well, "Done.", [at, at]);
    if let Entry::Used { changed: its, .. } = &mut card {
        *its = Some(changed);
    }
    card
}

/// What was said at moment `at`, with the change of the drawing where `cover`
/// makes one, kept or not.
fn entries(at: Moment, taken: [&Path; 2], cover: impl Fn(bool) -> Entry) -> Vec<Entry> {
    const CLEAR: &str = "Move it clear of the doorway";
    let asked = |more: Vec<Entry>| std::iter::once(you(ASKED)).chain(more).collect::<Vec<_>>();
    let looked = || steps_of(6, CLEAR, Went::Well, taken);
    let bots = || you("Now play it with four bots.");
    match at {
        Moment::Empty | Moment::Writing | Moment::Nobody => Vec::new(),
        Moment::Starting | Moment::UsedUp | Moment::SignedOut => vec![you(ASKED)],
        Moment::Conversations | Moment::Asking => vec![bots()],
        Moment::Working => asked(steps_of(4, "Move the rock: the doorway was blocked", Went::Working, taken)),
        Moment::Answering => {
            let mut all = asked(looked());
            // Longer than a passing word between two steps.
            all.push(said("cover-comes", "Three rocks break up the sightline from the ridge, each a little taller than a player, so there is something to stand behind on the way in. There\u{2019}s still room for a"));
            all
        }
        Moment::Answered => {
            let mut all = asked(looked());
            all.extend([said("cover", ANSWER), cover(false)]);
            all
        }
        Moment::Further => {
            const RIDGE: &str = "All of it. From the ridge a player sees the whole way in from the gulch, 41 m of it, and the doorway at its end.\n\n\
                Nothing stands between the two. A player who comes on foot is in sight for 6 seconds, and one in a Warthog for 3.\n\n\
                The ramp at the back is out of sight from there, and so is the lift.";
            let mut all = before();
            all.extend([you("What do players see from the ridge?"), said("ridge", RIDGE), you(ASKED)]);
            all.extend(looked());
            all.extend([said("cover-is", ANSWER), cover(false), bots()]);
            all.push(used("game", "call", json!({"method": "game.start", "label": "a game"}), Went::Well, "Started.", [0, 4]));
            all.push(said("won", "Red wins more often: 5 of 6 rounds."));
            all
        }
        Moment::Question => {
            let mut all = vec![you("Make the base harder to get into.")];
            all.extend(["Red base", "Both ramps", "The roof", "The lift", "The front door"].into_iter().zip(1..).map(|(what, n)| {
                used(&format!("looked-{n}"), "read", json!({"id": what}), Went::Well, "Read.", [n, n + 1])
            }));
            all
        }
        Moment::Stopped => {
            let row = Row { path: "Doorway rock".into(), was: "Empty".into(), now: "Rock".into(), refused: None };
            let mut all = asked(steps_of(3, "", Went::Badly, taken));
            all.push(change("one-rock", "Add 1 rock", Changed { subject: "Red base".into(), rows: vec![row], ..Changed::default() }, 5));
            all.push(Entry::Note { text: STOPPED.into(), bad: false });
            all
        }
        Moment::Lost => asked(steps_of(2, "", Went::Well, taken)),
        Moment::Opened => {
            let mut all = asked(looked());
            all.extend([said("cover", ANSWER), cover(true), bots()]);
            // What is open is known by its name, and the next moment is shut.
            for entry in &mut all {
                if let Entry::Used { id, .. } = entry {
                    id.insert_str(0, "opened-");
                }
            }
            all
        }
        Moment::Failed => {
            let mut all = before();
            all.push(you(ASKED));
            all.extend(steps_of(3, "", Went::Badly, taken));
            all.push(Entry::Note { text: "Claude stopped before it was done. Nothing was changed.".into(), bad: true });
            all
        }
    }
}

/// The other conversations of the list: their names, how long ago, what they
/// are about, and what was done in each last.
fn others(assistant: &mut Assistant, here: &About) {
    let now = dates::now();
    let one = |id: &str, title: &str, ago: u64, about: About, last: Entry| Conversation {
        id: format!("tour-stand-in-{id}"),
        title: title.into(),
        used: now.saturating_sub(ago),
        about,
        entries: vec![you(title), last],
        ..Conversation::default()
    };
    let map = |name: &str| About { map: Some(name.into()), ..About::default() };
    let done = |kept: bool| Changed { kept, undone: !kept, ..Changed::default() };
    const DAY: u64 = 86_400;
    let light = used("light", "change", json!({"label": "Light the walls round the bases"}), Went::Working, "", [0, 0]);
    let all = [
        one("round", "Shorter second round", 6 * DAY, map("lockout"), change("round", "Change the script", done(false), 1)),
        one("sea", "Sea wall lights", 3 * DAY, map("zanzibar"), change("lamps", "Move six lamps", done(true), 1)),
        one("slow", "What makes this slow", 3600, here.clone(), said("slow", "The waterfall: it is drawn three times.")),
        one("sky", "Evening sky", 120, here.clone(), light),
    ];
    // Each goes before the ones that are there.
    for chat in all {
        assistant.show_tour_conversation(chat, None);
    }
    assistant.tour_talk("tour-stand-in-sky").since = Some(Instant::now());
    assistant.tour_talk("tour-stand-in-slow").news = true;
    assistant.shown = None;
}

/// What it waits for at moment `at`.
fn asks(at: Moment) -> Option<Ask> {
    let wants = match at {
        Moment::Opened | Moment::Asking | Moment::Conversations => Wants::Leave {
            what: "Start a game with four bots?".into(),
            detail: "It plays Coagulation with your draft, in ick\u{2019}s own window.".into(),
            always: true,
        },
        Moment::Question => {
            let choices = ["The front door", "The ramp at the back", "The roof"].map(|c| (c.to_owned(), String::new()));
            Wants::Answers(vec![Question { id: "way-in".into(), text: "Which way in should be harder?".into(), choices: choices.into(), ..Question::default() }])
        }
        _ => return None,
    };
    let id = if at == Moment::Question { "tour-stand-in-way-in" } else { "tour-stand-in-bots" };
    Some(Ask { id: id.into(), wants })
}

/// When it is next half past two.
fn next_half_past_two(now: u64) -> u64 {
    const DAY: u32 = 24 * 60;
    let (.., hour, minute) = dates::local_time(now * 1000);
    let left = (14 * 60 + 30 + DAY - (hour * 60 + minute)) % DAY;
    now - now % 60 + u64::from(if left == 0 { DAY } else { left }) * 60
}

/// Moment `at` in a panel of its own, with the pictures it shows.
pub(crate) fn moment(app: &mut App, at: Moment, step: Option<u64>) -> Result<(Assistant, tempfile::TempDir), String> {
    let files = super::folder(app)?;
    let comparison = super::comparison(files.path())?;
    let [a, b] = comparison.paths.clone();
    let cover = |kept: bool| {
        let rows = ["Approach rock", "Ridge rock", "Doorway rock"].map(|path| Row { path: path.into(), was: "Empty".into(), now: "Rock".into(), refused: None });
        change("rocks", "3 rocks added", Changed { subject: "Red base".into(), comparison: Some(comparison.clone()), step, kept, rows: rows.into(), ..Changed::default() }, 9)
    };
    let claude = Choice::new(Way::Claude, Harness::Claude);
    let about = app.assistant_about();
    let chat = Conversation {
        id: at.id().into(),
        title: if at.is_new() { String::new() } else { "Cover at red base".into() },
        choice: claude,
        about: about.clone(),
        used: dates::now(),
        cost: Cost { usd: if at.is_new() { 0.0 } else { 0.42 }, tokens: 0 },
        entries: entries(at, [a.as_path(), b.as_path()], cover),
        ..Conversation::default()
    };
    let mut assistant = Assistant::default();
    let ready = Standing::Ready(SIGNED_IN);
    assistant.links = match at {
        Moment::Nobody => Links::posed(&[(claude, Standing::SignedOut)]),
        Moment::SignedOut => Links::posed(&[(claude, Standing::SignedOut), (Choice::new(Way::Codex, Harness::Codex), ready)]),
        _ => Links::signed_in_stand_in(),
    };
    assistant.show_tour_conversation(chat, asks(at));
    let label = |kind, short: &str, long: &str| Label { kind, short: short.into(), long: long.into() };
    assistant.stand_in_labels = Some(vec![
        label("Map", "coagulation", "Map open: coagulation"),
        label("Selection", "Red base", "Selected in the level: Red base"),
    ]);
    let ago = |secs| Instant::now().checked_sub(Duration::from_secs(secs));
    let broke = match at {
        Moment::Lost => Some(Broke::Lost { why: "The connection was lost".into(), again: Some(Again::posed(2, 8)) }),
        Moment::UsedUp => Some(Broke::UsedUp { said: "You have used all of these 5 hours".into(), sends: None }),
        Moment::SignedOut => Some(Broke::SignedOut { said: String::new(), opened: None }),
        Moment::Failed => Some(Broke::Failed),
        _ => None,
    };
    let talk = assistant.tour_talk(at.id());
    (talk.held, talk.broke) = (broke.is_some(), broke);
    match at {
        Moment::Starting => (talk.since, talk.starting) = (ago(1), true),
        Moment::Working => {
            talk.since = ago(8);
            talk.queue = vec![Message::text("Then play it with four bots")];
        }
        Moment::Answering => talk.since = ago(10),
        Moment::Writing => {
            assistant.draft.text = "Make the doorway look like the one in this picture. Keep the ramp wide enough for a Warthog, and leave the flag where it is. ".into();
            assistant.draft.pictures = vec![b];
        }
        Moment::Conversations => others(&mut assistant, &about),
        Moment::Further => assistant.reads_up = Some(2),
        Moment::UsedUp => assistant.links.used_up_stand_in(claude, next_half_past_two(dates::now())),
        Moment::Opened => assistant.opens = vec![steps::fold("opened-base"), "opened-way".into()],
        _ => {}
    }
    Ok((assistant, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::conversation::Stands;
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
    fn a_used_up_plan_is_back_at_half_past_two() {
        let now = 1_800_000_000;
        let at = next_half_past_two(now);
        assert!(at > now && at <= now + 86_400);
        assert!(dates::coming(at, now).ends_with("14:30"));
    }

    #[test]
    fn what_was_done_before_a_stop_can_be_named() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(dir.path().to_owned());
        let (assistant, _files) = moment(&mut app, Moment::Stopped, None).unwrap();
        let chat = assistant.get(Moment::Stopped.id()).unwrap();
        assert!(chat.stopped());
        let done: Vec<String> = chat.changes(chat.last_message().unwrap()).into_iter().map(|m| m.done).collect();
        assert_eq!(done, ["Added 1 rock"]);
        assert_eq!(Stands::of(&done).title, "Stopped. One rock is in the level");
    }

    #[test]
    fn the_moments_say_what_the_drawing_says() {
        let line = |words: &str, time: &str| (words.to_owned(), time.to_owned());
        let turn = line("Looked at 3 things, tried 2 places", "9 s");
        assert_eq!(lines(&of(Moment::Answered)), [turn.clone()]);
        assert_eq!(lines(&of(Moment::Opened)), [turn]);
        assert_eq!(lines(&of(Moment::Question)), [line("Looked at 5 things", "5 s")]);

        let working = of(Moment::Working);
        let Some(Part::Steps(now)) = parts(&working, true).pop() else { panic!("no steps at its end") };
        let now = steps::steps(&working, now);
        assert_eq!((now.len(), now[3].now.as_str()), (4, "Moving the rock: the doorway was blocked"));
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
