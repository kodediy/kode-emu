// The Kode Dot's speaker, through the computer's.

export class Sound {
  constructor(link) {
    link.on("sound", ({ rate, ch, s }) => { if (this.on) this.node?.port.postMessage({ rate, ch, s }, [s.buffer]); });
    this.on = true;
    // A page makes no sound before the person has touched it.
    const start = () => this.start().catch(() => {});
    for (const e of ["pointerdown", "keydown"]) addEventListener(e, start, { once: true, capture: true });
  }

  async start() {
    this.ac ??= new AudioContext({ sampleRate: 48000 });
    await this.ac.audioWorklet.addModule("../audio-worklet.js");
    this.node = new AudioWorkletNode(this.ac, "kode-speaker", { outputChannelCount: [2] });
    this.node.connect(this.ac.destination);
    await this.ac.resume();
  }
}
