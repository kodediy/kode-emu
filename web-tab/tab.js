// kode-emu's page, with no kode-emu behind it: what the bridge's /ws says and
// hears is said and heard by a worker that runs the whole Kode Dot in this
// tab (emu-worker.js). sim.js and bench.js are kode-emu's, unchanged; this
// file stands in for the socket and for the api/ calls they make.
(() => {
  const q = new URLSearchParams(location.search);
  const FW = q.get('fw') || 'kodeos.bin';
  // What is on J3 at power-on, as kode-emu's bench.json would have it: the
  // Robotics module unless the page asks for nothing (?bare).
  const J3 = q.has('bare') ? [] : [{ name: 'robotics', kind: 'robotics',
    pins: { AIN1: 10, AIN2: 8, BIN1: 6, BIN2: 7, NFAULT: 5, NSLEEP: 9, SCL: 1, SDA: 2, SERVO: 4 } }];
  // ?relay=ws://127.0.0.1:8787/?token=... : the C5 reaches the internet
  // through Espressif's esp-emu-relay on this computer, as a native run does
  // by itself. Without it the C5 joins the emulator's network and no further.
  let simMs = 0, installed = null;

  class TabSocket {
    static CONNECTING = 0; static OPEN = 1; static CLOSING = 2; static CLOSED = 3;
    constructor() {
      this.readyState = 0;
      this.binaryType = 'arraybuffer';
      this.worker = new Worker('./emu-worker.js', { type: 'module' });
      this.worker.onmessage = (ev) => this.fromDot(ev.data);
      this.worker.onerror = (e) => this.text({ state: 'crashed', detail: `the emulator's worker: ${e.message}` });
      setTimeout(() => this.open(), 0);
    }
    async open() {
      this.readyState = 1;
      this.onopen?.();
      const catalogue = await (await fetch('./fw/catalogue.json')).json();
      this.text({ console: `[kode-emu] the Kode Dot runs in this tab: ${FW}, on esp-emu's WebAssembly build` });
      this.worker.postMessage({ start: { fw: FW, app: q.get('app'), sd: q.get('sd'), relay: q.get('relay'), j3: J3, catalogue } });
    }
    text(j) { this.onmessage?.({ data: JSON.stringify(j) }); }
    fromDot(m) {
      if (m.page) this.onmessage?.({ data: m.page });
      else if (m.json) this.text(m.json);
      else if ('sim_ms' in m) simMs = m.sim_ms;
      else if (m.installed) { installed?.(m.installed); installed = null; }
    }
    send(data) {
      if (typeof data === 'string') this.worker.postMessage({ json: JSON.parse(data) });
      else {
        const b = data instanceof ArrayBuffer ? data.slice(0) : data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength);
        this.worker.postMessage({ page: b }, [b]);
      }
    }
    close() {}
  }
  window.WebSocket = TabSocket;

  const reply = (j, status = 200) => Promise.resolve(new Response(JSON.stringify(j), { status, headers: { 'Content-Type': 'application/json' } }));
  // The api/ calls the page makes: the pace sim.js shows, an app's .bin into
  // the mailbox; no project (building needs a server) and, for now, no apps
  // of apps.kode.diy (kodeOS fetches them over the C5's WiFi).
  const realFetch = window.fetch.bind(window);
  window.fetch = async (url, opts) => {
    const u = String(url);
    if (u.startsWith('api/stats')) return reply({ sim_ms: simMs });
    if (u.startsWith('api/install')) {
      const body = await new Response(opts?.body).arrayBuffer();
      const done = new Promise((ok) => { installed = ok; });
      const ws = window.__kdSocket;
      ws.worker.postMessage({ install: body }, [body]);
      return reply(await done);
    }
    if (u.startsWith('api/apps')) return reply({ error: 'installing from apps.kode.diy needs the C5\'s WiFi, which does not run in the browser yet' }, 503);
    if (u.startsWith('api/')) return reply({ error: 'not in the browser' }, 404);
    return realFetch(url, opts);
  };
  // The one socket sim.js opens, for the api/ calls above.
  const Base = window.WebSocket;
  window.WebSocket = class extends Base { constructor(...a) { super(...a); window.__kdSocket = this; } };
  for (const k of ['CONNECTING', 'OPEN', 'CLOSING', 'CLOSED']) window.WebSocket[k] = Base[k];
})();
