// The intro movie's player (docs/apps/h2-web/web-intro.md):
// the disc's own Bink file, decoded a frame at a time in the page's worker
// (crates/apps/h2-web/src/movie.rs) and played on the room's TV, its sound
// from the set. Home.tsx starts it as the game boots and stops it when the
// rules (introState.ts) say the movie is over.
//
// The worker decodes INTRO.ahead frames ahead of the glass; each frame's
// buffers are transferred, not copied. The picture follows the sound's
// clock when there is sound to follow, the page's otherwise; a frame
// decoded late shows late and the ones it held up are dropped to catch up.

import { movieClose, movieNext, movieOpen, type MovieSource } from "./disc";
import type { PcmStream } from "./crtAudio";
import type { Room } from "./room";
import { INTRO } from "./introState";

export interface IntroPlayer {
  /** Stop at once: the picture leaves the tube, the sound stops, the file closes. */
  stop(): void;
}

export interface IntroEvents {
  /** The first frame is on the glass. */
  first(): void;
  /** The last frame has had its time. */
  ended(): void;
  /** The movie would not open or decode. */
  failed(why: string): void;
}

export function playIntro(room: Room, src: MovieSource, on: IntroEvents): IntroPlayer {
  let stopped = false, raf = 0;
  const film = room.film();
  let sound: PcmStream | null = null;
  const queue: { pixels: Uint8Array; index: number }[] = [];
  let width = 0, height = 0, fps = 30, channels = 0, rate = 0, inflight = 0, decoded = 0, done = false, started = 0;

  const stop = () => {
    if (stopped) return;
    stopped = true;
    cancelAnimationFrame(raf);
    sound?.stop();
    film.end();
    queue.length = 0;
    void movieClose().catch(() => {});
  };
  const fail = (e: unknown) => {
    if (stopped) return;
    stop();
    on.failed((e as Error).message ?? String(e));
  };

  /** Seconds into the movie: the sound's clock, or the page's without sound. */
  const clock = () => (sound ? sound.time() : (performance.now() - started) / 1000);

  /** Keep INTRO.ahead frames decoded or on their way. */
  const pull = () => {
    while (!stopped && !done && inflight + queue.length < INTRO.ahead) {
      inflight++;
      movieNext().then((f) => {
        inflight--;
        if (stopped) return;
        if (!f) { done = true; return; }
        const index = decoded++;
        const pixels = new Uint8Array(f.pixels);
        if (index === 0) {
          // The first frame: on the glass now, and the clocks start with it.
          film.frame(pixels, width, height);
          started = performance.now();
          if (channels) sound = room.sound.stream(channels, rate, INTRO.lead);
          on.first();
          raf = requestAnimationFrame(tick);
        } else {
          queue.push({ pixels, index });
        }
        if (f.audio) sound?.push(new Int16Array(f.audio));
        pull();
      }, fail);
    }
  };

  const tick = () => {
    if (stopped) return;
    raf = requestAnimationFrame(tick);
    const t = clock();
    const due = Math.floor(t * fps);
    let pic: (typeof queue)[number] | undefined;
    while (queue.length && queue[0]!.index <= due) pic = queue.shift();
    if (pic) film.frame(pic.pixels, width, height);
    pull();
    if (done && !queue.length && !inflight && t >= decoded / fps) {
      stop();
      on.ended();
    }
  };

  movieOpen(src).then((info) => {
    if (stopped) return;
    if (!info.width || !info.height || !info.frames) throw new Error("the movie has no picture");
    width = info.width;
    height = info.height;
    fps = info.fps_num / info.fps_den;
    channels = info.channels;
    rate = info.sample_rate;
    pull();
  }).catch(fail);

  return { stop };
}
