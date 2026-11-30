// The intro movie's rules (docs/apps/h2-web/web-intro.md):
// what the TV shows while the game comes up, when the movie can be skipped
// and when the game's picture takes the glass. Pure, so
// test/introState.test.ts covers it without a browser; Home.tsx feeds it
// events and intro.ts plays the movie.
//
// While the disc is read and the game's code is fetched and lifted, the TV
// shows the setup screen and its progress. Once the code is done and the
// game boots (LiftedGame's `boot` stage) the movie is opened and races
// INTRO.firstFrame: its first frame in time and the TV plays it; too late,
// or failed, and the setup screen stays, and the movie never comes in after.

export const INTRO = {
  /** Seconds from the game's boot the movie's first frame has to show the movie instead of the setup screen. */
  firstFrame: 1.5,
  /** Frames decoded ahead of the one on the glass. */
  ahead: 6,
  /** Seconds the movie's sound is scheduled ahead of the audio clock when it starts. */
  lead: 0.1,
} as const;

/**
 * Where the movie is:
 * - `waiting`: the game's code is not done yet; the setup screen shows its progress.
 * - `racing`: the game boots and the movie is opening, its first frame not
 *   in yet; the setup screen stays.
 * - `playing`: on the TV.
 * - `over`: it played and ended, was skipped, or failed part way.
 * - `none`: it never played: lost the race, failed to open, no intro on the
 *   disc, or reduced motion.
 */
export type Movie = "waiting" | "racing" | "playing" | "over" | "none";

export interface IntroState {
  movie: Movie;
  /** The game's first frame has arrived: loading is at 100%. */
  ready: boolean;
}

/** `boot`: the game's code is done and it boots: the race starts.
 * `frame`: the movie's first frame is in. `late`: INTRO.firstFrame has
 * passed. `failed`: the movie could not open or decode (or, waiting, could not start). `ended`: its last
 * frame has shown. `skip`: the visitor asked to skip. `ready`: the game's
 * first frame has arrived. */
export type IntroEvent = "boot" | "frame" | "late" | "failed" | "ended" | "skip" | "ready";

/** The state as play starts: waiting for the boot when there is a movie to try. */
export const introStart = (wanted: boolean): IntroState => ({ movie: wanted ? "waiting" : "none", ready: false });

/** No movie: what the page is before play, and after Back. */
export const NO_INTRO: IntroState = { movie: "none", ready: false };

export function introStep(s: IntroState, e: IntroEvent): IntroState {
  switch (e) {
    case "boot":
      return s.movie === "waiting" ? { ...s, movie: "racing" } : s;
    case "ready":
      // A picture with no boot seen: the game is up, and no movie starts over it.
      if (s.movie === "waiting") return { movie: "none", ready: true };
      return s.ready ? s : { ...s, ready: true };
    case "frame":
      return s.movie === "racing" ? { ...s, movie: "playing" } : s;
    case "late":
      return s.movie === "racing" ? { ...s, movie: "none" } : s;
    case "failed":
      return s.movie === "racing" || s.movie === "waiting" ? { ...s, movie: "none" } : s.movie === "playing" ? { ...s, movie: "over" } : s;
    case "ended":
      return s.movie === "playing" ? { ...s, movie: "over" } : s;
    case "skip":
      return canSkip(s) ? { ...s, movie: "over" } : s;
  }
}

/** What the TV shows: the movie once its first frame is in, the setup screen otherwise. */
export function tvShows(s: IntroState): "movie" | "setup" {
  return s.movie === "playing" ? "movie" : "setup";
}

/** The movie is on the TV or may yet be: the page's keys skip it, not the menu's. */
export const introHolds = (s: IntroState) => s.movie === "racing" || s.movie === "playing";

/** Only once loading is at 100% (the game's first frame is in) can the movie be skipped. */
export const canSkip = (s: IntroState) => s.movie === "playing" && s.ready;

/** The game's picture takes the glass (Home.tsx `arrive`): it is ready and no movie is on or about to be. */
export const introDone = (s: IntroState) => s.ready && (s.movie === "over" || s.movie === "none");

/** The movie's player is no longer wanted: stop it and close the file. */
export const introStopped = (s: IntroState) => s.movie === "over" || s.movie === "none";
