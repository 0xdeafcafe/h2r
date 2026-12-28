# Short films

Status: Partly built. Posing by hand, moods for a typed line, acting a movement out and larger textures are left out, and the pages have not been seen in a window.

Code: `crates/apps/studio/src/ui/screens/film/` (`ShortFilm`), `src/app/film.rs` (`Act`, `Bench`), `src/api/film.rs`. Tests: `src/app/film/tests.rs`, `src/headless/walks/film.rs`.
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

### Lines

| Way | What it takes |
|---|---|
| Type it | A voice taught on this Mac ([announcer.md](announcer.md) covers voices). A voice that sends words away is not offered |
| Record it | `ByHand`, which only a press in the window gives. The recording is a take, kept in the film's file |
| From the game | A sound of the disc, by its path |

### The video

`App::film_render` takes a copy of the film, waits until its sounds are read, and hands a `Drawer` to `film_render::Exports`. The film can be changed meanwhile. A thing of the disc that cannot be drawn stops the video and says which.

## Interfaces

- A film is `studio/short-films/<name>.film` in the data folder, and its videos are in `studio/short-films/videos`. `files.rs` writes a whole file beside the old one and then swaps them.
- `film.state`, `film.do` and `film.render` are the agent's way in ([agent API](agent-api/agent-api-methods-assets.md)).

## Rules and limits

- A film keeps names, numbers and the person's own recordings. Nothing of the disc is written.
- A call never turns the microphone on.
- A film that is not saved is not put away for another.
- The browser has no short films: the page is gated there.

## Not verified

- The pages on a screen, against the drawings.
- The walk from a new film to a saved video, on a disc.
- A flight with a controller, and a recording from a real microphone.

## Related

- [What a press does to a short film](../../tools/film-desk/film-desk.md)
- [Proof walks](proof-walks.md)
- [Component kit](component-kit.md#choices)
