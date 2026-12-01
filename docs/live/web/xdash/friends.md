# The 3D dashboard's FRIENDS screen

Status: The model is built; the screen isn't yet.
Code: `web/src/xdash/friendsModel.ts` (`friendsRows`, `friendActions`, `gameActions`, `friendCounts`, `friendPanel`). Tests: `web/test/xdash-friends-model.test.ts`.
Switch: none.

The FRIENDS screen is the Live Today level's four menu bars, message area
and three status lines ([account.md](account.md)) filled with the signed-in
account's friends. This page covers the model the screen draws, which is
pure (no three.js, DOM or fetch). The order, the marks and the action
groups are the owner's decisions; the detail lines' wording is ours (by-eye),
as retail's message area has no friends data to copy.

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
and `invite` Icon_01 (owner's decision F2(a)); no row carries `invite` yet.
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

## The actions

A friend's own actions stay on the friend; the game's are grouped under a
HALO 2 row that opens a sub-state. The owner asked for the game's actions
to be grouped; this shape is the one proposed for sign-off and may change
with it. An action is
`{ id, word }`, the word upper case. `FriendActionId` is a union, so a new
action (INVITE TO GAME is pending the owner) is one more member.

`friendActions(row, ctx)` returns the bars for the row's own state. `ctx` is
the open sessions and the signed-in XUID.

| Row | Bars |
|---|---|
| Playing | JOIN GAME (only when `friendSession` in `web/src/lib/join.ts` finds a joinable session), SEND MESSAGE, HALO 2, REMOVE FRIEND |
| Online, away, offline | SEND MESSAGE, HALO 2, REMOVE FRIEND |
| Request to you | ACCEPT, DECLINE, HALO 2 |
| Your request | CANCEL REQUEST, HALO 2 |
| ADD FRIEND | none; the screen opens the keyboard |

`gameActions(row, ctx)` returns the HALO 2 sub-state's bars: WATCH GAME when
the row is playing and carries a `gameId` (the stats page of that game, as
the 2D page's "watch game" does in `web/src/dash/Social.tsx`), then SERVICE
RECORD always.

## The friend panel

`friendPanel(counts)` returns the three status lines, in the order of
`LIVE_STATUS` (`web/src/xdash/live.ts`): "N Game Invitation(s)", "N Friend(s)
Online" and "N Friend Request(s)". Zero is written as a number and 1 is
singular. `friendCounts(rows, invites)` counts the requests to you and the
friends playing, online or away; invitations are pending game invites only
(owner's decision M2), so the caller passes that count.
