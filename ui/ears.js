// What the Kode Dot hears: this computer's microphone, only while the person
// lets it. kode-emu says when it is on and at what rate, to every page; the one
// that asked for it has the microphone.

export class Ears {
  constructor(link) {
    Object.assign(this, { link, asked: false, on: false, turn: 0, onchange: null });
    link.on("mic", ({ on, rate }) => { if (on && this.asked) this.start(rate); else { this.stop(); if (!on) { this.on = this.asked = false; this.onchange?.(); } } });
    // The Kode Dot forgets it as it goes off, and so does kode-emu once lost.
    link.on("state", ({ state }) => { if (state !== "running") { this.stop(); this.on = this.asked = false; this.onchange?.(); } });
  }

  /** The person lets it hear, or not. */
  ask(on) {
    this.asked = this.on = on;
    this.wrong = null;
    if (!on) this.stop();
    this.link.ask({ mic: on });
  }

  async start(rate) {
    this.stop();
    const turn = this.turn;
    try {
      // The Kode Dot hears its own speaker already, inside kode-emu: not once more from the computer's.
      const stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: false, autoGainControl: false } });
      const shut = () => stream.getTracks().forEach((track) => track.stop());
      if (turn !== this.turn) return shut();
      const ac = new AudioContext({ sampleRate: 48000 });
      this.shut = () => { shut(); ac.close(); };
      await ac.audioWorklet.addModule("../audio-worklet.js");
      if (turn !== this.turn) return;
      const node = new AudioWorkletNode(ac, "kode-mic", { numberOfOutputs: 0, processorOptions: { rate } });
      node.port.onmessage = ({ data }) => this.link.hears(new Uint8Array(data));
      ac.createMediaStreamSource(stream).connect(node);
      await ac.resume();
    } catch (e) {
      if (turn !== this.turn) return;
      console.warn(`no microphone: ${e.message ?? e}`);
      this.ask(false);
      this.wrong = e.name === "NotAllowedError" ? "Your computer doesn't let Kode Emu use the microphone. You can change that in its privacy settings." : "No microphone was found.";
      this.onchange?.();
    }
  }

  stop() { this.turn++; this.shut?.(); this.shut = null; }
}
