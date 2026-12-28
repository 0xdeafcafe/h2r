# What a press does to a short film

Status: Built.

`crates/tools/film-desk` turns a press on the short film pages, a key or an agent's call into one step of the film's history. It knows nothing of the window, the disc or files. The film and its sums over time are `short-film`'s, and a picture of it is `film-stage`'s.

```text
press, key, film.do ─> Edit ─> Desk::edit ─> short_film::Command ─> History
                                  │
                                  └─> Err: why not, in plain words
film, seconds, size ─> moment::moment ─> film_stage::Moment ─> film-view
```

| Part | What it holds |
|---|---|
| `Desk` | The open film with its history, which of the four parts is in front, the playhead, what is picked and whether the film is saved |
| `Edit` | Every change there is. `do` is its name in a call (`Edit::NAMES`). Times are seconds from the start of the film, places world units, angles degrees |
| `laid` | The shots one after another, each until the next |
| `moment` | The stage at a time, for the page, the pictures of the shots and the video alike |
| `fly` | A camera moved by hand: round what it looks at, nearer to it, along the floor, or in front of a face |
| `who` | Who somebody is: a body and one of its looks, how that is written, and what a list calls it |

## Who somebody is

Most of the game's people are one body in many looks, the variants of its model. A film keeps both, as `Person::model` and `Person::variant`. Where one name has to do (a call, a drag, the picks of a new film, the voices picked) it is `who::written`:

| Written | Is |
|---|---|
| `bipd:objects/characters/marine/marine` | The body as the game has it when nothing says another look |
| `bipd:objects/characters/marine/marine#johnson` | The body in that variant |

`who::looks` makes the rows of a list from a body's variants:

| Rule | So |
|---|---|
| Two variants that make the same picture are one row | `johnson` and `johnson_combat` are Johnson |
| The end of a name that says how he talks is left out (`_scl`, `_dop`) | `zealot_scl` and `zealot_dog` are Elite, zealot |
| A variant that is somebody by name is called that, and not a kind of his body | Johnson, Tartarus |
| Looks that only a face tells apart are numbered | Marine, Marine 2, Marine 3 |
| A body with one look has its own name | Lord hood |

## Drags

Edits with one `run` number, one name and one thing are a drag. Each takes the place of the one before it, so an edit carries where a thing is and not how far it went. A drag is one step of Undo.

## Shots and words

A shot lasts until the next one. `ShotEnds` moves the cut that ends it, and the last one's is the end of the film. `MoveShot` puts a shot between the two whose middles it is let go between, and every shot keeps its length. While `cuts_on_words` is on a cut within `CATCH` of a word lands on it.

## Walks

A walk's speed is worked out again whenever the person, the mark or its bar moves, so he is on the mark when the bar ends (`acting::pace`). A walk that is cut by another ends where he is then.
