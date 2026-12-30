# Short films

Status: Partly built. Posing by hand, moods for a typed line, acting a movement out and larger textures are left out, and the pages have not been seen in a window.

Code: `crates/apps/studio/src/ui/screens/film/` (`ShortFilm`), `src/app/film.rs` (`Act`, `Bench`), `src/app/film_render.rs`, `src/api/film.rs`. Tests: `src/app/film/tests.rs`, `src/headless/walks/film.rs`.
Switch: none.

A person picks where, who and what happens, and has a short video a few minutes later. The pages sit between [film-desk](../../tools/film-desk/film-desk.md), which turns a press into one step of the film's history, and `film-view`, which draws it. One rule holds everywhere: a picture is asked for as a film, a time in seconds and a size in pixels, so the stage, the pictures of the shots and the video are the same film.

## How it works

```text
press, key, film.do ─> Edit ─> App::film_edit ─> film_desk::Desk
                   └─> Act  ─> App::film_act  ─> play, save, record, make the video
film, seconds, size ─> film_desk::moment ─> film-view ─> the page
                                                     └─> the video's thread ─> MP4
```

| Page | Middle | Left | Right |
|---|---|---|---|
| New short film | The film the picks make, moving | | Where, Who, What happens |
| Stage | The stage, the shot or both | In the film, Props, People | What the picked person does |
| Talk | The shot, or his face | Sounds, In the film | What the picked line says, its takes, the face |
| Cameras | The shot | Shots | The shot, and the whole film |
| Make the video | The frame drawn last | Videos | How it is made |

The first three parts of an open film have the timeline at the foot. `Context::ShortFilm` and `Context::ShortFilmCameras` hold the keys.

### What it lists

`app::film::found` reads the levels of the open disc on a worker, one at a time, and lists each person, prop and sound once, from the first level that has it. The lists get longer while it reads.

A person is a body and one of its looks, the variants its model (`hlmt`) names: Johnson is the marine's body with another head, and an elite's rank is the elite's body in other colours. A level keeps only the variants it uses, so they are gathered from all of them, and each look's row names a level that has it. [film-desk](../../tools/film-desk/film-desk.md#who-somebody-is) says which variants are one row, what a row is called and how it is written (`bipd:path#variant`).

| Where | How the looks are shown |
|---|---|
| People, on the stage | A picture of each body, and below them `More of Elite` and the like, which open the others |
| Add someone, on a new film | A row for each body, with an arrow when it has more looks |
| A search in either | Every look that has the words in its name, its body's or the game's own name for it |

A film kept without a variant has the body's usual look. Whoever is picked is drawn in his look everywhere, by [film-view](../film-view/film-view.md). The small pictures of People and Who show his head and his armour, and not the colours of a rank.

A new film begins with Johnson and a grunt. When every level is read and one of them is in none, somebody else stands in and the status bar says who.

### Lines

| Way | What it takes |
|---|---|
| Type it | A voice taught on this Mac ([announcer.md](announcer.md) covers voices). A voice that sends words away is not offered |
| Record it | `ByHand`, which only a press in the window gives. The recording is a take, kept in the film's file |
| From the game | A sound of the disc, by its path |

### The video

`App::film_render` takes a copy of the film, waits until its sounds are read, and hands a `Drawer` to `film_render::Exports`. The film can be changed meanwhile. A thing of the disc that cannot be drawn stops the video and says which. What a body has no part for does not (`Picture::without`): a helmet has no jaw to talk with, and an arm that is too short points at what it reaches for.

## In the browser

The pages and what they do are the same files (`app/film.rs`, `ui/screens/film/`). What differs is behind them:

| Part | In the browser |
|---|---|
| Who and what there is | The open level's, read when the page is first in front (`found.rs`). Somebody from another level is taken from the open one by the same name |
| A level behind the film | The open level alone, as the World page draws it and read by its reads (`scene_page.rs`). It has no water there. A film that stands in another level says to open that one |
| The looks of a body | Those the open level has |
| Small pictures of people and props | An icon stands for each |
| A line | A sound of the game. No voice runs (`voice_page.rs`), and the microphone stays off |
| The video | The browser's encoder writes it, and the tab has it until it closes ([a film's video](../studio-web/web-editor.md#a-films-video)) |
| A film's file | Among [the files the page keeps](../studio-web/web-editor.md#what-is-kept) |

## Interfaces

- A film is `studio/short-films/<name>.film` in the data folder, and its videos are in `studio/short-films/videos`. `files.rs` writes a whole file beside the old one and then swaps them.
- `film.state`, `film.do` and `film.render` are the agent's way in ([agent API](agent-api/agent-api-methods-assets.md)).
- A film that plays and a video that is made go on whichever page is in front, and in `h2studio --serve` between calls (`App::pages_tick`).

## Rules and limits

- A film keeps names, numbers and the person's own recordings. Nothing of the disc is written.
- A call never turns the microphone on.
- A film that is not saved is not put away for another.

## Not verified

- The pages on a screen, against the drawings.
- The walk from a new film to a saved video, on a disc.
- Anything of it in a browser.
- A flight with a controller, and a recording from a real microphone.

## Related

- [What a press does to a short film](../../tools/film-desk/film-desk.md)
- [Proof walks](proof-walks.md)
- [Component kit](component-kit.md#choices)
