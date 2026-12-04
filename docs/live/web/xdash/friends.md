# The 3D dashboard's FRIENDS and MESSAGES screens

Status: Built: `/dash/friends` and `/dash/messages` signed in.
Code: `web/src/xdash/friendsModel.ts` (`friendsRows`, `friendActions`, `gameActions`, `hostedSession`, `canInvite`, `friendCounts`, `friendPanel`), `web/src/dash/liveFlow.ts` (`liveView`, `livePick`, `liveBack`, `livePath`, `liveFromPath`, `liveFollow`, `liveLit`, `livePickIndex`, `pointerMoved`, `messageDrafts`, `mailDetail`, `messageActions`, `liveStatus`, `notifySnapshot`, `notifyCues`, `ASK`), `web/src/dash/XdashMenu.tsx` (`live`, `showLive`), `web/src/dash/Dashboard.tsx` (`liveAct`, `runLive`). Tests: `web/test/xdash-friends-model.test.ts`, `web/test/xdash-friends-screen.test.ts`, `web/test/xdash-messages-screen.test.ts`, `web/test/xdash-live-notify.test.ts`, `web/test/xdash-live-tv.test.ts`.
Switch: none.

The FRIENDS screen is the Live Today level's four menu bars, message area
and three status lines ([account.md](account.md)) filled with the signed-in
account's friends. The order, the marks and the action groups are the
owner's decisions; the detail lines' wording is ours (by-eye), as retail's
message area has no friends data to copy: retail drew its friends list in
the online dashboard, which isn't in our set.

## The screen

The main menu's FRIENDS flies to the Live Today level (the 1 s level
change) in its FRIENDS state, and B there flies back to the main menu on
FRIENDS. Signed out, `/dash/friends` keeps the 2D page (`Social.tsx`).
Inside the level a state change crossfades the words over 0.25 s, with no
flight (`crossfade`, [account.md](account.md#the-list-states)); the
highlight lands on the state's own bar.

The route and the state follow each other. A state's change pushes its
route (`toLive`); a route the page didn't push (loaded, the menu's pick,
the browser's back) sets the state (`liveFollow`, from the router's path,
which moves with the route's params, not the page's address, which the
router writes once the navigation settles). `liveFollow` gives null once
the state says the route, or when the route gives the same state again,
so a route that never reads back as itself (a gamertag in other letter
case, a gamertag or message id the data lacks) settles.

| State | Route | Pocket | Bars | Status lines |
|---|---|---|---|---|
| FRIENDS | `/dash/friends` | FRIENDS | the rows below | shown |
| A friend or request | `/dash/friends/<gamertag>` | FRIENDS | `friendActions` | hidden |
| HALO 2 | the friend's | FRIENDS | `gameActions` | hidden |

- **FRIENDS.** A on a row opens its state; A on ADD FRIEND opens the
  keyboard ("ADD FRIEND", the gamertag field). DONE checks the gamertag,
  looks it up and sends the request; TellUser says when no one has it or
  it is the account's own. The new request is lit on its row.
- **A friend or a request.** The message area keeps the row's detail. B
  goes back to FRIENDS on the row. A on JOIN GAME opens Halo 2 at the
  friend's session (the `h2recomp://join` link, `joinHref`), with a
  TellUser if nothing takes the link; INVITE TO GAME sends at once and
  TellUser confirms "Invitation sent to Cortana." (no error sound); SEND
  MESSAGE opens the keyboard "MESSAGE CORTANA", a message at most 31
  characters: the original keyboard's edit buffer (`EDIT_MAX` in
  `web/src/xdash/keyboard.ts`, from the data), kept by the owner's decision
  (message length (a)). The keyboard opens on that friend's own draft, else
  empty: a refused send keeps its text for the same friend, and a sent one
  clears it (`messageDrafts`, REPLY's too). ACCEPT accepts at once and lands on the new
  friend's row. REMOVE FRIEND, DECLINE and CANCEL REQUEST ask with
  AskQuestion, NO lit (`ASK`): "Remove Johnson from your friends?",
  "Decline Arbiter's friend request?", "Cancel your friend request to
  Kat?"; YES writes and goes back to FRIENDS.
- **HALO 2.** A on HALO 2 opens the game's own list on the same level
  (owner's decision F4 (a)): WATCH GAME and SERVICE RECORD, which leave for
  the stats pages. The message area keeps the friend's detail with
  "Halo 2" its second line ("Playing Lockout, Team Slayer" for a friend in
  a game). B goes back to the friend with HALO 2 lit.
- **Input.** Up and down move the highlight, scrolling past four rows with
  the List's arrows; left is B and right is A. The page's unseen buttons
  lie over the shown bars and arrows (hover lights a bar, a click is A on
  it) and the wheel steps a row; a live region reads the message area.
  A bar drawn anew under a resting pointer isn't pointed at: only a
  pointer that has moved since the bars were drawn moves the highlight
  (`pointerMoved`).
- **The highlight follows people.** On entering a state, and until it is
  moved there, the highlight is on the state's entry row, found by key
  each time the rows change: the first row (not ADD FRIEND as the rows
  land), or the friend B came back from (`liveLit`). Once moved, it stays
  on the same key as presence re-sorts the rows, and A picks the lit key's
  row, not the bar's index (`livePickIndex`).

A refused write (the server's words, `mailboxErrorText`) is a TellUser
with the error sound. The open sessions are polled only while the level
shows (`LiveSessions` in `Dashboard.tsx`). Picked on the room's TV,
FRIENDS and MESSAGES open the same way, once the site takes over from the
TV (`replicaRoute` in `web/src/dash/menu.ts`,
[web-room-tv.md](../../../apps/h2-web/web-room-tv.md)). Where the rows, marks
and arrows land on the picture, and how much the message area holds, are
in [notes/2026-12-01-friends-screens.md](../notes/2026-12-01-friends-screens.md).

## The rows

`friendsRows(doc, presence, now, sessions)` takes the friends document
(`FriendsDoc`, `web/src/api/social.ts`), a `presence(xuid)` lookup, the clock
and, optionally, the open sessions. It returns the rows top to bottom:

| Group | `kind` | `mark` | Order inside |
|---|---|---|---|
| Friend requests to you | `request` | `request` | newest first |
| Friends in a game | `playing` | `online` | gamertag, case-insensitive |
| Friends online | `online` | `online` | gamertag |
| Friends away | `away` | `online` | gamertag |
| Friends offline | `offline` | none | gamertag |
| Your requests waiting | `outgoing` | none | gamertag |
| ADD FRIEND | `add` | none | always last, alone when the list is empty |

A row is `{ kind, key, word, mark, xuid?, gameId?, detail }`. `word` is the
gamertag as the server writes it, or "ADD FRIEND". The marks map to the
Live Today friend panel's own icons: `request` is Icon_03, `online` Icon_02
and `invite` Icon_01 (owner's decision F2(a)); `invite` marks a game invitation in MESSAGES.
`presence` returns a `PresenceInfo` (`kind`, `game_id`, `since`,
`last_seen`); the screen folds the live account state over the document's
presence, as `friendPresence` does (`web/src/stats/clanBits.tsx`).

## The detail lines

The message area shows `detail`, one string per line, the gamertag first
(wording ours, by-eye). A line whose data is missing is left out, not
invented. Ages come from `ago` (`web/src/lib/format.ts`), so they read
"2h ago", "4d ago".

| Row | Lines |
|---|---|
| Playing | gamertag; "Playing Halo 2"; "map, game type" and "12 min in, 6 of 8 players" when the friend's open session is known (`mapName`, `gametype`, `seats` in `web/src/lib/sessions.ts`) |
| Online, away | gamertag; "Online" or "Away"; "Since 3h ago" when `presence.since` is known |
| Offline | gamertag; "Offline"; "Last seen 4d ago" when `presence.last_seen` is known |
| Request to you | gamertag; "Wants to be your friend"; "Sent 2h ago" |
| Your request | gamertag; "Request sent 1d ago"; "No answer yet" |
| ADD FRIEND | "Send a friend request to a gamertag." |

A friend's own state adds "Friends since 3/2/2026" (M/D/YYYY, as the
header's date) under these lines, from the friends document's
`friends_since` (`friendSinceLine` in `web/src/xdash/friendsModel.ts`);
the list keeps to presence.

## The actions

A friend's own actions stay on the friend; the game's are grouped under a
HALO 2 row that opens its own list (owner's decision F4 (a)). An action is
`{ id, word }`, the word upper case.

`friendActions(row, ctx)` returns the bars for the row's own state. `ctx` is
the open sessions, the signed-in XUID and whether that account has presence
(`viewerOnline`, its game signed in to Live).

| Row | Bars |
|---|---|
| Playing | JOIN GAME (only when `friendSession` in `web/src/lib/join.ts` finds a joinable session), INVITE TO GAME (see below), SEND MESSAGE, HALO 2, REMOVE FRIEND |
| Online, away, offline | INVITE TO GAME (see below), SEND MESSAGE, HALO 2, REMOVE FRIEND |
| Request to you | ACCEPT, DECLINE, HALO 2 |
| Your request | CANCEL REQUEST, HALO 2 |
| ADD FRIEND | none; the screen opens the keyboard |

`gameActions(row, ctx)` returns the HALO 2 sub-state's bars: WATCH GAME when
the row is playing and carries a `gameId` (the stats page of that game, as
the 2D page's "watch game" does in `web/src/dash/Social.tsx`), then SERVICE
RECORD always.

### INVITE TO GAME

The bar shows on a friend (not on a request) while the signed-in account
hosts exactly one open session the friend isn't in, and the account has
presence (`hostedSession`, `canInvite`); otherwise there is no bar. A sends
a signed `GameInviteSent` onto the friend's mailbox (`mailboxWrites.invite`,
`mailbox.sendInvite`). Who may invite is the owner's decision (a): the
party leader only, as built, matching the game; the server's rule stays as
it is. This is the rule the server and the game apply:

- The server takes an invite only from the signed-in host of an open
  session (`crates/live/live-server/src/mailbox.rs:72-78`).
- The game invites only to the lobby its own console advertises
  (`crates/live/live-hle/src/state.rs` `invite_to_lobby`,
  `crates/live/live-hle/src/sessions.rs` `lobby_id`), so the party's leader
  invites and its members don't.
- The party privacy (Open, Friends Only, Invite Only) reaches the server as
  the session's `visibility` (`public`, `friends`, `invite`): the title's
  privacy screen and its squad session's privacy at `+0x498c` drive the HLE
  (`crates/extensions/game-core/src/custom_games.rs` `visibility_of_privacy`,
  `squad_visibility`, `install_privacy`), which sends it in the
  advertisement and its updates (`crates/live/live-hle/src/sessions.rs`
  `set_visibility`). The site reads it as `Session.visibility`
  (`web/src/lib/sessions.ts`). Invitations pass every visibility
  ([live-custom-games.md](../../live-custom-games.md)), so the bar shows at
  all three: the leader invites at each.

An invite-only session whose endpoint the server only declares (not one it
saw the host connect from, and not a local address) is never listed, even
to its host (`Endpoint::listable`, `crates/live/live-proto/src/session.rs`),
so the site can't see it and shows no bar for it.

## MESSAGES

The main menu's MESSAGES flies to the same level in its MESSAGES state
(`/dash/messages`); signed out, the address is the sign-in List. The bars
are the mailbox (`web/src/state/mailbox.ts`), newest first, one per item,
each its sender's gamertag; a game invitation carries Icon_01. Friend
requests stay in FRIENDS (owner's decision M1). The status lines show, as
on FRIENDS.

The message area shows the lit item (`mailDetail`, wording ours, by-eye):
"Cortana, 2 h ago" then the text; an invitation "Johnson, 5 min ago",
"Invites you to a game of Halo 2", then the map and game type and "6 of 8
players" while its session is open. On the list a text longer than the
area's 8 lines ends in "…"; in the message's own state it shows whole and
scrolls (owner's decision Q7): past the top or last bar, up and down move
the text a line, and page up and down four. An empty mailbox has one bar,
NONE YET, and "No messages. Friends' messages and game invitations come
here." (the Games screen's rule for an empty list); A on it does nothing.

| Item (`/dash/messages/<id>`) | Bars | A on each |
|---|---|---|
| Message | REPLY, DELETE, SERVICE RECORD | REPLY opens the keyboard "MESSAGE CORTANA" and sends; DELETE asks "Delete this message from Cortana?" (NO lit); SERVICE RECORD leaves for the stats page |
| Invitation | JOIN GAME, DECLINE, BLOCK | JOIN GAME accepts and opens Halo 2 at the session (`h2recomp://join`); DECLINE at once; BLOCK asks "Block game invitations from Johnson?" |

`messageActions(item)` returns those bars. B goes back to MESSAGES on the
item's row; an item deleted, declined or blocked leaves the list, and the
highlight lands on MESSAGES (`liveResolve`).

## The friend panel

`friendPanel(counts)` returns the three status lines, in the order of
`LIVE_STATUS` (`web/src/xdash/live.ts`): "N Game Invitation(s)", "N Friend(s)
Online" and "N Friend Request(s)". Zero is written as a number and 1 is
singular; no line or count hides at zero, on ACCOUNT, FRIENDS and
MESSAGES alike (the owner's decision). `friendCounts(rows, invites)` counts the requests to you and the
friends playing, online or away; invitations are pending game invites only
(owner's decision M2), so the caller passes that count. `liveStatus(data)`
gives the lines from the level's data, which follow the friends document,
the presence on the stream and the mailbox as they change; ACCOUNT shows
the same lines
([account.md](account.md)).

## Notifications

Retail's only cue for a game invitation, a friend request or a friend
coming online or going offline is a sound, and the panel's counts refresh
(owner's decision M3: no toast, no main-menu badge). While the replica shows
(the main menu or a level behind it) and both the friends document and the
mailbox have been read, `Dashboard.tsx` compares snapshots of the data
(`notifySnapshot`) and plays at most one of each sound for a change
(`notifyCues`): `invite` for a new pending invitation, `request` for a new
request to you, `online` and `offline` for a friend's presence. The first
read is quiet, as is a snapshot for another account. The four sounds are
synthesised by ear (`dashSound.ts`, [xdash.md](../xdash.md#sound)).
