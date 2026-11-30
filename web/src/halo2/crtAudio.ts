// The room's sound, all of it made here with Web Audio (no samples): the
// TV's mains hum and line whine with a little hiss, the thump and rising
// whine when the set comes on, the tray's motor, the dashboard's move and
// select cues, and the beige PC on the desk: its fans, its disk's spindle
// and now and then the disk seeking. The console's own sound is the one
// exception, as recorded files (SOUND.mix). A browser plays nothing before
// the visitor's first key or click, so `wake` is called from one. See
// docs/apps/h2-web/web-room.md, "Sound".

import { siteUrl } from "./siteBlobs";

export const SOUND = {
  /** Overall level, 0 to 1 (by ear: 0.5 was loud on the owner's speakers). */
  level: 0.35,
  /** Mains hum: the fundamental, then each harmonic's share of it. */
  mains: 60,
  hum: [0.03, 0.02, 0.007],
  /** NTSC's horizontal scan, the whine a CRT sings at. */
  line: 15734,
  whine: 0.004,
  hiss: 0.006,
  /** Seconds for the hum to rise with the picture. */
  rise: 1.2,
  /** The PC across the room, as room tone under the set's hum. It runs whether the set is on or off. */
  /** The PC's monitor coming on (`pcWarm`): the coil's thump, its buzz at
   * `hum` hertz for `buzzFor` seconds, and the flyback's whine and how long it lasts. */
  pcWarm: { thump: 0.14, hum: 60, buzz: 0.035, buzzFor: 0.9, whine: 15625, whineLevel: 0.004, whineFor: 6 },
  /** The PC's disk spinning up (`pcSpin`): the motor's hertz from rest to
   * speed, its tone's and octave's levels, the platters' rush, and the
   * seconds it fades into the spindle's own hum after; and the seconds the
   * PC's fan takes to run up when it is switched on (`pcPower`). */
  pcSpin: { from: 8, to: 120, motor: [0.03, 0.012], rush: 0.02, settle: 1.2, fanUp: 2 },
  /** The floppy drive (`pcFloppy`): head steps, the seconds between them,
   * each step's click and buzz, and the motor's hertz and level. */
  pcFloppy: { steps: 8, step: 0.055, click: 0.06, buzz: 140, buzzLevel: 0.02, motor: 300, motorLevel: 0.008 },
  /** The CD drive (`pcDisc`): the sled's knock, the spin's hertz from and
   * to, its seconds up and down, its level and the disc's air. */
  pcDisc: { knock: 0.08, from: 180, to: 1900, up: 0.45, down: 0.5, level: 0.012, rush: 0.015 },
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
   * animation's audio with it): the dashboard's three ambience beds, one at
   * a time and each fading into the next (`cycle`), once the console has
   * booted, and the drive's buzz under them. The mix rises from `rest`
   * toward `focus` the nearer the eye and the pointer are to the console. */
  mix: {
    /** Where the files live, under the site's base. */
    dir: "room/sound",
    /** Each file and its level, set against the files' measured loudness
     * (mean dBFS: -31, -19, -22, -17) so the three beds land about equal and
     * the buzz sits under them. */
    files: [["bussy", 1.8], ["dash-1", 0.9], ["dash-2", 1.3], ["dash-3", 0.75]] as const,
    /** The mix's level once the console is on, at rest and leaned in over the console: an ambience under the room, never over it. */
    rest: 0.025,
    focus: 0.065,
    /** The beds take turns: seconds each holds alone, and seconds the next fades in as it fades out. */
    cycle: { hold: 50, fade: 12 },
    /** Seconds for the mix to come up when the console comes on, and to follow the eye. */
    rise: 2.5,
    lean: 0.45,
  },
  /** Each source is heard from its place in the room (a PannerNode, equal
   * power between the speakers) by an ear at the camera: louder the nearer
   * it is (inverse distance, full within `near` metres, falling by `rolloff`)
   * and more to one side the further it sits off the camera's line. Seconds
   * for the ear to follow the camera. */
  space: { near: 1.4, rolloff: 1, follow: 0.12 },
  /** The room drifts off when nobody is there, as Halo's menu music falls
   * away when left alone, so a visitor who dozes off on the sofa is not woken:
   * after `after` seconds with no key, pointer, wheel or pad, the whole room
   * fades to silence over `over` seconds, and the first touch brings it back
   * over `back` seconds. A film on the set keeps it awake. By ear, not data. */
  drowse: { after: 180, over: 900, back: 2.5 },
  key: "h2r-room-sound",
} as const;

export type Place = readonly [x: number, y: number, z: number];

/** Where the ear is and which way it faces, and where each of the room's
 * sources is, in the room's frame (metres; roomLayout.json). */
export interface Hearing {
  ear: Place;
  /** The camera's forward and up, unit length. */
  forward: Place;
  up: Place;
  tv: Place;
  xbox: Place;
  pc: Place;
}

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
  /** The PC's speaker: the self-test's one short beep. */
  pcBeep(): void;
  /** The PC's disk: one short run of seeks. */
  pcSeek(): void;
  /** The PC switched on or off: its fan, power supply, disk and idle seeks
   * run only while it is on. */
  pcPower(on: boolean): void;
  /** The PC's power switch: a hard plastic click. */
  pcSwitch(): void;
  /** The floppy drive looked for: its head stepping out and back, and its motor. */
  pcFloppy(): void;
  /** The CD drive looked for: its sled's knock and the disc spinning up and down. */
  pcDisc(): void;
  /** The PC's monitor coming on: the degaussing coil's thump and buzz, then
   * the tube's high whine as it warms. */
  pcWarm(): void;
  /** The PC's disk spinning up from rest over `seconds`: the motor's rising
   * whine and the platters' rush, settling into the spindle's hum. */
  pcSpin(seconds: number): void;
  /** The console has finished booting, or been switched off: its recorded
   * sound (SOUND.mix) runs or stops. Called before the first gesture, it
   * waits for one, like everything else. */
  xbox(on: boolean): void;
  /** Where the ear (the camera) and the sources are, and how near the eye
   * and pointer are to the console (0 away, 1 on it): its sound rises with
   * that. */
  listen(hearing: Hearing, near: number): void;
  /** A file the set itself is playing (the boot animation, its picture on
   * the tube): its sound comes from the set and follows the room's mute.
   * Silent until the first gesture. */
  play(el: HTMLMediaElement): void;
  /** Decoded sound the set is playing (the intro movie, intro.ts): chunks
   * of interleaved i16 samples, each scheduled straight after the one
   * before, from the set, under the room's mute and hush. Null before the
   * audio clock runs (no gesture yet) or where there is no Web Audio. */
  stream(channels: number, rate: number, lead: number): PcmStream | null;
  readonly muted: boolean;
  mute(on: boolean): void;
  /** The game has the speakers: the whole room fades out (and back in when
   * it is gone), without touching the visitor's mute. */
  hush(on: boolean): void;
  dispose(): void;
}

/** A run of decoded sound from the set (RoomSound `stream`). */
export interface PcmStream {
  /** Queue the next chunk: interleaved i16 samples. */
  push(samples: Int16Array): void;
  /** Seconds of the stream heard so far, on the audio clock (0 before it starts). */
  time(): number;
  /** Stop at once and drop what is queued. */
  stop(): void;
}

/** The room's share of its level after `idle` seconds alone: 1, then easing
 * to 0 over SOUND.drowse's `over` (a half cosine, so it slips away unheard). */
export function drowse(idle: number): number {
  const { after, over } = SOUND.drowse;
  const t = (idle - after) / over;
  if (t <= 0) return 1;
  if (t >= 1) return 0;
  return (1 + Math.cos(Math.PI * t)) / 2;
}

/** A pad being used: a button down or a stick pushed past half. */
function padStirs(): boolean {
  const pads = typeof navigator !== "undefined" && navigator.getGamepads ? navigator.getGamepads() : [];
  for (const p of pads) {
    if (!p) continue;
    if (p.buttons.some((b) => b.pressed) || p.axes.some((a) => Math.abs(a) > 0.5)) return true;
  }
  return false;
}

function stored(): boolean {
  try { return localStorage.getItem(SOUND.key) === "off"; } catch { return false; }
}

export function createRoomSound(): RoomSound {
  let ctx: AudioContext | undefined;
  let master: GainNode | undefined, bed: GainNode | undefined, noise: AudioBuffer | undefined;
  let muted = stored(), hushed = false, level = 0;
  // The three places sound comes from, each heard from where it is in the room.
  let tvPan: PannerNode | undefined, xboxPan: PannerNode | undefined, pcPan: PannerNode | undefined;
  let pcHum: GainNode | undefined, pcOn = false;
  const sources: AudioScheduledSourceNode[] = [];
  let seekTimer: ReturnType<typeof setTimeout> | undefined, hushTimer: ReturnType<typeof setTimeout> | undefined;
  // The console's recorded sound: the beds, mixed through one gain, and the boot animation's own audio.
  let mixGain: GainNode | undefined;
  const beds: HTMLAudioElement[] = [];
  const bedGains: GainNode[] = [];
  let xboxOn = false, near = 0, mixAt = 0, turn = Math.floor(Math.random() * 3);
  let cycleTimer: ReturnType<typeof setTimeout> | undefined;
  // A hidden tab fades the room out: two tabs never both play it.
  let away = typeof document !== "undefined" && document.hidden;
  let carried: HTMLMediaElement | undefined, carriedWired = false;
  // When someone last touched anything, and the room's share of its level for that (`drowse`).
  let stirredAt = performance.now(), drowsy = 1;

  function build(): boolean {
    if (ctx) return true;
    const Ctor = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctor) return false;
    ctx = new Ctor();
    master = ctx.createGain();
    master.gain.value = muted || hushed ? 0 : SOUND.level * drowsy;
    master.connect(ctx.destination);
    const panner = () => {
      const n = ctx!.createPanner();
      n.panningModel = "equalpower";
      n.distanceModel = "inverse";
      n.refDistance = SOUND.space.near;
      n.rolloffFactor = SOUND.space.rolloff;
      n.connect(master!);
      return n;
    };
    tvPan = panner();
    xboxPan = panner();
    pcPan = panner();
    // The PC's running sound (its fan, PSU and spindle) goes through one gain, off until it is switched on.
    pcHum = ctx.createGain();
    pcHum.gain.value = pcOn ? 1 : 0;
    pcHum.connect(pcPan);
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

    // The PC: from across the room, once it is switched on (`pcPower`).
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
      src.connect(filter).connect(gain).connect(pcHum!);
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
      osc.connect(gain).connect(pcHum!);
      start(osc);
    });
    for (const hz of [P.spindle, P.spindle + P.spindleBeat]) {
      const osc = ctx.createOscillator(), gain = ctx.createGain();
      osc.frequency.value = hz;
      gain.gain.value = P.spindleLevel;
      osc.connect(gain).connect(pcHum!);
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
      // The buzz (the first file) always; the beds only on their turn.
      gain.gain.value = beds.length === 0 || beds.length === 1 + turn ? level : 0;
      ctx.createMediaElementSource(el).connect(gain).connect(mixGain);
      beds.push(el);
      bedGains.push(gain);
    }
    cycleLater();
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
    // Playing muted before the first gesture, it carries on where it is.
    if (carried.paused && !carried.ended) void carried.play().catch(() => {});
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

  /** After a bed's hold, it fades out as the next fades in. */
  function cycleLater() {
    const C = SOUND.mix.cycle, n = SOUND.mix.files.length - 1;
    cycleTimer = setTimeout(() => {
      if (!ctx) return;
      const from = bedGains[1 + turn], next = (turn + 1) % n, to = bedGains[1 + next];
      const now = ctx.currentTime;
      for (const [g, want] of [[from, 0], [to, SOUND.mix.files[1 + next]![1]]] as const) {
        if (!g) continue;
        g.gain.cancelScheduledValues(now);
        g.gain.setValueAtTime(g.gain.value, now);
        g.gain.linearRampToValueAtTime(want, now + C.fade);
      }
      turn = next;
      cycleLater();
    }, (C.hold + C.fade) * 1000);
  }

  /** Start or stop the beds where they are, once their files are in. */
  function run() {
    for (const el of beds) {
      if (!el.src) continue;
      if (xboxOn && !hushed) void el.play().catch(() => {});
      else el.pause();
    }
  }

  /** The disk seeks at uneven intervals, a short run of clicks each time. */
  function seekLater() {
    const [least, most] = SOUND.pc.seekEvery;
    seekTimer = setTimeout(() => {
      if (!ctx) return;
      if (ready() && pcOn) seek();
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

  const ready = () => !!ctx && ctx.state === "running" && !muted && !hushed;
  /** The master's level for the mute and the hush, over `time` seconds. */
  const loud = (time: number) => { if (ctx) master!.gain.setTargetAtTime(muted || hushed || away ? 0 : SOUND.level * drowsy, ctx.currentTime, time / 3); };
  const visible = () => { away = document.hidden; loud(away ? 0.8 : 1.5); };
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", visible);

  // Drifting off (SOUND.drowse): any touch wakes the room; every two
  // seconds the level follows how long it has been left alone.
  const stir = () => {
    stirredAt = performance.now();
    if (drowsy < 1) { drowsy = 1; loud(SOUND.drowse.back); }
  };
  const STIRS = ["keydown", "pointerdown", "pointermove", "wheel", "touchstart"] as const;
  if (typeof window !== "undefined") for (const k of STIRS) window.addEventListener(k, stir, { passive: true });
  const drowseTimer = setInterval(() => {
    if (padStirs() || (carried && !carried.paused && !carried.ended)) stir();
    const next = drowse((performance.now() - stirredAt) / 1000);
    if (Math.abs(next - drowsy) < 0.002) return;
    drowsy = next;
    loud(2);
  }, 2000);

  return {
    get muted() { return muted; },
    wake() {
      if (!build()) return;
      if (ctx!.state === "suspended" && !hushed) void ctx!.resume().catch(() => {});
      carry();
      run(); // the console may have come on before the page could make sound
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
    pcBeep() {
      if (!ready()) return;
      const t = ctx!.currentTime;
      // A square wave at about 1 kHz from a little speaker: a fifth of a second, hard on and off.
      const osc = ctx!.createOscillator(), gain = ctx!.createGain();
      osc.type = "square";
      osc.frequency.value = 1000;
      gain.gain.setValueAtTime(0, t);
      gain.gain.linearRampToValueAtTime(0.05, t + 0.004);
      gain.gain.setValueAtTime(0.05, t + 0.2);
      gain.gain.linearRampToValueAtTime(0, t + 0.205);
      osc.connect(gain).connect(pcPan!);
      osc.start(t);
      osc.stop(t + 0.25);
    },
    pcSeek() {
      if (ready()) seek();
    },
    pcPower(on) {
      pcOn = on;
      // The fan and the disk run up over a couple of seconds, and run down a little faster.
      if (ctx && pcHum) pcHum.gain.setTargetAtTime(on ? 1 : 0, ctx.currentTime, on ? SOUND.pcSpin.fanUp / 3 : 0.3);
    },
    pcSwitch() {
      if (!ready()) return;
      const t = ctx!.currentTime;
      burst(t, "highpass", 2500, 0.09, 0.001, 0.02, pcPan);
      burst(t + 0.07, "bandpass", 1400, 0.05, 0.001, 0.03, pcPan);
    },
    pcFloppy() {
      if (!ready()) return;
      const t = ctx!.currentTime, F = SOUND.pcFloppy;
      // The head: a buzzing step each `step` seconds, out and then back.
      for (let i = 0; i < F.steps; i++) {
        const at = t + 0.05 + i * F.step;
        burst(at, "bandpass", i < F.steps / 2 ? 900 : 760, F.click, 0.001, 0.025, pcPan);
        tone(at, "square", F.buzz, F.buzz, F.buzzLevel, 0.03, pcPan);
      }
      // The motor under it.
      const end = t + 0.1 + F.steps * F.step;
      const motor = ctx!.createOscillator(), gain = ctx!.createGain();
      motor.type = "sawtooth";
      motor.frequency.value = F.motor;
      gain.gain.setValueAtTime(0, t);
      gain.gain.linearRampToValueAtTime(F.motorLevel, t + 0.08);
      gain.gain.setValueAtTime(F.motorLevel, end);
      gain.gain.linearRampToValueAtTime(0, end + 0.15);
      motor.connect(gain).connect(pcPan!);
      motor.start(t);
      motor.stop(end + 0.2);
    },
    pcDisc() {
      if (!ready()) return;
      const t = ctx!.currentTime, D = SOUND.pcDisc;
      burst(t, "lowpass", 600, D.knock, 0.002, 0.06, pcPan);
      const spin = ctx!.createOscillator(), gain = ctx!.createGain();
      spin.frequency.setValueAtTime(D.from, t + 0.05);
      spin.frequency.exponentialRampToValueAtTime(D.to, t + D.up);
      spin.frequency.exponentialRampToValueAtTime(D.from * 2, t + D.up + D.down);
      gain.gain.setValueAtTime(0, t + 0.05);
      gain.gain.linearRampToValueAtTime(D.level, t + D.up);
      gain.gain.exponentialRampToValueAtTime(0.0001, t + D.up + D.down);
      spin.connect(gain).connect(pcPan!);
      spin.start(t);
      spin.stop(t + D.up + D.down + 0.05);
      burst(t + 0.1, "bandpass", 3000, D.rush, 0.3, D.up + D.down - 0.3, pcPan); // the disc's air
    },
    pcWarm() {
      if (!ready()) return;
      const t = ctx!.currentTime, W = SOUND.pcWarm;
      burst(t, "lowpass", 180, W.thump, 0.004, 0.25, pcPan); // the relay and the coil's kick
      // The coil's buzz: mains hum and its harmonics, dying away.
      const buzz = ctx!.createOscillator(), shape = ctx!.createBiquadFilter(), gain = ctx!.createGain();
      buzz.type = "sawtooth";
      buzz.frequency.value = W.hum;
      shape.type = "lowpass";
      shape.frequency.value = 900;
      gain.gain.setValueAtTime(0, t);
      gain.gain.linearRampToValueAtTime(W.buzz, t + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, t + W.buzzFor);
      buzz.connect(shape).connect(gain).connect(pcPan!);
      buzz.start(t);
      buzz.stop(t + W.buzzFor + 0.05);
      // The flyback's whine, rising in as the tube warms, then settling low.
      const whine = ctx!.createOscillator(), wg = ctx!.createGain();
      whine.frequency.setValueAtTime(W.whine * 0.97, t);
      whine.frequency.linearRampToValueAtTime(W.whine, t + 1.2);
      wg.gain.setValueAtTime(0, t + 0.1);
      wg.gain.linearRampToValueAtTime(W.whineLevel, t + 0.9);
      wg.gain.linearRampToValueAtTime(W.whineLevel * 0.3, t + 3);
      wg.gain.linearRampToValueAtTime(0, t + W.whineFor);
      whine.connect(wg).connect(pcPan!);
      whine.start(t);
      whine.stop(t + W.whineFor + 0.05);
    },
    pcSpin(seconds) {
      if (!ready()) return;
      const t = ctx!.currentTime, S = SOUND.pcSpin, end = t + seconds;
      // The motor: its tone and an octave, rising from a crawl to full speed.
      [1, 2].forEach((harmonic, i) => {
        const osc = ctx!.createOscillator(), gain = ctx!.createGain();
        osc.type = i ? "sine" : "triangle";
        osc.frequency.setValueAtTime(S.from * harmonic, t);
        osc.frequency.exponentialRampToValueAtTime(S.to * harmonic, end);
        gain.gain.setValueAtTime(0, t);
        gain.gain.linearRampToValueAtTime(S.motor[i]!, t + 0.4);
        gain.gain.setValueAtTime(S.motor[i]!, end);
        gain.gain.exponentialRampToValueAtTime(0.0001, end + S.settle);
        osc.connect(gain).connect(pcPan!);
        osc.start(t);
        osc.stop(end + S.settle + 0.05);
      });
      // The platters' air, brightening as they speed up.
      const src = ctx!.createBufferSource(), band = ctx!.createBiquadFilter(), gain = ctx!.createGain();
      src.buffer = noise!;
      src.loop = true;
      band.type = "bandpass";
      band.Q.value = 1.2;
      band.frequency.setValueAtTime(300, t);
      band.frequency.exponentialRampToValueAtTime(2400, end);
      gain.gain.setValueAtTime(0, t);
      gain.gain.linearRampToValueAtTime(S.rush, end);
      gain.gain.exponentialRampToValueAtTime(0.0001, end + S.settle);
      src.connect(band).connect(gain).connect(pcPan!);
      src.start(t);
      src.stop(end + S.settle + 0.05);
      // The heads unparking at speed.
      burst(end - 0.05, "bandpass", 1800, SOUND.pc.click * 1.4, 0.001, 0.03, pcPan);
    },
    xbox(on) {
      xboxOn = on;
      run();
      applyMix();
    },
    listen(h, nearness) {
      if (!ctx) return;
      const t = ctx.currentTime, k = SOUND.space.follow / 3;
      const to = (params: readonly AudioParam[], at: Place) => params.forEach((p, i) => p.setTargetAtTime(at[i]!, t, k));
      const ear = ctx.listener;
      to([ear.positionX, ear.positionY, ear.positionZ], h.ear);
      to([ear.forwardX, ear.forwardY, ear.forwardZ], h.forward);
      to([ear.upX, ear.upY, ear.upZ], h.up);
      for (const [node, at] of [[tvPan!, h.tv], [xboxPan!, h.xbox], [pcPan!, h.pc]] as const) {
        to([node.positionX, node.positionY, node.positionZ], at);
      }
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
    stream(channels, rate, lead) {
      if (!ctx || !tvPan || ctx.state !== "running" || channels < 1 || rate < 1) return null;
      const c = ctx, out = tvPan;
      const start = c.currentTime + lead;
      let next = start, stopped = false;
      const playing = new Set<AudioBufferSourceNode>();
      return {
        push(samples) {
          const frames = Math.floor(samples.length / channels);
          if (stopped || frames === 0) return;
          const buf = c.createBuffer(channels, frames, rate);
          for (let ch = 0; ch < channels; ch++) {
            const plane = buf.getChannelData(ch);
            for (let i = 0; i < frames; i++) plane[i] = samples[i * channels + ch]! / 32768;
          }
          const src = c.createBufferSource();
          src.buffer = buf;
          src.connect(out);
          // A chunk that comes late plays at once; the ones after follow it.
          next = Math.max(next, c.currentTime);
          src.start(next);
          next += frames / rate;
          stirredAt = performance.now(); // a film on the set keeps the room awake
          playing.add(src);
          src.onended = () => playing.delete(src);
        },
        time: () => Math.max(0, c.currentTime - start),
        stop() {
          stopped = true;
          for (const s of playing) { try { s.stop(); } catch { /* Not started. */ } s.disconnect(); }
          playing.clear();
        },
      };
    },
    mute(on) {
      muted = on;
      try { localStorage.setItem(SOUND.key, on ? "off" : "on"); } catch { /* Storage unavailable. */ }
      loud(0.15);
    },
    hush(on) {
      if (on === hushed) return;
      hushed = on;
      clearTimeout(hushTimer);
      if (!ctx) return;
      // Faded out, the room's graph and its files rest so the game has the
      // machine; they pick up where they were when it comes back.
      if (on) { loud(1.2); hushTimer = setTimeout(() => { if (hushed) { run(); void ctx?.suspend().catch(() => {}); } }, 1500); }
      else { void ctx.resume().catch(() => {}); run(); loud(1.2); }
    },
    dispose() {
      clearTimeout(seekTimer);
      clearTimeout(hushTimer);
      clearTimeout(cycleTimer);
      clearInterval(drowseTimer);
      if (typeof window !== "undefined") for (const k of STIRS) window.removeEventListener(k, stir);
      if (typeof document !== "undefined") document.removeEventListener("visibilitychange", visible);
      bedGains.length = 0;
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
