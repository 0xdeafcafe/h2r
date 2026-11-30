// The intro movie's rules (docs/apps/h2-web/web-intro.md):
// what the TV shows while the game comes up, when the movie can be skipped
// and when the game's picture takes the glass. Pure, so
// test/introState.test.ts covers it without a browser; Home.tsx feeds it
// events and intro.ts plays the movie.
//
// When play starts the movie is opened at once and races INTRO.firstFrame:
// its first frame in time and the TV plays it, the setup screen never
// showing first; too late, or failed, and the TV shows the setup screen as
// it would without a movie, and the movie never comes in after.

export const INTRO = {
  /** Seconds from play's start the movie's first frame has to show the movie instead of the setup screen. */
  firstFrame: 1.5,
  /** Frames decoded ahead of the one on the glass. */
  ahead: 6,
  /** Seconds the movie's sound is scheduled ahead of the audio clock when it starts. */
  lead: 0.1,
} as const;

/**
 * Where the movie is:
 * - `racing`: opening, its first frame not in yet; the TV is dark.
 * - `playing`: on the TV.
 * - `over`: it played and ended, was skipped, or failed part way.
 * - `none`: it never played: lost the race, failed to open, no intro on the
 *   disc, or reduced motion.
 */
export type Movie = "racing" | "playing" | "over" | "none";

export interface IntroState {
  movie: Movie;
  /** The game's first frame has arrived: loading is at 100%. */
  ready: boolean;
}

/** `frame`: the movie's first frame is in. `late`: INTRO.firstFrame has
 * passed. `failed`: the movie could not open or decode. `ended`: its last
 * frame has shown. `skip`: the visitor asked to skip. `ready`: the game's
 * first frame has arrived. */
export type IntroEvent = "frame" | "late" | "failed" | "ended" | "skip" | "ready";

/** The state as play starts: racing when there is a movie to try. */
export const introStart = (wanted: boolean): IntroState => ({ movie: wanted ? "racing" : "none", ready: false });

/** No movie: what the page is before play, and after Back. */
export const NO_INTRO: IntroState = { movie: "none", ready: false };

export function introStep(s: IntroState, e: IntroEvent): IntroState {
  switch (e) {
    case "ready":
      return s.ready ? s : { ...s, ready: true };
    case "frame":
      return s.movie === "racing" ? { ...s, movie: "playing" } : s;
    case "late":
      return s.movie === "racing" ? { ...s, movie: "none" } : s;
    case "failed":
      return s.movie === "racing" ? { ...s, movie: "none" } : s.movie === "playing" ? { ...s, movie: "over" } : s;
    case "ended":
      return s.movie === "playing" ? { ...s, movie: "over" } : s;
    case "skip":
      return canSkip(s) ? { ...s, movie: "over" } : s;
  }
}

/** What the TV shows: dark while the race runs, the movie, or the setup screen. */
export function tvShows(s: IntroState): "dark" | "movie" | "setup" {
  return s.movie === "racing" ? "dark" : s.movie === "playing" ? "movie" : "setup";
}

/** The movie is on the TV or may yet be: the page's keys skip it, not the menu's. */
export const introHolds = (s: IntroState) => s.movie === "racing" || s.movie === "playing";

/** Only once loading is at 100% (the game's first frame is in) can the movie be skipped. */
export const canSkip = (s: IntroState) => s.movie === "playing" && s.ready;

/** The game's picture takes the glass (Home.tsx `arrive`): it is ready and no movie is on or about to be. */
export const introDone = (s: IntroState) => s.ready && (s.movie === "over" || s.movie === "none");

/** The movie's player is no longer wanted: stop it and close the file. */
export const introStopped = (s: IntroState) => s.movie === "over" || s.movie === "none";
