// The room's sound, all of it made here with Web Audio (no samples): the
// TV's mains hum and line whine with a little hiss, the thump and rising
// whine when the set comes on, the tray's motor, and the dashboard's move
// and select cues. A browser plays nothing before the visitor's first key or
// click, so `wake` is called from one. See docs/runtime/web-room.md, "Sound".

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
  key: "h2r-room-sound",
} as const;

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
  readonly muted: boolean;
  mute(on: boolean): void;
  /** The tab is hidden, or back. */
  pause(on: boolean): void;
  dispose(): void;
}

function stored(): boolean {
  try { return localStorage.getItem(SOUND.key) === "off"; } catch { return false; }
}

export function createRoomSound(): RoomSound {
  let ctx: AudioContext | undefined;
  let master: GainNode | undefined, bed: GainNode | undefined, noise: AudioBuffer | undefined;
  let muted = stored(), level = 0, paused = false;
  const sources: AudioScheduledSourceNode[] = [];

  function build(): boolean {
    if (ctx) return true;
    const Ctor = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctor) return false;
    ctx = new Ctor();
    master = ctx.createGain();
    master.gain.value = muted ? 0 : SOUND.level;
    master.connect(ctx.destination);
    bed = ctx.createGain();
    bed.gain.value = 0;
    bed.connect(master);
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
    return true;
  }

  /** A burst of filtered noise shaped by an attack and a decay. */
  function burst(at: number, type: BiquadFilterType, hz: number, peak: number, attack: number, decay: number) {
    const src = ctx!.createBufferSource(), filter = ctx!.createBiquadFilter(), gain = ctx!.createGain();
    src.buffer = noise!;
    src.loop = true;
    filter.type = type;
    filter.frequency.value = hz;
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(peak, at + attack);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + attack + decay);
    src.connect(filter).connect(gain).connect(master!);
    src.start(at);
    src.stop(at + attack + decay + 0.05);
  }

  /** A pitched note that slides from one frequency to another. */
  function tone(at: number, type: OscillatorType, from: number, to: number, peak: number, length: number) {
    const osc = ctx!.createOscillator(), gain = ctx!.createGain();
    osc.type = type;
    osc.frequency.setValueAtTime(from, at);
    osc.frequency.exponentialRampToValueAtTime(to, at + length);
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(peak, at + 0.012);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + length);
    osc.connect(gain).connect(master!);
    osc.start(at);
    osc.stop(at + length + 0.05);
  }

  const ready = () => !!ctx && ctx.state === "running" && !muted;

  return {
    get muted() { return muted; },
    wake() {
      if (!build() || paused) return;
      if (ctx!.state === "suspended") void ctx!.resume().catch(() => {});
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
      burst(t, "bandpass", 1900, 0.05, 0.08, 0.75);          // the motor and its gears
      tone(t, "sawtooth", out ? 170 : 210, out ? 210 : 170, 0.018, 0.8);
      burst(t + 0.82, "lowpass", 320, 0.22, 0.003, 0.09);    // the stop
    },
    cue(kind) {
      if (!ready() || level < 0.5) return;
      const t = ctx!.currentTime;
      if (kind === "move") tone(t, "sine", 880, 660, 0.03, 0.09);
      else if (kind === "select") { tone(t, "sine", 520, 1040, 0.04, 0.16); burst(t, "highpass", 5000, 0.012, 0.004, 0.12); }
      else tone(t, "sine", 620, 310, 0.035, 0.14);
    },
    mute(on) {
      muted = on;
      try { localStorage.setItem(SOUND.key, on ? "off" : "on"); } catch { /* Storage unavailable. */ }
      if (ctx) master!.gain.setTargetAtTime(on ? 0 : SOUND.level, ctx.currentTime, 0.05);
    },
    pause(on) {
      paused = on;
      if (!ctx) return;
      if (on) void ctx.suspend().catch(() => {});
      else void ctx.resume().catch(() => {});
    },
    dispose() {
      for (const s of sources) { try { s.stop(); } catch { /* Not started. */ } }
      void ctx?.close().catch(() => {});
      ctx = undefined;
    },
  };
}
