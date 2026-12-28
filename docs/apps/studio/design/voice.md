# Voice

Status: Built, over an invented model in its tests. The announcer speaks
through Fish Audio. No voice that runs on this Mac can say a new line yet, and
the screen says so. One voice of the game: its lines, new ones for it, and
what it needs before it can say them.
Code: `crates/apps/studio/src/ui/screens/voice/` (`Voice`), `crates/apps/studio/src/voice/maker.rs` (`Maker`), `crates/apps/studio/src/app/new_line.rs` (`Draft`, `new_line_keep`), `crates/apps/studio/src/app/{voice_takes,voice_made,voice_lines,voice_setup,voice_cast}.rs`, `crates/apps/studio/src/api/{voice_screen,voice_newline}.rs`.
Tests: `crates/apps/studio/src/ui/screens/voice/tests.rs`, `crates/apps/studio/src/api/voice_screen/tests.rs`, `crates/apps/studio/src/api/voice_newline/tests.rs`.
Switch: none.

```text
 [Lines | Set up | Teach]  New line  Lines from a file  Say them all | play stop            [Search her lines] [which]
+------------------+-----------------------------------------------------+ +-----------------------+
| Search           | She says                 | What is happening        | |      (her face)       |
| On this level  4 | +----------------------+ | +----------------------+ | | This line             |
|   Cortana     38 | | Hold on, Chief.      | | | The hangar doors ... | | |  Name      l01_0070.. |
|   Johnson     12 | +----------------------+ | +----------------------+ | |  In place of  None    |
| On other levels  | [Say it] [Write me some]  Sounds like  Takes  Speed | |  Kind   Mission talk  |
|   The Arbiter    | +-Take 1---2.1 s-+ +-Take 2---2.3 s-+ +-Take 3-----+ | |  Shown as words  [x]  |
| Yours            | | .:|||||:..:||: | | .:||||:..:|||: | | Being said | | |  Lips   From the words|
|   Lake guide     | | Keep  Again  o | | Keep  Again  o | | ======     | | | Said by               |
|                  | +----------------+ +----------------+ +------------+ | |  Voice      Cortana   |
|                  | Line          Sound     Length  Words    Words from | |  Loudness   Matched.. |
|                  | l01_0010_cor  .:|||:..  4.0 s   Wake up  Subtitle   | |  Made by    This Mac  |
+------------------+-----------------------------------------------------+ +-----------------------+
 Space plays a take, Return keeps it.           38 lines on this level, 31 with words   Everything stays on this Mac
```

It opens from a voice in the Library, from **Go to**, and from a sound that
is speech with **Make a new line**, which starts a line beside that sound.

## Hands on it

| Gesture | Does |
|---|---|
| Click a voice | Shows it, with its own line that was open |
| Click a line | Picks it: Space plays it, and what is known of it is at the right |
| Click a line's icon | Plays it |
| Double click a line | Plays a real one. One that was made or typed is the new line again |
| Right click a line | Say the new line like this, put the new line in its place, open the sound, copy its words, remove it |
| Click a column's head | Sorts by it, then the other way, then as they come |
| Click a take | Picks it for Space, Return, A and C |
| Drop a sound on **Sounds like** or **In place of** | Takes it |

## Who makes a take

Everything that says a line or learns a voice is behind one trait, `Maker`:
how a voice stands with it, say a line once, learn a voice.

| Maker | Says | Leaves this Mac |
|---|---|---|
| Fish Audio | The announcer, with the user's own key | The words that are typed, and nothing else |
| This Mac | Every other voice | Nothing |

Neither stands in for the other. When the one a voice belongs to cannot
speak, **Say it** is off with the reason, and Set up says what can be done
about it. A made line says who made it.

## The voices

The voices with lines on the level that is open, with how many; the others;
and the user's own. The search finds a voice by its name, and from two letters
on the lines that have the words. **Only this level's** leaves the others out.

**Add a voice** makes one of the user's own from lines no voice here has. It
is told how its lines end, or which folder they are in, under
[This voice](#this-voice). Taking it off the list leaves its files.

## The new line

| Field | Is |
|---|---|
| She says | The line, up to 500 characters |
| What is happening, for the Chat to write from | Where they are and what just went on. Only the assistant reads it |
| Sounds like | A real line of the voice whose way of saying it is copied. With none, each take follows another line |
| Takes | How many ways it is said, 1 to 6. Three to start with |
| Speed | Half to double. With no line to copy, each take goes a little about it |

**Write me some** asks the assistant for four lines that fit what is happening.
They come up under the buttons, and a click takes one. The assistant is told the
voice's name, what is happening and the sound's name, and none of the game's
words.

**Lines from a file** starts a line for each one of a text file, or of a table
of `text,sound`. **Say them all** makes takes of all that wait.

## The takes

Takes are said one after another, away from the window. The same words again
make new takes, and those before stay in the list. A take that fails says why
on its tile and the rest go on. Stop ends the one that is being said and those
that wait.

| On a take | Does |
|---|---|
| Play | Plays it |
| Keep | Puts it in the package |
| Again | Says the same words another way, in its place |
| Hear it beside a real line | Plays the line it copies, or else the voice's first, and then the take |

## The lines

What waits to be said, then what the voice made with the newest first, then
its real lines on the level that is open. The first forty show, and
**Show all** the rest. The filter lists only the real ones, the made ones,
those to say, or those not written down yet.

Every take that was said is on the list, kept or not, and is there the next
time Studio is opened. Removing one deletes its sound from this Mac; the copy
in a package stays. The game's own lines cannot be removed.

A real line's words are from its subtitle or from this Mac listening to it.
A sound that is said in more ways than one has no subtitle of its own.

## This line

| Field | Is |
|---|---|
| Name | What the sound is called, in the folder of the line it was started from. A whole path is taken as it is |
| In place of | A sound of the game this one is heard instead of |
| Kind | Its sound class: how far it carries, and what goes quiet for it |
| Shown as words | Its words are on the screen while a script of the map plays it |
| Subtitle | When it is not just the words that are said |
| Lips | From the words it says, from how loud it is, or shut ([lips.md](../lips.md#a-line-without-a-mouth)) |
| Voice | Another voice takes the line over. Takes already made stay in the list of the voice that said them |
| Loudness | Set by itself, to the middle of the voice's own lines, or for the announcer to the game's |
| Played by | The events of the level that play it, each with its level. **See** goes to the event |

While a line of the list is picked, what is known of that one is here instead.

## This voice

Beside Set up: its name, how the names of its lines end, folders its lines are
in besides, the language it is listened to in, and what this Mac keeps of it,
with **Show in Finder**. Emptying a field puts the game's own back.

## Set up

| Step | Done when |
|---|---|
| Find her lines | This level, or every level, was read. Radio lines and shouts are left out |
| Write down what she says | Every line has words, from its subtitle or by listening. The first time it fetches what this Mac listens with |
| Teach the voice | It learnt from its lines. It needs ten minutes with words, and says how many there are |
| Say something new | Its maker can speak |

The steps share a column. Each step’s actions sit beside its description
when there is room.


The step that runs shows how far it is, about how long is left and, while it
listens, the line it is on. The status bar says the same from any part of the
page. One step runs at a time on this Mac, whichever
voice it is for. A step that cannot be done says why and keeps its button,
off. The announcer has the last step only: Fish Audio has its own voice for
it.

## Saves

| Into | Is |
|---|---|
| The package: a sound | The take, with its kind, its lip movement and whether it is heard in place of another |
| The package: `dialogue/new-lines.json` | For each kept line: its words, its subtitle, whose voice it is and `made`, who made it |
| `<data root>/voices/<voice>/made.json`, `lines/` | Every take that was said. Not in a package until it is kept |
| `<data root>/voices/<voice>/voice.json` | What is set about the voice |
| `<data root>/voices/<voice>/dataset/`, `model/` | What was read of the game and what was learnt. Never sent, never in a package |

With no package chosen, Keep goes to Unsorted. Keeping a take again under the
same name puts it over the one before.

## States

| State | Shows |
|---|---|
| No voice is picked | "Pick a voice" |
| The voice cannot speak | The reason, with **Set up**, under the new line |
| Nothing is typed | **Say it** is off, and says so |
| A take waits, is said or failed | On its tile |
| No level is open | The made lines, and "No level is open" where there are none |
| Nothing has the words looked for | "No line here has that", with **Show all lines** |
| A made list does not read | The file and the reason. It is not written over |

## Keyboard

| Key | Does |
|---|---|
| ⌘Return | Says the line, also while it is typed |
| Space | Plays the take, or the line that is picked, and stops it |
| Return | Keeps the take. On a line, does what a double click does |
| Left, Right | The take before, the take after |
| Up, Down | The line above, the line below |
| A | Says the take again |
| C | Plays a real line and then the take |
| N | Starts another line |
| 1, 2, 3 | Lines, Set up, [Teach](voice-teach.md) |
| Delete | Removes the picked line, once it was asked |
| Escape | Stops the takes that are being said, else what plays |
| ⌘F | Searches the lines |

## Calls

| On the screen | Call |
|---|---|
| The voices, the steps of one | `voice.state` |
| The steps' buttons | `voice.read`, `voice.listen`; Teach opens [its own pane](voice-teach.md) |
| Stop | `voice.stop` |
| The list | `voice.lines`, `voice.line.play`, `voice.made.open`, `voice.made.remove` |
| The new line, This line | `voice.newline.{start,set,write,pick,batch,discard}` |
| Say it, Say them all | `voice.newline.generate`, `voice.newline.say_all` |
| The takes | `voice.newline.play`, `voice.newline.keep`, `voice.compare` |
| This voice, Add a voice | `voice.cast.set`, `voice.cast.add`, `voice.cast.remove` |
| What is shown | `voice.view` |

[The calls](../agent-api/agent-api-media.md#the-voice-screen).

## Not here

- A voice of this Mac's own. One plugs in as a `Maker`; until then every
  voice but the announcer says that nothing here can speak for it.
- Words for the lines people say in a fight. The game picks those with no
  script ([Words on the screen](../voice-cloning.md#words-on-the-screen)).
- How a line sounds over a radio. **Over a radio** in [Sound](sound.md) does
  it to a kept line.
- Correcting the words that were written down.
- These are calls alone: rows said as a batch (`voice.say_batch`,
  `voice.batch.*`), an announcer clip for the medals (`voice.commit`), what
  the disc holds for voices (`voice.inventory`), another model, and learning
  from less than ten minutes.
