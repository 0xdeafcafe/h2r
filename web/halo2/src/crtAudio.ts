// The room's sound, all of it made here with Web Audio (no samples): the
// TV's mains hum and line whine with a little hiss, the thump and rising
// whine when the set comes on, the tray's motor, the dashboard's move and
// select cues, and the beige PC on the desk: its fans, its disk's spindle
// and now and then the disk seeking. The console's own sound is the one
// exception, as recorded files (SOUND.mix). A browser plays nothing before
// the visitor's first key or click, so `wake` is called from one. See
// docs/runtime/web-room.md, "Sound".

import { siteUrl } from "./siteBlobs";

export const SOUND = {
  /** Overall level, 0 to 1. */
  level: 0.5,
  /** Mains hum: the fundamental, then each harmonic's share of it. */
  mains: 60,
  hum: [0.05, 0.035, 0.012],
  /** NTSC's horizontal scan, the whine a CRT sings at. */
  line: 15734,
  whine: 0.004,
  hiss: 0.006,
  /** Seconds for the hum to rise with the picture. */
  rise: 1.2,
  /** The PC across the room, as room tone under the set's hum. It runs whether the set is on or off. */
  pc: {
    /** The case fan's wind: low-passed noise, its level and the filter's hertz. */
    wind: 0.11,
    windHz: 420,
    /** Its blades' tone: hertz, the fundamental's level and the second harmonic's, and the hertz it wanders by over `wanderPeriod` seconds. */
    blade: 52,
    bladeLevel: [0.011, 0.005],
    wander: 1.6,
    wanderPeriod: 7.3,
    /** The power supply's smaller fan: band-passed noise. */
    psu: 0.011,
    psuHz: 2600,
    /** The disk's spindle: a 5,400 rpm drive's whine, two tones a few hertz apart so it beats. */
    spindle: 5400,
    spindleBeat: 2.7,
    spindleLevel: 0.0009,
    /** The disk seeking: seconds between bouts (least, most), clicks in a bout (least, most), a click's level. */
    seekEvery: [10, 40],
    clicks: [3, 9],
    click: 0.016,
  },
  /** The console's own sound, as the owner's recorded files (its boot
   * animation's audio with it): the dashboard's three ambience beds, played
   * mixed once the console has booted, and the drive's buzz under them. The
   * mix rises from `rest` toward `focus` the nearer the eye and the pointer
   * are to the console. */
  mix: {
    /** Where the files live, under the site's base. */
    dir: "room/sound",
    /** Each file and its level, set against the files' measured loudness
     * (mean dBFS: -31, -19, -22, -17) so the three beds land about equal and
     * the buzz sits under them. */
    files: [["bussy", 1.8], ["dash-1", 0.9], ["dash-2", 1.3], ["dash-3", 0.75]] as const,
    /** The mix's level once the console is on, at rest and leaned in over the console: an ambience under the room, never over it. */
    rest: 0.12,
    focus: 0.3,
    /** Seconds for the mix to come up when the console comes on, and to follow the eye. */
    rise: 2.5,
    lean: 0.45,
  },
  /** Seconds for a source's place between the speakers to follow the camera. */
  pan: 0.12,
  key: "h2r-room-sound",
} as const;

/** Where each of the room's sources sits between the speakers, -1 left to 1 right. */
export interface Panning { tv: number; xbox: number; pc: number }

export type Cue = "move" | "select" | "back";

export interface RoomSound {
  /** Start the audio clock; call from a key or pointer event. */
  wake(): void;
  /** The set's level, 0 off to 1 on, as the picture warms. */
  tv(level: number): void;
  /** The set has just been switched on. */
  thump(): void;
  /** The tray runs out or in. */
  tray(out: boolean): void;
  cue(kind: Cue): void;
  /** The console has finished booting, or been switched off: its recorded
   * sound (SOUND.mix) runs or stops. Called before the first gesture, it
   * waits for one, like everything else. */
  xbox(on: boolean): void;
  /** Where the sources sit between the speakers as the camera sees them,
   * and how near the eye and pointer are to the console (0 away, 1 on it):
   * its sound rises with that. */
  listen(pan: Panning, near: number): void;
  /** A file the set itself is playing (the boot animation, its picture on
   * the tube): its sound comes from the set and follows the room's mute.
   * Silent until the first gesture. */
  play(el: HTMLMediaElement): void;
  readonly muted: boolean;
  mute(on: boolean): void;
  dispose(): void;
}

function stored(): boolean {
  try { return localStorage.getItem(SOUND.key) === "off"; } catch { return false; }
}

export function createRoomSound(): RoomSound {
  let ctx: AudioContext | undefined;
  let master: GainNode | undefined, bed: GainNode | undefined, noise: AudioBuffer | undefined;
  let muted = stored(), level = 0;
  // The three places sound comes from, each panned to where the camera sees it.
  let tvPan: StereoPannerNode | undefined, xboxPan: StereoPannerNode | undefined, pcPan: StereoPannerNode | undefined;
  const sources: AudioScheduledSourceNode[] = [];
  let seekTimer: ReturnType<typeof setTimeout> | undefined;
  // The console's recorded sound: the beds, mixed through one gain, and the boot animation's own audio.
  let mixGain: GainNode | undefined;
  const beds: HTMLAudioElement[] = [];
  let xboxOn = false, near = 0, mixAt = 0;
  let carried: HTMLMediaElement | undefined, carriedWired = false;

  function build(): boolean {
    if (ctx) return true;
    const Ctor = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctor) return false;
    ctx = new Ctor();
    master = ctx.createGain();
    master.gain.value = muted ? 0 : SOUND.level;
    master.connect(ctx.destination);
    const panner = () => { const n = ctx!.createStereoPanner(); n.connect(master!); return n; };
    tvPan = panner();
    xboxPan = panner();
    pcPan = panner();
    bed = ctx.createGain();
    bed.gain.value = 0;
    bed.connect(tvPan);
    const start = (node: AudioScheduledSourceNode) => { node.start(); sources.push(node); };
    SOUND.hum.forEach((share, i) => {
      const osc = ctx!.createOscillator(), gain = ctx!.createGain();
      osc.type = i === 1 ? "triangle" : "sine";
      osc.frequency.value = SOUND.mains * (i + 1);
      gain.gain.value = share;
      osc.connect(gain).connect(bed!);
      start(osc);
    });
    const whine = ctx.createOscillator(), whineGain = ctx.createGain();
    whine.frequency.value = SOUND.line;
    whineGain.gain.value = SOUND.whine;
    whine.connect(whineGain).connect(bed);
    start(whine);
    // Two seconds of white noise, looped, for the hiss and the mechanical sounds.
    noise = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate);
    const data = noise.getChannelData(0);
    for (let i = 0; i < data.length; i++) data[i] = Math.random() * 2 - 1;
    const hiss = ctx.createBufferSource(), band = ctx.createBiquadFilter(), hissGain = ctx.createGain();
    hiss.buffer = noise;
    hiss.loop = true;
    band.type = "bandpass";
    band.frequency.value = 6500;
    band.Q.value = 0.6;
    hissGain.gain.value = SOUND.hiss;
    hiss.connect(band).connect(hissGain).connect(bed);
    start(hiss);

    // The PC: from across the room, whether the set is on or not.
    const P = SOUND.pc;
    const filtered = (type: BiquadFilterType, hz: number, q: number, level: number, rate: number) => {
      const src = ctx!.createBufferSource(), filter = ctx!.createBiquadFilter(), gain = ctx!.createGain();
      src.buffer = noise!;
      src.loop = true;
      src.playbackRate.value = rate; // unequal rates, so the loops do not line up with the hiss
      filter.type = type;
      filter.frequency.value = hz;
      filter.Q.value = q;
      gain.gain.value = level;
      src.connect(filter).connect(gain).connect(pcPan!);
      start(src);
    };
    filtered("lowpass", P.windHz, 0.4, P.wind, 0.83);
    filtered("bandpass", P.psuHz, 0.7, P.psu, 1.13);
    const wander = ctx.createOscillator(), wanderDepth = ctx.createGain();
    wander.frequency.value = 1 / P.wanderPeriod;
    wanderDepth.gain.value = P.wander;
    wander.connect(wanderDepth);
    start(wander);
    P.bladeLevel.forEach((share, i) => {
      const osc = ctx!.createOscillator(), gain = ctx!.createGain();
      osc.frequency.value = P.blade * (i + 1);
      wanderDepth.connect(osc.frequency);
      gain.gain.value = share;
      osc.connect(gain).connect(pcPan!);
      start(osc);
    });
    for (const hz of [P.spindle, P.spindle + P.spindleBeat]) {
      const osc = ctx.createOscillator(), gain = ctx.createGain();
      osc.frequency.value = hz;
      gain.gain.value = P.spindleLevel;
      osc.connect(gain).connect(pcPan);
      start(osc);
    }

    // The console's beds: looped files, each through its level, all through
    // one gain that `xbox` and `listen` move, from the console: it hums
    // whether the set is on or off.
    const M = SOUND.mix;
    mixGain = ctx.createGain();
    mixGain.gain.value = 0;
    mixGain.connect(xboxPan);
    for (const [name, level] of M.files) {
      const el = document.createElement("audio");
      el.loop = true;
      el.preload = "auto";
      void siteUrl(`${M.dir}/${name}.mp3`).then((url) => {
        el.src = url;
        if (xboxOn) void el.play().catch(() => {});
      }).catch(() => {});
      const gain = ctx.createGain();
      gain.gain.value = level;
      ctx.createMediaElementSource(el).connect(gain).connect(mixGain);
      beds.push(el);
    }
    carry();
    applyMix();
    seekLater();
    return true;
  }

  /** The boot animation's sound, from the set, once the graph can carry it. */
  function carry() {
    if (!ctx || !tvPan || !carried || carriedWired) return;
    carriedWired = true;
    ctx.createMediaElementSource(carried).connect(tvPan);
    carried.muted = false; // until now, unmuting it could only bypass the room's mute
  }

  /** The beds' level: off, or from rest toward focus with how near the eye is; rising slowly when the console comes on. */
  function applyMix() {
    if (!mixGain || !ctx) return;
    const M = SOUND.mix;
    const want = !xboxOn ? 0 : M.rest + (M.focus - M.rest) * near;
    const turn = (mixAt === 0) !== (want === 0);
    mixAt = want;
    mixGain.gain.setTargetAtTime(want, ctx.currentTime, (turn ? SOUND.mix.rise : SOUND.mix.lean) / 3);
  }

  /** Start or stop the beds where they are, once their files are in. */
  function run() {
    for (const el of beds) {
      if (!el.src) continue;
      if (xboxOn) void el.play().catch(() => {});
      else el.pause();
    }
  }

  /** The disk seeks at uneven intervals, a short run of clicks each time. */
  function seekLater() {
    const [least, most] = SOUND.pc.seekEvery;
    seekTimer = setTimeout(() => {
      if (!ctx) return;
      if (ready()) seek();
      seekLater();
    }, (least + Math.random() * (most - least)) * 1000);
  }

  function seek() {
    const P = SOUND.pc;
    const count = P.clicks[0] + Math.floor(Math.random() * (P.clicks[1] - P.clicks[0] + 1));
    let at = ctx!.currentTime;
    for (let i = 0; i < count; i++) {
      burst(at, "bandpass", 1500 + Math.random() * 1400, P.click * (0.5 + Math.random() * 0.5), 0.001, 0.012 + Math.random() * 0.01, pcPan);
      at += 0.025 + Math.random() * 0.07;
    }
  }

  /** A burst of filtered noise shaped by an attack and a decay, from `to` (the set by default). */
  function burst(at: number, type: BiquadFilterType, hz: number, peak: number, attack: number, decay: number, to: AudioNode = tvPan!) {
    const src = ctx!.createBufferSource(), filter = ctx!.createBiquadFilter(), gain = ctx!.createGain();
    src.buffer = noise!;
    src.loop = true;
    filter.type = type;
    filter.frequency.value = hz;
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(peak, at + attack);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + attack + decay);
    src.connect(filter).connect(gain).connect(to);
    src.start(at);
    src.stop(at + attack + decay + 0.05);
  }

  /** A pitched note that slides from one frequency to another, from `out` (the set by default). */
  function tone(at: number, type: OscillatorType, from: number, to: number, peak: number, length: number, out: AudioNode = tvPan!) {
    const osc = ctx!.createOscillator(), gain = ctx!.createGain();
    osc.type = type;
    osc.frequency.setValueAtTime(from, at);
    osc.frequency.exponentialRampToValueAtTime(to, at + length);
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(peak, at + 0.012);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + length);
    osc.connect(gain).connect(out);
    osc.start(at);
    osc.stop(at + length + 0.05);
  }

  const ready = () => !!ctx && ctx.state === "running" && !muted;

  return {
    get muted() { return muted; },
    wake() {
      if (!build()) return;
      if (ctx!.state === "suspended") void ctx!.resume().catch(() => {});
      carry();
    },
    tv(next) {
      level = next;
      if (!ctx) return;
      bed!.gain.setTargetAtTime(level, ctx.currentTime, SOUND.rise / 4);
    },
    thump() {
      if (!ready()) return;
      const t = ctx!.currentTime;
      burst(t, "lowpass", 140, 0.5, 0.004, 0.22);          // the relay and the tube's charge
      tone(t + 0.02, "sawtooth", SOUND.mains * 2, SOUND.mains * 2, 0.07, 0.9); // the degauss coil's buzz
      tone(t + 0.05, "sine", 9000, SOUND.line, 0.006, 0.7);  // the whine finding its pitch
    },
    tray(out) {
      if (!ready()) return;
      const t = ctx!.currentTime;
      burst(t, "bandpass", 1900, 0.05, 0.08, 0.75, xboxPan);  // the motor and its gears
      tone(t, "sawtooth", out ? 170 : 210, out ? 210 : 170, 0.018, 0.8, xboxPan);
      burst(t + 0.82, "lowpass", 320, 0.22, 0.003, 0.09, xboxPan); // the stop
    },
    cue(kind) {
      if (!ready() || level < 0.5) return;
      const t = ctx!.currentTime;
      if (kind === "move") tone(t, "sine", 880, 660, 0.03, 0.09);
      else if (kind === "select") { tone(t, "sine", 520, 1040, 0.04, 0.16); burst(t, "highpass", 5000, 0.012, 0.004, 0.12); }
      else tone(t, "sine", 620, 310, 0.035, 0.14);
    },
    xbox(on) {
      xboxOn = on;
      run();
      applyMix();
    },
    listen(pan, nearness) {
      if (!ctx) return;
      const t = ctx.currentTime, k = SOUND.pan / 3;
      tvPan!.pan.setTargetAtTime(pan.tv, t, k);
      xboxPan!.pan.setTargetAtTime(pan.xbox, t, k);
      pcPan!.pan.setTargetAtTime(pan.pc, t, k);
      const next = Math.min(1, Math.max(0, nearness));
      if (Math.abs(next - near) < 0.01) return;
      near = next;
      applyMix();
    },
    play(el) {
      carried = el;
      carriedWired = false;
      carry();
    },
    mute(on) {
      muted = on;
      try { localStorage.setItem(SOUND.key, on ? "off" : "on"); } catch { /* Storage unavailable. */ }
      if (ctx) master!.gain.setTargetAtTime(on ? 0 : SOUND.level, ctx.currentTime, 0.05);
    },
    dispose() {
      clearTimeout(seekTimer);
      for (const el of [...beds, ...(carried ? [carried] : [])]) {
        el.pause();
        el.removeAttribute("src");
        el.load();
      }
      beds.length = 0;
      carried = undefined;
      for (const s of sources) { try { s.stop(); } catch { /* Not started. */ } }
      void ctx?.close().catch(() => {});
      ctx = undefined;
    },
  };
}
