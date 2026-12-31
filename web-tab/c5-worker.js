// The Kode Dot's radio in the tab: an ESP32-C5 running kode_slave_c5, the
// same image kode-emu runs beside the P4, in a worker of its own. Its one
// part is the SDIO link to the P4 (esp-emu's sdio-bridge.js, whose other end
// is on the P4's pump in emu-worker.js), as `--hosted` joins them natively.
//
// From emu-worker.js, once:
//   {type: 'boot', firmware: ArrayBuffer, elf: ArrayBuffer, sdio: MessagePort, ssid, relay}
// Then {type: 'ble', cmd}, the page's command to the Bluetooth phone, and
// {type: 'ir', signal, metres}, what somebody in front of it sends.
// To it: {type: 'started'}, {type: 'ble', ev}, {type: 'ir', sent}, {type: 'output', text}, {type: 'line', text} (for
// the P4's console), {type: 'error', text}.
import init, { WasmEmulator } from './esp/pkg/esp_emu.js';
import { CosimPump } from './esp/cosim.js';
import { Phone } from './ble-phone.js';

let phone = null;
let ir = null; // the infrared part's worker, on the C5's pump

const fail = (e) => postMessage({ type: 'error', text: String(e?.message ?? e) });

async function boot({ firmware, elf, sdio, ssid, relay }) {
  await init();
  const emu = new WasmEmulator('esp32c5');
  // The network it sees: esp-emu's soft AP, open, as kode-emu's --wifi-ssid.
  emu.set_wifi_config(ssid, '');
  emu.load_default_rom();
  emu.load_firmware(new Uint8Array(firmware));
  // Its symbols: the Wi-Fi and BLE blobs are intercepted by name.
  emu.load_app_elf(new Uint8Array(elf));
  // The phone on its Bluetooth: esp-emu's browser central, GATT done here.
  phone = new Phone(emu, (ev) => postMessage({ type: 'ble', ev }));
  if (relay) relayTo(emu, relay);
  const pump = new CosimPump(emu, { sdio });
  if (!(await pump.waitForDevice())) throw new Error('the SDIO link to the P4 did not attach within 5 s');
  pump.start((text) => postMessage({ type: 'output', text }), fail);
  // Once it runs: the part's registration is taken between its batches.
  plugInIr(pump);
  postMessage({ type: 'started' });
}

// The internet through esp-emu-relay at `url`: the C5's TCP, UDP and DNS go
// out from the computer the relay runs on. Says once whether it answered.
function relayTo(emu, url) {
  const shown = url.replace(/token=[^&]*/, 'token=…');
  try {
    emu.net_set_relay(url);
  } catch (e) {
    postMessage({ type: 'line', text: `C5: no relay at ${shown}: ${e?.message ?? e}` });
    return;
  }
  // `connected` comes with the first flow, once the C5 is on a network;
  // `unreachable`, when the relay does not answer or has another token.
  let warned = false;
  const look = setInterval(() => {
    const s = emu.net_relay_state();
    if (s?.connected) {
      clearInterval(look);
      postMessage({ type: 'line', text: `C5: on the internet through esp-emu-relay at ${shown}` });
    } else if (s?.unreachable && !warned) {
      warned = true;
      postMessage({ type: 'line', text: `C5: esp-emu-relay at ${shown} does not answer, or has another token: start it with \`esp-emu-relay --token <token>\`` });
    }
  }, 1000);
}

// The infrared (parts/ir, kode-emu's ir.rs as a part): the emitters on
// IO24 read as edges, the TSOP on IO23 driven. What an app sent comes from
// its state, which is asked a few times a second.
async function plugInIr(pump) {
  let module;
  try {
    const r = await fetch('./fw/parts/ir.wasm');
    if (!r.ok) throw new Error(`fw/parts/ir.wasm: ${r.status}`);
    module = await r.arrayBuffer();
  } catch (e) {
    postMessage({ type: 'line', text: `IR: no infrared in the tab (${e.message})` });
    return;
  }
  const worker = new Worker('./esp/part-worker.js', { type: 'module' });
  const chan = new MessageChannel();
  let sent = '0';
  let came = '0';
  const attached = new Promise((ok) => {
    worker.onmessage = (ev) => {
      const m = ev.data;
      if (m.type === 'ready') ok();
      else if (m.type === 'error') { postMessage({ type: 'line', text: `IR: ${m.text}` }); ok(); }
      else if (m.type === 'state' && m.values) {
        const v = m.values;
        if (v.came && v.came !== came) {
          came = v.came;
          postMessage({ type: 'line', text: `IR in: ${v.came_said}` });
        }
        if (!v.sent || v.sent === sent) return;
        sent = v.sent;
        const nec = v.nec_addr ? { addr: Number(v.nec_addr), cmd: Number(v.nec_cmd) } : null;
        const symbols = (v.symbols || '').split(' ').filter(Boolean).map((p) => p.split('/').map(Number));
        postMessage({ type: 'ir', sent: { nec, said: v.said, carrier_hz: Number(v.carrier_hz), symbols } });
      }
    };
  });
  pump.addPart('kodedot-ir', { port: chan.port1, worker });
  worker.postMessage({ type: 'start', port: chan.port2, module, config: { pins: { TX: 24, RX: 23 } } }, [chan.port2, module]);
  await attached;
  ir = worker;
  setInterval(() => worker.postMessage({ type: 'state' }), 250);
}

onmessage = (ev) => {
  if (ev.data.type === 'boot') boot(ev.data).catch(fail);
  else if (ev.data.type === 'ble') phone?.command(ev.data.cmd);
  else if (ev.data.type === 'ir') ir?.postMessage({ type: 'input', kind: `play:${ev.data.metres}:${ev.data.signal}` });
};
