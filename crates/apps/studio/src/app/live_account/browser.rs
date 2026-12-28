//! The page's Live account (docs/apps/studio-web/web-editor.md, "Live"): the
//! one the site has signed in on its own server. Studio holds no key and has
//! no sign-in. It says what it wants ([`LiveAsk`]), the page's
//! `web/src/halo2/studio/liveDesk.ts` signs that, and the answer comes in a
//! later frame ([`LiveAccount::heard`]).
//!
//! The names are the native module's, so a screen written against that one
//! builds here. What may be shared is the same check, `package_share::check`,
//! and the same refusals of what is from the disc.

use content::disc_mark::Way;
use live_proto::Xuid;
use live_proto::hopper::map_variants::VariantsDoc;
use live_proto::packages::{self, PACKAGE_PUBLISHED, PACKAGE_WORDS_SET, PackageAnswer, PackageId, PackageList};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::App;
use super::package_share::Says;
use super::playlist_live::{Asked, Replacing};
use crate::web::start::{Ask, LiveAsk, LiveHeard};

mod shapes;
use shapes::{Hoppers, Next, rewords, shares};
pub use shapes::{Listed, PLAYLISTS_MOVED, Publish, Published, Replaced, Served};

/// Why nothing is shared when nobody is signed in.
pub(crate) const SIGN_IN_FIRST: &str = "Sign in to Live on this site first. Ick on this page uses that sign-in";
/// Why the playlists on Live are not read or replaced.
pub const PLAYLISTS_NOT_ADMIN: &str = "The playlists on Live are its admins' to open and change: sign in on this site as one";
const BUSY: &str = "Live is busy with the last request";
const UNREADABLE: &str = "Live answered something unreadable";

/// The account the site has signed in.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Account {
    pub gamertag: String,
    pub xuid: Xuid,
    /// Whether Live counts it an admin. `None` when Live did not say.
    admin: Option<bool>,
}

/// What is known of who is signed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Known {
    #[default]
    Unasked,
    Asked(u32),
    Answered,
}

/// How the person stands with Live, for a screen that says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing<'a> {
    Asking,
    SignedOut,
    /// Signed in with this gamertag, and Live did not say of it.
    Unsaid(&'a str),
    Player(&'a str),
    Admin(&'a str),
}

/// A request of the person's, which waits for its answer.
enum Doing {
    Playlists(Asked),
    Replace(Replacing),
    /// Live's own copy of a package, read before it is sent.
    Look { id: String, of: PackageId, p: Publish, words: bool },
    Share { id: String, done: Published },
}

/// The look at what Live lists, in its two parts.
enum Listing {
    Packages(Option<PackageId>),
    One(Listed),
}

/// What a request of the person's came to.
pub(super) enum Done {
    Line(Result<String, String>),
    Playlists(Asked, Result<Served, String>),
    Replaced(Replacing, Result<Replaced, String>),
}

/// A package on its way to Live.
pub struct Sending {
    /// Its id here.
    pub id: String,
    pub files: usize,
    /// Whether only its words and picture go.
    pub words: bool,
    sent: usize,
}

impl Sending {
    /// How many of its files Live has.
    pub fn sent(&self) -> usize {
        self.sent.min(self.files)
    }
}

/// The answer to a replace.
#[derive(Deserialize)]
struct Took {
    before: Hoppers,
    refused: Option<String>,
}

#[derive(Deserialize)]
struct Shared {
    created: bool,
}

type Answer = Result<(String, Vec<u8>), String>;

fn read<T: DeserializeOwned>(answer: Answer) -> Result<T, String> {
    serde_json::from_str(&answer?.0).map_err(|_| UNREADABLE.to_owned())
}

/// The signed-in account, and the one request in flight.
#[derive(Default)]
pub struct LiveAccount {
    entry: Option<Account>,
    known: Known,
    /// The number of the last ask. An answer to any but the ones waited for
    /// is let go.
    turn: u32,
    asks: Vec<LiveAsk>,
    doing: Option<(u32, Doing)>,
    /// The package the request in flight is sharing.
    pub sending: Option<Sending>,
    /// How the last share of a package went, by its id here.
    pub shared: Option<(String, Result<Published, String>)>,
    /// What Live lists of packages, or why it could not be read. `None`
    /// until asked.
    pub packages: Option<Result<Listed, String>>,
    listing: Option<(u32, Listing)>,
}

impl LiveAccount {
    fn ask(&mut self, mut what: Value, bytes: Vec<u8>) -> u32 {
        self.turn += 1;
        if let Some(who) = &self.entry {
            what["as"] = json!(who.xuid);
        }
        self.asks.push(LiveAsk { turn: self.turn, ask: what.to_string(), bytes });
        self.turn
    }

    /// Ask who is signed in, again.
    fn look_again(&mut self) {
        let turn = self.ask(json!({"do": "who"}), Vec::new());
        self.known = Known::Asked(turn);
    }

    /// The signed-in account. It is asked for the first time this is.
    pub fn entry(&mut self) -> Option<&Account> {
        if self.known == Known::Unasked {
            self.look_again();
        }
        self.entry.as_ref()
    }

    /// The signed-in account as last read.
    pub fn entry_ref(&self) -> Option<&Account> {
        self.entry.as_ref()
    }

    pub(crate) fn standing(&mut self) -> Standing<'_> {
        self.entry();
        match &self.entry {
            None if self.known == Known::Answered => Standing::SignedOut,
            None => Standing::Asking,
            Some(Account { gamertag, admin, .. }) => match admin {
                None => Standing::Unsaid(gamertag),
                Some(false) => Standing::Player(gamertag),
                Some(true) => Standing::Admin(gamertag),
            },
        }
    }

    /// Whether the signed-in account is one of Live's admins, as Live last
    /// said.
    pub fn is_admin(&self) -> bool {
        self.entry.as_ref().is_some_and(|who| who.admin == Some(true))
    }

    pub fn busy(&self) -> bool {
        self.doing.is_some()
    }

    /// Whether someone is signed in and no request is in flight.
    fn free(&mut self) -> Result<Xuid, String> {
        let who = self.entry().map(|e| e.xuid).ok_or_else(|| SIGN_IN_FIRST.to_owned())?;
        if self.doing.is_some() {
            return Err(BUSY.to_owned());
        }
        Ok(who)
    }

    /// Reads the playlists Live serves, for `what`.
    pub(super) fn read_playlists(&mut self, what: Asked) -> Result<(), String> {
        self.free()?;
        let turn = self.ask(json!({"do": "playlists"}), Vec::new());
        self.doing = Some((turn, Doing::Playlists(what)));
        Ok(())
    }

    /// Serves `next` in place of the playlists whose hash is `seen`.
    pub(super) fn replace_playlists(&mut self, seen: &str, next: Replacing) -> Result<(), String> {
        self.free()?;
        let served = match &next {
            Replacing::Publish { next, .. } | Replacing::PutBack(next) => next,
        };
        let variants = VariantsDoc::of(&served.bytes, &served.table);
        let turn = self.ask(json!({"do": "replace", "seen": seen, "variants": variants}), served.bytes.clone());
        self.doing = Some((turn, Doing::Replace(next)));
        Ok(())
    }

    /// Publishes package `id`.
    pub fn start_publish(&mut self, id: &str, p: Publish) -> Result<(), String> {
        self.start_sending(id, p, false)
    }

    /// Sends the newer words and picture of package `id`.
    pub fn start_reword(&mut self, id: &str, p: Publish) -> Result<(), String> {
        self.start_sending(id, p, true)
    }

    /// Reads Live's own copy of `p` first, which says what goes.
    fn start_sending(&mut self, id: &str, p: Publish, words: bool) -> Result<(), String> {
        self.free()?;
        p.check_disc(Way::Publish)?;
        let of = p.document.id().map_err(|e| e.to_string())?;
        let turn = self.ask(json!({"do": "package", "id": of.to_string()}), Vec::new());
        self.sending = Some(Sending { id: id.to_owned(), files: p.files.len(), words, sent: 0 });
        self.shared = None;
        self.doing = Some((turn, Doing::Look { id: id.to_owned(), of, p, words }));
        Ok(())
    }

    /// Live's copy of `p` is `had`: send what it lacks. Some when nothing goes.
    fn send(&mut self, id: String, of: PackageId, p: &Publish, words: bool, had: Option<PackageAnswer>) -> Option<Done> {
        let sent = self.send_what_lacks(&id, of, p, words, had);
        match sent {
            Ok(None) => None,
            Ok(Some(had)) => Some(self.finished(id, Ok(had))),
            Err(why) => Some(self.finished(id, Err(why))),
        }
    }

    fn send_what_lacks(&mut self, id: &str, of: PackageId, p: &Publish, words: bool, had: Option<PackageAnswer>) -> Result<Option<Published>, String> {
        let who = self.entry.as_ref().map(|e| e.xuid).ok_or_else(|| SIGN_IN_FIRST.to_owned())?;
        let next = if words { rewords(had, who, p, &of)? } else { shares(had, who, p, &of)? };
        // As the native client does, before the first file goes to the store.
        p.check_disc(Way::Upload)?;
        let (ask, bytes, done) = match next {
            Next::Nothing(had) => return Ok(Some(had)),
            Next::Publish => {
                let files: Vec<Value> = p.files.iter()
                    .map(|(name, bytes)| json!({"name": name, "hash": content_hash::Sha256::of(bytes).to_string(), "len": bytes.len()}))
                    .collect();
                let bytes: Vec<u8> = p.files.iter().flat_map(|(_, bytes)| bytes.iter().copied()).collect();
                let ask = json!({"do": "share", "files": files, "stream": packages::stream(&of), "type": PACKAGE_PUBLISHED, "data": p.document});
                let name = p.document.manifest.package.name.clone();
                (ask, bytes, Published { package_id: of.to_string(), name, created: false, words: Vec::new() })
            }
            Next::Words { words, picture, newer } => {
                let hash = picture.map(|bytes| content_hash::Sha256::of(bytes).to_string());
                let ask = json!({"do": "reword", "id": of.to_string(), "hash": hash, "stream": packages::stream(&of), "type": PACKAGE_WORDS_SET, "data": words});
                (ask, picture.unwrap_or_default().to_vec(), Published { package_id: of.to_string(), name: words.name, created: false, words: newer })
            }
        };
        let turn = self.ask(ask, bytes);
        self.doing = Some((turn, Doing::Share { id: id.to_owned(), done }));
        Ok(None)
    }

    /// Keeps how a share went. What Live lists is read again after one.
    fn finished(&mut self, id: String, answer: Result<Published, String>) -> Done {
        self.sending = None;
        if answer.is_ok() {
            self.packages = None;
        }
        let told = answer.as_ref().map(Published::told).map_err(Clone::clone);
        self.shared = Some((id, answer));
        Done::Line(told)
    }

    /// Looks at what Live lists when a signed-in account has not had it yet,
    /// or had one that looked at another package than the one Live lists as
    /// `looked`. It is a look, not a request of the person's: it does not
    /// keep one from starting, and why it failed stays on the page.
    pub fn look_at_packages(&mut self, looked: Option<PackageId>) {
        let Some(who) = self.entry().map(|e| e.xuid) else { return };
        let read = match (&self.packages, &looked) {
            (None, _) => false,
            (Some(Ok(live)), Some(id)) => live.looked == looked || !live.has(id, who),
            (Some(_), _) => true,
        };
        if read || self.listing.is_some() {
            return;
        }
        let turn = self.ask(json!({"do": "packages"}), Vec::new());
        self.listing = Some((turn, Listing::Packages(looked)));
    }

    /// The next part of a look, or the end of it.
    fn listed(&mut self, part: Listing, answer: Answer) {
        self.packages = Some(match part {
            Listing::Packages(looked) => match read::<PackageList>(answer) {
                Ok(list) => {
                    let live = Listed { items: list.items, looked, says: None };
                    let who = self.entry.as_ref().map(|e| e.xuid);
                    // The list leaves out the picture.
                    if let Some(id) = looked.filter(|id| who.is_some_and(|who| live.has(id, who))) {
                        let turn = self.ask(json!({"do": "package", "id": id.to_string()}), Vec::new());
                        self.listing = Some((turn, Listing::One(live)));
                        return;
                    }
                    Ok(live)
                }
                Err(why) => Err(why),
            },
            Listing::One(mut live) => read::<Option<PackageAnswer>>(answer).map(|had| {
                live.says = had.map(|had| Says::of(&had.manifest, &had.lock));
                live
            }),
        });
    }

    fn who_is(&mut self, answer: Answer) -> Option<Done> {
        self.known = Known::Answered;
        let (who, trouble) = match read::<Option<Account>>(answer) {
            Ok(who) => (who, None),
            Err(why) => (None, Some(Done::Line(Err(why)))),
        };
        // Another account has shared other packages.
        if who.as_ref().map(|e| e.xuid) != self.entry.as_ref().map(|e| e.xuid) {
            self.packages = None;
            self.listing = None;
            self.shared = None;
        }
        self.entry = who;
        trouble
    }

    /// What the page says. Some once a request of the person's is through.
    pub(super) fn heard(&mut self, what: LiveHeard) -> Option<Done> {
        let (turn, answer) = match what {
            LiveHeard::Changed => {
                if self.known != Known::Unasked {
                    self.look_again();
                }
                return None;
            }
            LiveHeard::Sent { turn, n } => {
                if self.doing.as_ref().is_some_and(|(of, _)| *of == turn) && let Some(sending) = &mut self.sending {
                    sending.sent = n;
                }
                return None;
            }
            LiveHeard::Answer { turn, json, bytes } => (turn, Ok((json, bytes))),
            LiveHeard::Failed { turn, why } => (turn, Err(why)),
        };
        if self.known == Known::Asked(turn) {
            return self.who_is(answer);
        }
        if let Some((_, part)) = self.listing.take_if(|(of, _)| *of == turn) {
            self.listed(part, answer);
            return None;
        }
        let (_, doing) = self.doing.take_if(|(of, _)| *of == turn)?;
        match doing {
            Doing::Playlists(what) => Some(Done::Playlists(what, answer.and_then(|(json, bytes)| {
                let hoppers: Hoppers = serde_json::from_str(&json).map_err(|_| UNREADABLE.to_owned())?;
                Ok(Served { bytes, table: hoppers.table() })
            }))),
            Doing::Replace(what) => Some(Done::Replaced(what, answer.and_then(|(json, bytes)| {
                let took: Took = serde_json::from_str(&json).map_err(|_| UNREADABLE.to_owned())?;
                Ok(Replaced { before: Served { bytes, table: took.before.table() }, variants: took.refused.map_or(Ok(()), Err) })
            }))),
            Doing::Look { id, of, p, words } => match read::<Option<PackageAnswer>>(answer) {
                Ok(had) => self.send(id, of, &p, words, had),
                Err(why) => Some(self.finished(id, Err(why))),
            },
            Doing::Share { id, done } => {
                let words = !done.words.is_empty();
                let answer = match answer {
                    Ok(_) if words => Ok(done),
                    answer => read::<Shared>(answer).map(|got| Published { created: got.created, ..done }),
                };
                Some(self.finished(id, answer))
            }
        }
    }
}

/// What is done about the account here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveAction {
    /// Ask who is signed in again.
    Look,
    /// Go where the site signs in and out, in a tab of its own.
    Menu,
}

impl App {
    /// [`super::Action::Live`].
    pub(super) fn run_live(&mut self, action: LiveAction) {
        match action {
            LiveAction::Look => self.live_account.look_again(),
            LiveAction::Menu => {
                self.live_account.look_again();
                self.start.ask(Ask::SignIn);
            }
        }
    }

    /// What was asked of Live in this frame goes to the page.
    pub(crate) fn live_tick(&mut self) {
        for ask in std::mem::take(&mut self.live_account.asks) {
            self.start.ask(Ask::Live(ask));
        }
    }

    pub(crate) fn live_heard(&mut self, what: LiveHeard) {
        match self.live_account.heard(what) {
            None => {}
            Some(Done::Line(Ok(line))) => self.info(line),
            Some(Done::Line(Err(why))) => self.error(why),
            Some(Done::Playlists(what, served)) => self.playlists_served(what, served),
            Some(Done::Replaced(what, done)) => self.playlists_replaced(what, done),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = r#"{"gamertag":"Tester","xuid":"0009000000000001","admin":true}"#;

    fn answer(live: &mut LiveAccount, turn: u32, json: &str) -> Option<Done> {
        live.heard(LiveHeard::Answer { turn, json: json.to_owned(), bytes: Vec::new() })
    }

    fn signed_in() -> LiveAccount {
        let mut live = LiveAccount::default();
        assert!(live.entry().is_none());
        assert_eq!(live.standing(), Standing::Asking);
        assert_eq!(live.asks.len(), 1, "asked once");
        assert!(answer(&mut live, 1, ME).is_none());
        live
    }

    #[test]
    fn the_site_says_who_is_signed_in_and_another_account_forgets_the_shares() {
        let mut live = signed_in();
        assert_eq!(live.standing(), Standing::Admin("Tester"));
        live.packages = Some(Ok(Listed::default()));
        assert!(live.heard(LiveHeard::Changed).is_none());
        // The answer to the ask before is let go.
        answer(&mut live, 1, "null");
        assert!(live.is_admin() && live.packages.is_some());
        answer(&mut live, 2, "null");
        assert_eq!(live.standing(), Standing::SignedOut);
        assert!(live.packages.is_none());
        assert_eq!(live.read_playlists(Asked::Open), Err(SIGN_IN_FIRST.to_owned()));
    }

    #[test]
    fn one_request_at_a_time_and_each_names_the_account_that_was_shown() {
        let mut live = signed_in();
        live.asks.clear();
        live.read_playlists(Asked::Compare).unwrap();
        assert_eq!(live.asks[0].ask, r#"{"as":"0009000000000001","do":"playlists"}"#);
        assert_eq!(live.read_playlists(Asked::Open), Err(BUSY.to_owned()));
        let done = live.heard(LiveHeard::Answer { turn: 2, json: r#"{"hoppers":[]}"#.to_owned(), bytes: vec![1, 2] });
        let Some(Done::Playlists(Asked::Compare, Ok(served))) = done else { panic!("the playlists came") };
        assert_eq!(served.bytes, [1, 2]);
        assert!(!live.busy());
    }

    #[test]
    fn a_publish_whose_forge_maps_were_refused_says_so_and_keeps_what_was_there() {
        let mut live = signed_in();
        live.replace_playlists("seen", Replacing::PutBack(Served { bytes: vec![9], ..Served::default() })).unwrap();
        let json = r#"{"before":{"hoppers":[]},"refused":"Live refused: no"}"#.to_owned();
        let Some(Done::Replaced(_, Ok(done))) = live.heard(LiveHeard::Answer { turn: 2, json, bytes: vec![7] }) else { panic!("it was replaced") };
        assert_eq!((done.before.bytes, done.variants), (vec![7], Err("Live refused: no".to_owned())));
    }
}
