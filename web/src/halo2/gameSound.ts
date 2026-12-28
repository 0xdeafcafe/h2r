// The game's sound on the page (docs/apps/web-runtime/web-runtime.md, "In the
// page"): the worker takes the runtime's samples (`h2rt_audio_take`, stereo at
// 48 kHz) after each frame and sends them straight to an AudioWorklet over a
// port of their own, so the page's main thread never carries them.

/** The runtime's rate (crates/apps/web-runtime/src/services.rs, `AUDIO_RATE`). */
export const SOUND_RATE = 48_000;

/** The worklet: samples wait in a queue and are played in order. A queue that
 * grew past a fifth of a second lost its place (the tab slept): it goes back
 * to a twentieth, so sound stays with the picture. */
const PLAYER = `
class GameSound extends AudioWorkletProcessor {
  constructor() {
    super();
    this.blocks = []; this.at = 0; this.waiting = 0; this.ended = false;
    this.port.onmessage = (e) => {
      if (e.data === "end") { this.ended = true; return; }
      e.data.onmessage = (m) => {
        this.blocks.push(m.data); this.waiting += m.data.length;
        if (this.waiting > ${SOUND_RATE * 2 / 5}) while (this.waiting > ${SOUND_RATE / 10} && this.blocks.length > 1) {
          this.waiting -= this.blocks.shift().length - this.at; this.at = 0;
        }
      };
    };
  }
  process(_in, [out]) {
    const [left, right = left] = out;
    for (let i = 0; i < left.length && this.blocks.length; i++) {
      const b = this.blocks[0];
      left[i] = b[this.at]; right[i] = b[this.at + 1];
      this.at += 2; this.waiting -= 2;
      if (this.at >= b.length) { this.blocks.shift(); this.at = 0; }
    }
    return !this.ended;
  }
}
registerProcessor("game-sound", GameSound);
`;

/** The game's sound, playing: `port` goes to the worker. */
export interface GameSound {
  port: MessagePort;
  /** The person let the page make sound: a browser keeps it silent until a press. */
  resume(): void;
  close(): void;
}

/** Start the player. Throws where the browser has no AudioWorklet. */
export async function gameSound(): Promise<GameSound> {
  const audio = new AudioContext({ sampleRate: SOUND_RATE, latencyHint: "interactive" });
  const url = URL.createObjectURL(new Blob([PLAYER], { type: "text/javascript" }));
  try {
    await audio.audioWorklet.addModule(url);
  } catch (e) {
    void audio.close();
    throw e;
  } finally {
    URL.revokeObjectURL(url);
  }
  const node = new AudioWorkletNode(audio, "game-sound", { numberOfInputs: 0, outputChannelCount: [2] });
  node.connect(audio.destination);
  const { port1, port2 } = new MessageChannel();
  node.port.postMessage(port1, [port1]);
  return {
    port: port2,
    resume: () => { if (audio.state === "suspended") void audio.resume(); },
    close: () => {
      node.port.postMessage("end");
      node.disconnect();
      void audio.close();
    },
  };
}
