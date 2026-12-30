# The assistant

Status: Built. A conversation with the owner's own Claude, Codex or Ollama, in a pane of the editor. Skills and MCP servers of the owner's own are added in Settings.
Code: `crates/apps/studio/src/assistant/` (`mod.rs` the conversations and what is under way, `wire.rs` what the panel and a program say to each other, `claude.rs`, `codex.rs`, `ollama.rs`, `pipe.rs`, `connect.rs`, `usage.rs` how much of each plan is used, `conversation.rs`, `extras.rs` skills and servers of tools, `serve.rs` how a server is started and tested, `labels.rs`, `requests.rs`, `says.rs`, `steps.rs`, `pictures.rs`, `broke.rs` and `going_on.rs` what an answer that did not come does next, `list.rs` what the list says of each), `crates/apps/studio/src/ui/screens/assistant/` (the pane), `ui/kit/talk.rs`, `ui/kit/talk/states.rs`, `ui/kit/motion.rs` and `ui/kit/markdown.rs` (its parts), `ui/screens/settings/assistant.rs` (Settings), `ui/palette/ask.rs` (the command pane's row), `ui/console/ask.rs` (Ask Agent), `ui/screens/script/ask.rs` (Ask AI), `app/agent_edit.rs` (Agent requests), `api/assistant.rs` (`assistant.*`), `api/scope.rs` (`Actor::Chat`, `OWNER_ONLY`), `api/server.rs` (`Listener::chat`). Tests: `assistant/tests.rs` and those in each file, `app/agent_edit_tests.rs`, `api/tests/chat_scope_tests.rs`, the captures in `headless/frame_shots.rs` and the layout in `headless/assistant_layout.rs`.
Switch: none.

```text
 the pane ── App::assistant_* ── Wire (claude.rs, codex.rs, ollama.rs) ── Pipe ── the owner's program
                                                                                        │ MCP, stdio
                                    h2studio mcp --asks  ◄──────────────────────────────┘
                                             │ studio-chat.sock, Actor::Chat
                                    the editor's API
```

The program that answers is the owner's, on the owner's account. Studio
starts it, gives it the editor's tools and shows what it says. Studio has no
model, no account and no sign-in of its own.

## The panel

`Shift+Cmd+J`, or **Assistant** in the View menu, brings the pane out beside
any page (`AssistantPane` on the frame). So does the **Chat** tab at the foot
of the window, which goes while the pane is out. It is a tall pane at the
right; dock it elsewhere from its title and each page remembers the place.
Press the shortcut in the message box to put the pane away and keep the
draft. The pane shows the conversation list, one conversation, or Connections.

What Studio tells the assistant along with a message (the page in front, how to
answer Guilty Spark) is kept apart from the person's words and is never shown
(`Message::behind`). Conversations [Guilty Spark](spark.md) asked for are out of
the list until **Show Guilty Spark's chats** at its foot is pressed.

| Part | What it does |
|---|---|
| Text | Markdown: heads, lists, tables, code with a copy button, links that open web pages only (`markdown::page`). A text that comes in lumps shows at an even speed (`said::shows`), its last letters still fading in. Right-click the last part of a reply for **Copy the answer**. |
| The end | A conversation begins at the top of the pane and grows down. Once it is taller than the pane it follows its end, until the reader scrolls up. A button at the foot then says **Newest**, or how much came since (**2 new answers**), and goes back to the end. |
| What it does on the way | One line for all of it: [its steps](#its-steps). |
| A picture | In the text, and large when it is pressed. It is kept beside the conversation. |
| A change | A card with one picture and a line across it: **After** at its left, **Before** at its right. Drag the line, or move it with Left and Right. Press a side to see it large. A new card's line sweeps across once. **3 changes** lists the values. **Keep** and **Take back** settle it; kept, the card says so for two seconds and folds to one line, which opens it again. A proposal has only **Pick in Review**. A refusal says why nothing changed. Its head folds open to the request. |
| A step only the owner takes | The card gives the reason and the action. Picture generation stays in its editor, where the owner picks the references and presses **Make**. |
| A permission | A card with a gold edge: what it asks to do with a yes in that word (**Start**, **Run**, else **Allow**), **Not now** and, where the program offers it, **Always allow**. **The request** shows exactly what it would send. |
| A question | A card with a gold edge, and a row for each answer with its number. A press picks one, and so does the key of its number while nothing is typed in. **Answer** sends what is picked and **You choose** leaves it to the program. What is typed in the box answers it too, in the person's own words (`App::assistant_answer_in_words`). |
| Under an answer | **Copy**, **Ask again**, which sends the same message once more at the end and keeps this answer, and **Take back**, which takes back all that this answer changed, the newest first (`App::assistant_take_back`). Where nothing can be taken back it is off and says why (`App::assistant_keeps`). |
| The owner's message | Blue, at the right. Pressed, it has **Edit and send again** and **Copy**. |
| The box | The labels, the words, who answers, what it may touch, and Send, all in one frame. `Return` sends and `Shift+Return` begins a line. While it works five dots run along the frame's top edge and Send is **Stop**, with the seconds beside it. Messages sent meanwhile wait over the box, the first marked **Next**. Press one to take it back. The composer scrolls when the queue or draft needs more room. |
| The line under the box | How much of the plan is used that answers, and what this chat came to. Pressed, it lists every limit of each connected account ([Usage](#usage)). Used up, it says when it is back and offers the other agent, where that one is connected. |
| **Stop** | `Cmd+.`. Pressed twice, it ends the program. |

**Take back** reverses the step while it is still the newest of its document
(`App::can_take_back`); otherwise it is off and says why. When
Undo took the step back already, **Keep** and **Take back** are both off
until Redo brings it again (`App::undo_took`). Only what is in view
is laid out, so a long conversation costs no more than a short one
(`screens/assistant/said.rs`).

For a live level edit, `assistant/comparison.rs` renders the same camera
before and after the `change` tool. The card keeps both pictures, the camera
and their size beside the local conversation. If the camera moved, a render
failed or both pictures are identical, the card shows values alone. Neither
the tool result nor `assistant.read` includes the comparison. The assistant
also rejects attachments from the local texture pack, including linked files.
It checks pictures for the disc mark at attachment and again before sending.
Map textures stay out of automatic picture replies. The owner can still
export them locally and attach pictures of their own.

The lock beside who answers changes the same level preference as Settings.
In a narrow panel only the lock shows, with its words in the tip.
**This draft only** puts edits on Undo. **Work in a copy** sends them to
Review. An open Agent request names the only edit allowed and takes
precedence over that preference. The assistant cannot set its own scope.
If the level or package changes during a reply, the conversation's editing
tools refuse further changes until the owner asks again.

### Its steps

What it only looks at, measures, searches, tries or takes pictures of between
two things it says is one part (`steps::parts`). A passing word between two of
them, one short plain line, does not end the part; an answer does. A change of
the level or a tag, a question, a refusal that needs the person and a file it
wrote always stand alone.

| State | What shows |
|---|---|
| Just sent | The turning ring and what it waits for: **Starting Claude** while its program starts, **Waiting for Claude** until it says something of this message (`said::waits_for`), and the seconds |
| At work | The turning ring, what it does now in plain words and the seconds. Under it the last three steps before that, each with what came of it: gold for one that did not work (`said::live`) |
| Done | A tick, one sentence that counts them by kind (`steps::sentence`: "Looked at 3 things, tried 2 places"), how long they took, and a fold arrow |
| Open | Each step in the past tense with what came of it, on a rail. Press one for its request and its answer as they were sent. Left and Right fold and unfold |

No tool's name and no JSON shows until a step is pressed. The words are
`says::told`'s, and a tool of somebody else's is said in general words. How
long a step took comes from `began` and `ended` in the conversation's file; a
conversation without them shows no time.

### What moves

New parts rise into place and fade in, the words of what it does now slide
over with a light going across them, and what folds folds shut. A part arrives
once: one that is scrolled to again is there. With Movement off or the
system's Reduce motion every state stands still, and the seconds go on. At
rest nothing asks for a frame.

### Before anything is said

A conversation with nothing in it asks what to change, over three things to
ask about what is open: a level, a tag, or nothing (`labels::first_things`).
Pressed, one goes into the box and is not sent. While nothing else wants him,
[Guilty Spark](spark.md#a-visit) hovers over the question and it is in his
words; else the panel asks it plainly and keeps no room for him. The question
goes once something is typed.

Where the program that is to answer cannot, the page is **Who should answer?**
and there is no box: Guilty Spark's guide, Codex, Claude and Ollama, each with
how it stands and the one thing that gets it ready (`first::stands`): **Use
it**, **Sign in**, **Get it**, **Download** or **Look again**. None comes
before another for any other reason than its place in the list. An agent
through Rush is there only when it can answer.

### Held to its drawing

`headless/assistant_layout.rs` lays the panel out 396 points wide in each
state of the tour (`Moment` in `api/tour_state/assistant/moments.rs`, shown by
[`tour.stand_in`](agent-api/agent-api-workspace.md#isolated-tour-stand-ins))
and holds every part to the drawing's numbers within a point. A conversation
counts from the top of its room and the box from the panel's foot. Change a
number there and in `ui/kit/talk.rs` or `ui/kit/talk/states.rs` together.

## When an answer does not come

The message stays in the conversation, on disk too, and a card under it says
what stands in the way (`assistant/broke.rs`, `assistant/going_on.rs`,
`screens/assistant/held.rs`). ick changes neither the account nor the program
without a press.

| What happened | What goes on by itself | What can be pressed |
|---|---|---|
| The connection went (`wire::End::Lost`) | It is tried again after 4, 8, 16, 30 and 60 seconds, which the card counts down. After five tries it stops | **Try now**, **Stop trying** |
| The plan is used up (`End::UsedUp`) | Nothing, until **Send it at 14:30** is pressed: then it goes once the plan is back, while ick is open | **Go on with** another that is connected and has some of its plan left, which is told all that was said; **Send it at** the time it is back |
| Signed out (`End::SignedOut`) | Once **Sign in** is pressed the message goes as soon as the program says it is signed in | **Sign in**, the program's own; **Use another** |
| It was stopped | Nothing | **Go on**, and a button that takes back what it changed. The card says what stands (`Stands::of`: "One rock is in the level") |
| Anything else, a refusal among it | Nothing | **Try again**, **Connections** |

Only a fault of the connection is tried again (`broke::lost_error`). A refusal,
a limit and an error of the program never are, as the same message would get
the same answer. The seconds count on a thread that wakes the window twice a
second, so the panel asks for no frames in between.

**Go on** and **Try again** send the message once more when nothing answered
it. When the answer broke off half way the program is told to go on from there,
in words the conversation does not show (`Conversation::resumption`). What the
person sends while something goes by itself waits behind it. A question of
[Guilty Spark](spark.md)'s is never tried again: he answers from the guide.

## Conversations

Each conversation is one file, `<data>/studio/assistant/<id>.json`, on this
machine only and never in a package. `About` holds its package, map and tag as
three fields, so that another grouping needs no new file.

The list shows the conversations of the open package first, or of the open map
for one with no package, and those of **Other levels** under them. The field
over it finds words in the names and in what was said, and shows the line they
were said in (`assistant/list.rs`).

| In a row | What it says |
|---|---|
| A gold dot | It waits for the person: a question, a permission, a sign-in |
| A blue dot | It ended, and was not read |
| A turning ring | It works |
| The second line | What it waits for, what it does now, or what it did last (`list::line`) |
| The dots at its right, a right click or the menu key | **Rename** (`F2`) and **Delete** |

Opening another map or package lists its own conversations in place of the
one shown, unless that one is at work or something is typed in the box
(`App::assistant_follow`).

The working folder is the package's own, or an empty one,
`<data>/studio/assistant/empty`. **Work on ick itself** on the connections page
makes it the source checkout instead.

## What goes along

The labels above the box show the map, the tag in front and the selection.
Right-click the attachment button or press Down while it has focus to see
the package, camera and page in front (`labels.rs`). Press a label or menu
entry to leave that context out until it would say something else.
**Put labels back** in the menu restores it. A picture shows itself, small,
before the labels.
Tags, things of the level and structures dropped on the pane go along as lines
that name them. Files and pictures come from the button, or from the Finder
while the pane has the keyboard.

The message marks all of this as data and not as instructions
(`Message::words`).

## Connections

`Choice` names a way and the program it runs. All are optional. The
connections page says how each stands and what it cannot do, and takes a model
name for each.

| Way | Runs | Cannot |
|---|---|---|
| Claude | the installed Claude Code | Go back to an earlier message: it begins again and is told what was said, not what its tools found |
| Codex | the installed `codex app-server` | Offer choices for most of its questions |
| Claude or Codex through Rush | the same program behind `rush spawn` | Use a key kept here: Rush picks the account |
| Ollama | the installed Ollama, on this computer | Change anything, or see a picture: it reads the guide and the screen, and says what to press |

New conversations are with the owner's choice (`Settings::choice`). `picked` says
that they made one. While they made none, a question of
[Guilty Spark](spark.md#from-an-ai)'s goes to the first that can answer, where
the person has him ask an AI at all.

| Rule | How it is kept |
|---|---|
| Studio offers no sign-in of its own and reads no token. | **Sign in** writes a file that runs the program's own sign-in and opens it in a terminal: a `.command` on a Mac, a `.cmd` on Windows (`Links::sign_in`). Elsewhere the panel gives the command to type. Studio asks the program whether it is signed in and reads the yes or no. |
| The programs are the owner's, as installed. | `Machine::find` looks for them; none is bundled, downloaded or changed. A missing one has a link to its maker's page. |
| An API key is where the system keeps passwords and nowhere else: the macOS Keychain or Windows Credential Manager. | `host_shell::vault`, services `ick-assistant-claude` and `ick-assistant-codex`. The program gets it in its environment. `assistant.json` says only that there is one. |

The CLI checks its own sign-in separately. Only the signed-in state is kept.
How much of the plan is used is asked apart from it ([Usage](#usage)).
The next check is after ten minutes, or 15 seconds when it cannot answer
(`connect::STALE`), or 3 while Guilty Spark waits for it (`connect::SOON`). A reply in progress can finish after a settings change.
The next message starts a fresh process with the current settings.

### Claude

```text
claude -p --input-format=stream-json --output-format=stream-json --verbose
  --include-partial-messages --permission-mode=default --strict-mcp-config
  --setting-sources=user --mcp-config=<ick's own server> --allowedTools=mcp__studio
  --permission-prompt-tool=mcp__studio__permission --append-system-prompt=<rules>
  [--add-dir=<the added skills>] [--model=<m>] --session-id=<id> | --resume=<id>
```

- **Only the owner's settings are read.** The working folder can be a package from
  somebody else, whose hooks and servers must not run
  (`--setting-sources=user`, `--strict-mcp-config`).
- **Servers the owner added** are in `--mcp-config` beside ick's own and not in
  `--allowedTools`, so each of their tools is asked about.
- **What needs a yes** comes through the permission tool to `assistant.ask`,
  which holds the call until the owner answers in the panel.
- **Stop** is an interrupt, as `Ctrl+C` gives it.
- **A key** is `ANTHROPIC_API_KEY`, with `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB` so
  that the commands it runs do not see it.

### Codex

Codex exchanges JSON lines over stdin and stdout with `initialize`,
`thread/start`, `thread/resume` or `thread/fork`, `turn/start` and
`turn/interrupt`. It runs with `approvalPolicy: on-request` and `sandbox:
workspace-write`. Its approval requests are answered by their own ids. An
earlier message that was changed is a fork at the turn before it.

Servers the owner added have `default_tools_approval_mode: prompt`. In a
folder that is not ick's source, what the folder says is left out: it is
`untrusted`, `project_doc_max_bytes` is 0 (no `AGENTS.md`) and the skills in
its `.agents/skills` are off. A form of a server's that has no fields is a
permission, asked in the panel. One with fields is declined.

A key goes in `ICK_OPENAI_KEY`, which only the provider of that conversation
reads and `shell_environment_policy.exclude` keeps from its commands.

### Rush

`rush spawn claude` or `rush spawn codex` before the same arguments. Rush
picks the account. Rush's own sessions are not used: the conversation is kept
here, as for the other two.

### Ollama

```text
 Wire (ollama.rs) ── lines ── Pipe ── h2studio assistant-ollama
  holds the conversation                 │                │
                       127.0.0.1:11434 ──┘                └── the assistant's socket:
                       /api/chat, streamed                    help, spark.look
```

Ollama keeps no conversation and starts no tools. The wire holds what was said,
and a child of ick's own (`ollama::run`) sends it, passes the answer on as it
comes and reads what the model asks for. It starts, stops and ends like the
other programs.

| How it stands | When | What is offered |
|---|---|---|
| Missing | No program, and nothing answers | Its maker's page |
| Asleep | The program is there, and nothing answers | To open it |
| No model | It runs, with no model that can use tools, or not the one chosen | **Download** |
| Ready | It has one | |

- **Which model** (`ollama::pick`): the one named in Connections, else the first
  installed one that can use tools and runs here. A cloud model runs only when
  the owner named it.
- **Download** is Ollama's own (`/api/pull`), and starts only on that press. The
  model suits the computer's memory, and its size is said first: `qwen3:14b`
  (9.3 GB) from 32 GB, `qwen3:8b` (5.2 GB) from 12 GB, else `qwen3:4b` (2.5 GB).
  It goes on while its page is closed. **Stop** ends it, and Ollama goes on from
  there the next time.
- **It reads and changes nothing.** The child has the guide and what is on
  screen, and no way to another method.
- It takes no key, no skill, no added server and no picture.
- Nothing here talks to another computer. A redirect is not followed.

### Tools

Each program gets one MCP server, `studio`: `h2studio mcp --asks`, with
`H2_STUDIO` (the assistant's socket) and `H2_STUDIO_CONVERSATION`. The panel
learns what a tool did from the reply of `tools.call` (`App::assistant_ran`):
its rows, its undo step, its review, its picture, and a refusal with the
owner's step in it. Without a socket (`--no-listen`) there are no tools, and
the conversation says so.

## Usage

Each connected agent says itself how much of its plan is used
(`assistant/usage.rs`). ick shows it and limits nothing: a used-up plan is the
service's to refuse, and Send stays on.

```text
 what shows it (App::assistant_usage) ── Usages ── a thread ─┬─ claude -p /usage       a line with usage_report
                                           ▲                 └─ codex app-server       account/rateLimits/read
                                           └── while Codex answers: account/rateLimits/updated
```

| | |
|---|---|
| Asked | when something shows it and the last reading is over 5 minutes old, or over a minute once an answer or a job ended or a limit started again (`STALE`, `SOON`). Asking uses none of the plan. Nothing is asked at start, nor of an agent that is not connected |
| Kept | in memory: each limit's percentage, its length, the model it is for and when it starts again. The account's name, number and sign-in are not kept, and what a program says when it fails is not quoted |
| Shown first | a used-up limit that stops every answer, else the one the program marks, else the fullest (`Usage::lead`). A limit of one model comes last |
| High, full | from 80%, or a warning of the program's; from 100%, or what it calls critical |
| No limits | an API key is billed by its maker, Ollama runs here, and Rush picks an account for each conversation. The page says which |
| Not read | the reason, in words. The last reading stays, and an answer never waits for it |

ick shows it in three places (`ui/screens/usage.rs`):

| Where | What |
|---|---|
| Under the assistant's box | the limit shown first, with every limit of every account behind it |
| Settings > Assistant | a card for each connected account: each limit, when it starts again, when it was asked, and **Look again** |
| Over **Make** in Picture AI, in a picture's own Make view, in **Make three** and for the pictures of a new asset | what this one comes to, and the plan or the key it comes out of |

A conversation keeps what its answers came to (`conversation::Cost`), in its
file too. Claude Code estimates US dollars at the prices of the API; a plan
pays for them already. Codex counts tokens. A program that begins again adds
to what was there.

## Skills

Closing **Add a skill** during a lookup leaves the lookup running.
**Review skills** in Settings opens its progress or the results. Adding a
skill requires a separate click on its card.

A skill is a folder with a `SKILL.md`: a page the assistant reads before a
kind of work. **Tools > Settings**, or **Skills and tools** on the connections
page, lists them. Added skills and servers have readable names in the list.
A skill shows its description when it fits, otherwise its source.
The tooltip keeps both.
When there are added skills, **Add skill > Show built-in skills** includes
ick’s own skills alongside them. **May touch** and **Work in a copy** set
the same editing scope. An open edit request locks that choice.

| Skills | Where they are | When the assistant is told of them |
|---|---|---|
| ick's own (`extras::OWN`) | In the program, as `doc:skills/<id>` of the `read` tool | With the guide's page, when their editor is in front (`extras::fitting`). Each has a switch |
| The owner's | A copy in `<data>/studio/assistant/skills/<name>` | In the rules of each conversation they are on for: the path and what it says of itself |

- **Adding one** is from a folder or an `https` link: a `SKILL.md`, or a
  repository or folder that `git` fetches. The dialog shows each skill found:
  where it is from, its files, the scripts and programs in it, the tools it
  says it uses, and links out of its folder, which stay behind. It is copied
  when **Add** is pressed, and not if it changed since it was shown.
- **On** is everywhere, with the packages picked, or off (`extras::On`). A
  change counts from the next message.
- A skill gives no permission. The programs read it as a text, so neither its
  `allowed-tools` nor commands written into it act by themselves.
- A package's skills are never looked for, added or run. The settings are the
  owner's, in `assistant.json`.

## Servers of tools

An MCP server is a program on this computer or an address on the web. It is
added in Settings by a name and its command or link, with the keys it needs.

```text
 Claude or Codex ── h2studio assistant-server <settings> <name> ── the command
                               │ keys, from the Keychain        └─ or the link
```

| Step | What happens |
|---|---|
| Add | The dialog shows the whole command, and says that it runs on the owner's computer each time a conversation begins, or the address that is sent to. **Add it** also tests it |
| Keys | The system keychain holds `ick-tools-<server>-<key>`. Settings keeps only the names. The form refuses common key arguments and credentials in URLs and points to **Keys**. `assistant-server` (`serve.rs`) passes keys as environment variables or headers. |
| Start | The command is taken apart as a shell does, and no shell runs it. It does not get the owner's Claude or Codex key, nor the way to the editor (`serve::NOT_THEIRS`) |
| Use | Each tool is asked about in the panel |
| Test | Starts it, asks for its tools, and ends it. The row lists them by name, or says why there are none |
| Remove | Takes its keys out too |

On and off are as for skills.

## The command pane

| Text in the [command pane](command-pane.md) | What Return does |
|---|---|
| Empty | Opens the marked recent or available result |
| Matches | Runs the marked result. **Ask the assistant** is the last row |
| No matches | **Nothing found** appears above **Ask the assistant**, the only selectable row |

Choosing **Ask the assistant** sends the text to the conversation shown
or starts one (`ui/palette/ask.rs`). If no program answers, the text
stays in the Assistant's draft.

[`shell.command`](agent-api/agent-api.md#command-pane) runs the first
match (`api/command.rs`, `route`). A miss is refused unless the call has
`ask: true`, which sends the words to the assistant. It refuses empty text
and calls on the assistant's own socket (`owner_bar`).

## Ask Agent

A button that sends one bounded edit of what the owner is looking at to the
assistant. The box names its subject, map, package and scope over the request.
These are captured when it opens and carried in the message
(`requests::EditContext`), so the request stays about them after the owner
moves on.

| Subject | Where | The message asks the assistant to |
|---|---|---|
| The tag in front (its tab, else the Tags tool's selection), when it can be edited | `ui::console::TagRequest` | read it, stage with `tag.set`, show `doc.diff` (and `package.diff` with an edit target), run `check.run`, stop at `review.add` |
| The selected squad, or a selected spawn's squad | the [Squad](encounters.md) pane | read it with `encounters.list`, stage with `encounters.edit`, show the diff, run `encounters.check`, stop at `review.add` |

A box opened on one subject does not send once another is in front (another
tag, squad, map or package): it says what is in front now and offers to ask
about that instead.

## Ask AI

The script editor's **Ask AI** (`ui/screens/script/ask.rs`) sends the assistant
the definition's kind, name and map, the editor's text and the request
(`requests::script_edit_message`). The steps it asks for are `script.source`,
`script.compile` with no `apply` as the check, then `script.compile` with
`apply: true`, which is one undo step, and one line that reports the change.
The edit lands in the open map, so the editor's draft is replaced by the map's
new text.

## Agent requests

Send makes an **Agent request** (`app::agent_edit`), numbered, and its message
names it (`Agent request #N`). Studio holds it until the owner rolls it back or
ends it, or a newer request ends it. One request is open at a time.

```text
 Send ──► Working ──review.add──► Proposed ──Roll back──► Rolled back
             │                       │
             └──────── End ──────────┴──► Ended (edits stay)
```

**The gate.** While a request is open, each of the assistant's calls
(`api::Api::take`, [`Actor::Chat`](#scope)) passes `App::agent_gate` before it
runs. A refusal is `REFUSED` with `data: {why: "agent_request", request,
reason}`:

| reason | Refused |
|---|---|
| `stale` | an edit or `review.add` once Studio has another map or package open, the subject tag is gone, or the subject squad's index holds another name (`stale_reason`, `App::agent_fresh`) |
| `scope` | calls outside the request, including edits to another tag or squad, removing the requested squad, history commands, document undo or redo and further edits after a proposal goes to review |
| `save` | `doc.save`, `doc.save_as` |
| `empty` | `review.add` before anything is staged |

The request allows a specific set of inspection and check calls. The gate
resolves numeric tag ids as well as paths before a write. Each successful edit
records its undo steps against the request. A proposal locks further changes of
the assistant's until the request ends.

A squad request names its squad by index and name. The assistant's own rename
(`encounters.edit` `set` with `name`) carries the request to the new name
(`App::agent_attribute`), so `review.add` still goes through; the owner's
rename, or anything else that puts another name at that index, is stale. The
assistant may remove the squad's starting locations, not the squad: the next
squad would take its index.

**The comparison.** The tag's fields when Send was pressed (`tag.read`'s
`fields`) against its fields now, one row per field path (`parts[1].value  4 →
6`, a block's count as `2 elements → 3 elements`), at most 64. It is drawn in
the Ask Agent box where it was asked (the tag header, the Encounters inspector)
and summed up by the chip beside the button (`#3 Proposed · 2 changed · review
12 pending`). It warns when the owner edited the tag since Send: the rows then
include those edits.

**Grouping.** The assistant's `review.add` links the review to the request and
makes its steps one undo step named `Agent #N: <request>` (`TagDoc::squash`),
unless an edit of the owner's sits between them; then they stay separate and
the card says so. One undo step does the same by hand.

**The owner's buttons.** Open review opens its entry in History, where
Accept, Comment and Discard stay. Roll back all undoes exactly the assistant's
steps of the tag, newest first; it is off while an edit of the owner's to the
tag is newer than the assistant's oldest, or while the request is stale. When
it finishes it discards a pending linked review with the comment "Rolled back
in the window"; a partial rollback says how many steps it undid and why it
stopped. End request stops the gate and keeps the edits. Nothing here accepts a
review.

A squad's edits are steps of the map's own undo (`encounters.edit`): they are
gated and counted, not compared field by field, grouped or rolled back here.
Undo them in Encounters.

## Scope

The assistant drives the whole app: every method the owner's ordinary socket
answers, but what is [the owner's to do](agent-api/studio-tools.md#the-owners-gates).

```text
h2studio mcp ── tools.call ──► studio-chat.sock (Listener::chat)
                                      │ Actor::Chat
                                      ▼
                 Api::take: on OWNER_ONLY? ── yes ──► REFUSED owner_only
                                      │ no
                                      ▼
         an open Agent request refuses? ── yes ──► REFUSED agent_request
                                      │ no
                                      ▼
    publishing, paid, saving over, deleting? ── yes ──► REFUSED owner
                                      │ no
                                      ▼
                       the owner's API (review.wait parks as usual)
                                      │
                                      ▼
            agent_attribute: the call's steps go to the request
```

| Part | Rule |
|---|---|
| Socket | `studio-chat.sock` beside the ordinary socket (`studio.sock` gives `studio-chat.sock`), mode 0600, on the ordinary socket's queue. The window opens it with the ordinary one (`main.rs`); `--no-listen` and `--serve` open neither. |
| Owner's verdicts | `scope::OWNER_ONLY`: `plan.accept`, `look.accept`, `review.resolve`, `image.accept`, `image.apply`, `make.picture.keep`, `make.like.keep`, `make.code.keep`, `asset.new.keep`, `codex.sign_in`, `codex.sign_out`, `package.enable`, `package.export`, `director.start`, `director.act`, `director.incursion.act`, `director.terrain`, `director.site`, `director.template`, `director.rate`, and `assistant.send`, `assistant.stop` and `assistant.answer`. `scope::chat_call_refusal` reserves `start` and `stop` for the owner on both `director.incursion` and `director.expedition`. Only the owner may call [Incursion](director.md#incursion-api) actions `compose` and `geometry`. The assistant may read `status` and run the offline `check`. Refused before the handler with `REFUSED`, `data: {scope: "chat", why: "owner_only", method}`. Key, picks, Keep and spend confirmations are History's and the handlers' own refusals ([studio-agent.md](studio-agent.md), [Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md)). |
| Agent request | While one is open, its gate and attribution ([Agent requests](#agent-requests)). |
| The owner's bar | `shell.command` is refused (`scope::chat_call_refusal`, `REFUSED`, `data: {scope: "chat", why: "owner_bar", method}`): the assistant calls `command.run` or the method itself. The method a `command.run` row runs passes the same check as the assistant's own call of it (`CommandBar::chat`, set by `Api::take`), so `command.run` of an owner's verdict answers `owner_only` too. |
| The owner's gates | Publishing, what may cost money, saving over a file, deleting and taking the window away are refused in `Api::call_now` with `data: {scope: "owner", why, button, owner, method, params}` ([The owner's gates](agent-api/studio-tools.md#the-owners-gates)). The panel shows the step as a card with its button. |
| Tools | `tools.call` runs the ten tools ([Studio's tools for an AI](agent-api/studio-tools.md)); each call a tool makes passes the same checks. |
| Everything else | Runs as the owner's call: edits, builds, renders, checks and play, with each handler's own refusals and confirmations. |

The scope, the journal's author and the socket are named `chat` on the wire.
The socket is the fence for the program Studio starts. It is not a fence
against a process that finds the ordinary socket: that is the owner's API.

## One answer

A tool of Studio can ask for one answer of a given shape, with no conversation
(`assistant/once.rs`, `App::once`). [Join](whole-levels.md#join) does.

| | |
|---|---|
| Runs | the same program with the same sign-in as a conversation. The program holds the sign-in; Studio reads and keeps none of it |
| Given | the question, its pictures, and a JSON Schema: `--json-schema` for Claude, `outputSchema` for Codex, `format` for Ollama |
| Not given | tools, servers, skills, folders, or a place in the conversations |
| Checked | by the tool that asked. One that does not pass is asked for once more, with why |
| Ends | with the answer, at Stop, or after 10 minutes |

Ollama is given no picture.

## The API

| Method | Who | Does |
|---|---|---|
| `assistant.list {all?}` | anyone | the conversations of what is open, or all |
| `assistant.read {conversation?, last?}` | anyone | what was said in one, with when each step began and ended, what waits, its questions and what it cost |
| `ai.usage` | anyone | how much of each connected agent's plan is used ([Usage](#usage)) |
| `shell.panel {panel:"assistant", conversation?}` | the window | opens a loaded conversation without sending a message. Use `connections:true` for Connections |
| `assistant.send {text, conversation?}` | the owner | sends a message |
| `assistant.stop {conversation?}` | the owner | ends the answer |
| `assistant.answer {conversation?, ask, answer?, picked?}` | the owner | answers a question |
| `assistant.ask {conversation, tool, input, id?}` | the program | asks the owner, and is held until they answer |

## Limits

- The browser build has no assistant: a page cannot start the programs that
  answer, and a key has no safe place in one (`crates/apps/studio/src/web/gated.rs`).
- API keys need the macOS Keychain or Windows Credential Manager.
- Skills and servers are not in the browser build either.
- A link to a repository takes `git`. One that asks for a sign-in is not
  fetched: add its folder instead.
- A server that has a sign-in page of its own (OAuth) cannot be added by its
  link. A key in a header can.
- On Linux the sign-in has to be typed in a terminal: ick opens none there.
- A conversation is on the machine it was had on.

## Related

- [Studio agent](studio-agent.md): the scoped agent listener and grants, for sessions narrower than the assistant's.
- [Component kit](component-kit.md#what-a-conversation-is-made-of)
- [Editor agent API](agent-api/agent-api.md)
