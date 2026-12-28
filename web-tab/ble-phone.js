// A phone for the Kode Dot's Bluetooth, in the tab: what kode-emu's
// ble_phone.py is natively, on esp-emu's browser central instead of Bumble.
// The emulator ends the link layer and L2CAP; this file does GATT over the
// ATT PDUs it hands over (esp-emulator docs/guides/BROWSER.md, "BLE Central
// API"). It takes the page's commands and says the same events, so the
// page's Bluetooth panel works unchanged:
//
//   in:  {cmd: 'scan', on} {cmd: 'connect', address} {cmd: 'disconnect'}
//        {cmd: 'read', handle} {cmd: 'write', handle, data: hex}
//        {cmd: 'subscribe', handle} {cmd: 'console_open'} {cmd: 'console_write', data: hex}
//        {cmd: 'pair'} {cmd: 'passkey', value}
//   out: {ev: 'adv' | 'connected' | 'mtu' | 'gatt' | 'value' | 'written' | 'subscribed'
//        | 'notify' | 'console' | 'console_open' | 'console_written' | 'disconnected' | 'error', ...}
//
// The browser central answers Pairing Not Supported to the board's SMP, so
// the tab's phone does not pair: a characteristic that needs an encrypted
// link answers with an error, which is said as it comes.

const CONSOLE_RX = '4b4f4445-0002-4f53-a2d1-7c0e9b5f3a61';
const CONSOLE_TX = '4b4f4445-0003-4f53-a2d1-7c0e9b5f3a61';
const DEVICE_NAME = '2a00';
const MTU_ASKED = 517;

const hex = (b) => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
const unhex = (s) => Uint8Array.from((s || '').match(/../g) || [], (x) => parseInt(x, 16));
const u16 = (b, i) => b[i] | (b[i + 1] << 8);
const le16 = (v) => [v & 0xff, v >> 8];

// A UUID as the page shows it: 16 bits as four hex digits, 128 bits dashed.
function uuidOf(b) {
  if (b.length === 2) return u16(b, 0).toString(16).padStart(4, '0');
  const h = hex(Uint8Array.from(b).reverse());
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}

function propsOf(p) {
  return [[0x02, 'read'], [0x04, 'write_no_response'], [0x08, 'write'], [0x10, 'notify'], [0x20, 'indicate']]
    .filter(([bit]) => p & bit).map(([, n]) => n);
}

const ATT_ERRORS = {
  0x01: 'invalid handle', 0x02: 'read not permitted', 0x03: 'write not permitted', 0x05: 'insufficient authentication',
  0x06: 'request not supported', 0x07: 'invalid offset', 0x08: 'insufficient authorization', 0x0a: 'attribute not found',
  0x0d: 'invalid attribute value length', 0x0e: 'unlikely error', 0x0f: 'insufficient encryption',
};

class AttError extends Error {
  constructor(code, handle) {
    super(`ATT error 0x${code.toString(16).padStart(2, '0')} (${ATT_ERRORS[code] || 'unknown'}) on handle ${handle}`);
    this.code = code;
  }
}

// Bumble's address form ("00:11:22:33:44:55/P"), from six bytes MSB first.
function addressOf(b, type) {
  return Array.from(b, (x) => x.toString(16).padStart(2, '0').toUpperCase()).join(':') + (type ? '' : '/P');
}

export class Phone {
  constructor(emu, say) {
    this.emu = emu;
    this.say = say;
    this.conn = null;
    this.mtu = 23;
    this.chars = new Map(); // value handle -> {uuid, props, end}
    this.subs = new Map(); // value handle -> event name for its notifications
    this.seen = new Map(); // address -> name
    this.pending = null; // the one ATT request on the link: {resolve, reject, ok}
    this.connecting = null;
    this.timer = setInterval(() => this.drain(), 20);
  }

  stop() { clearInterval(this.timer); }

  // ---- What the emulator says ----
  drain() {
    let buf;
    try { buf = this.emu.ble_event_drain(); } catch { return; }
    if (!buf || !buf.length) return;
    for (let i = 0; i + 4 <= buf.length;) {
      const len = buf[i] | (buf[i + 1] << 8) | (buf[i + 2] << 16) | (buf[i + 3] << 24);
      const type = buf[i + 4], body = buf.subarray(i + 5, i + 4 + len);
      i += 4 + len;
      if (type === 0x01) this.advert(body);
      else if (type === 0x02) this.connected(body);
      else if (type === 0x03) this.gone(body[2]);
      else if (type === 0x04) this.att(body.subarray(2));
    }
  }

  advert(b) {
    const address = addressOf(b.subarray(0, 6), b[6]);
    const rssi = (b[8] << 24) >> 24;
    const advLen = b[9], adv = b.subarray(10, 10 + advLen);
    const rspLen = b[10 + advLen], rsp = b.subarray(11 + advLen, 11 + advLen + rspLen);
    let name = '';
    for (const data of [adv, rsp]) {
      for (let j = 0; j + 1 < data.length && data[j];) {
        const n = data[j], t = data[j + 1];
        if (t === 0x09 || (t === 0x08 && !name)) name = new TextDecoder().decode(data.subarray(j + 2, j + 1 + n));
        j += n + 1;
      }
    }
    if (this.seen.has(address) && (!name || this.seen.get(address) === name)) return;
    this.seen.set(address, name || this.seen.get(address) || '');
    this.say({ ev: 'adv', address, name: this.seen.get(address), rssi, data: hex(adv), scan_response: rspLen > 0 });
  }

  connected(b) {
    const conn = u16(b, 0), status = b[8];
    const c = this.connecting; this.connecting = null;
    if (status !== 0) { c?.reject(new Error(`no connectable advertiser at that address (status 0x${status.toString(16)})`)); return; }
    this.conn = conn;
    c?.resolve();
  }

  gone(reason) {
    if (this.conn === null) return;
    this.conn = null; this.mtu = 23; this.chars.clear(); this.subs.clear();
    this.pending?.reject(new Error('the link went down'));
    this.pending = null;
    this.say({ ev: 'disconnected', reason });
  }

  att(pdu) {
    const op = pdu[0];
    if (op === 0x1b || op === 0x1d) {
      // A notification, or an indication, which is confirmed.
      if (op === 0x1d) this.emu.ble_att_send(this.conn, Uint8Array.of(0x1e));
      const handle = u16(pdu, 1), data = hex(pdu.subarray(3));
      const ev = this.subs.get(handle);
      if (ev) this.say(ev === 'console' ? { ev, data } : { ev, handle, data });
      return;
    }
    if (op === 0x02) {
      // The board asks the MTU too: the most this side takes.
      this.emu.ble_att_send(this.conn, Uint8Array.of(0x03, ...le16(MTU_ASKED)));
      return;
    }
    const p = this.pending;
    if (!p) return;
    this.pending = null;
    if (op === 0x01) p.reject(new AttError(pdu[4], u16(pdu, 2)));
    else p.resolve(pdu);
  }

  // One ATT request and its response, as ATT allows one at a time.
  request(pdu) {
    if (this.conn === null) return Promise.reject(new Error('the phone is not connected'));
    return new Promise((resolve, reject) => {
      const t = setTimeout(() => { if (this.pending?.resolve === ok) { this.pending = null; reject(new Error('no answer to the ATT request in 30 s')); } }, 30000);
      const ok = (r) => { clearTimeout(t); resolve(r); };
      this.pending = { resolve: ok, reject: (e) => { clearTimeout(t); reject(e); } };
      this.emu.ble_att_send(this.conn, Uint8Array.from(pdu));
    });
  }

  // ---- GATT ----
  async discover() {
    const services = [];
    for (let start = 1; start <= 0xffff;) {
      let r;
      try { r = await this.request([0x10, ...le16(start), 0xff, 0xff, ...le16(0x2800)]); } catch (e) { if (e.code === 0x0a) break; throw e; }
      const len = r[1];
      let last = start;
      for (let i = 2; i + len <= r.length; i += len) {
        services.push({ start: u16(r, i), end: u16(r, i + 2), uuid: uuidOf(r.subarray(i + 4, i + len)) });
        last = u16(r, i + 2);
      }
      if (last >= 0xffff) break;
      start = last + 1;
    }
    const out = [];
    for (const s of services) {
      const chars = [];
      for (let start = s.start; start <= s.end;) {
        let r;
        try { r = await this.request([0x08, ...le16(start), ...le16(s.end), ...le16(0x2803)]); } catch (e) { if (e.code === 0x0a) break; throw e; }
        const len = r[1];
        let last = start;
        for (let i = 2; i + len <= r.length; i += len) {
          last = u16(r, i);
          chars.push({ decl: last, props: r[i + 2], handle: u16(r, i + 3), uuid: uuidOf(r.subarray(i + 5, i + len)) });
        }
        if (last >= s.end) break;
        start = last + 1;
      }
      chars.forEach((c, k) => {
        c.end = k + 1 < chars.length ? chars[k + 1].decl - 1 : s.end;
        this.chars.set(c.handle, c);
      });
      out.push({ uuid: s.uuid, chars: chars.map((c) => ({ uuid: c.uuid, handle: c.handle, props: propsOf(c.props) })) });
    }
    return out;
  }

  async readValue(handle) {
    let r = await this.request([0x0a, ...le16(handle)]);
    const parts = [r.subarray(1)];
    // A long value: the rest, a blob at a time.
    while (parts[parts.length - 1].length === this.mtu - 1) {
      const offset = parts.reduce((n, p) => n + p.length, 0);
      try { r = await this.request([0x0c, ...le16(handle), ...le16(offset)]); } catch (e) { if (e.code === 0x07 || e.code === 0x0b) break; throw e; }
      if (r.length <= 1) break;
      parts.push(r.subarray(1));
    }
    const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
    let o = 0; for (const p of parts) { all.set(p, o); o += p.length; }
    return all;
  }

  async writeValue(handle, bytes) {
    await this.request([0x12, ...le16(handle), ...bytes]);
  }

  // The Client Characteristic Configuration of a characteristic, turned on.
  async subscribeTo(handle, ev) {
    const c = this.chars.get(handle);
    if (!c) throw new Error(`no characteristic at handle ${handle}`);
    let cccd = null;
    for (let start = handle + 1; start <= c.end && !cccd;) {
      let r;
      try { r = await this.request([0x04, ...le16(start), ...le16(c.end)]); } catch (e) { if (e.code === 0x0a) break; throw e; }
      const step = r[1] === 1 ? 4 : 18;
      let last = start;
      for (let i = 2; i + step <= r.length; i += step) {
        last = u16(r, i);
        if (r[1] === 1 && u16(r, i + 2) === 0x2902) { cccd = last; break; }
      }
      start = last + 1;
    }
    if (!cccd) throw new Error(`the characteristic at handle ${handle} has no notification switch`);
    this.subs.set(handle, ev);
    await this.writeValue(cccd, (c.props & 0x10) ? [1, 0] : [2, 0]);
  }

  byUuid(uuid) {
    for (const [handle, c] of this.chars) if (c.uuid === uuid) return handle;
    return null;
  }

  // ---- The page's commands ----
  async command(c) {
    try {
      await this.run(c);
    } catch (e) {
      // Which command it was: an install stops only for the console's.
      this.say({ ev: 'error', what: e?.message ?? String(e), cmd: c?.cmd || '' });
    }
  }

  async run(c) {
    switch (c.cmd) {
      case 'scan':
        if (c.on) this.seen.clear();
        this.emu.ble_scan(!!c.on);
        return;
      case 'connect': {
        this.emu.ble_scan(false);
        const addr = unhex(String(c.address || '').slice(0, 17).replace(/:/g, ''));
        if (addr.length !== 6) throw new Error(`${c.address} is not a Bluetooth address`);
        await new Promise((resolve, reject) => { this.connecting = { resolve, reject }; this.emu.ble_connect(addr); });
        this.say({ ev: 'connected', address: c.address });
        try {
          const r = await this.request([0x02, ...le16(MTU_ASKED)]);
          this.mtu = Math.min(MTU_ASKED, u16(r, 1));
          this.say({ ev: 'mtu', value: this.mtu });
        } catch (e) {
          this.say({ ev: 'error', what: `the MTU stays at 23, so a notify carries 20 bytes at most (${e.message})` });
        }
        const services = await this.discover();
        let name = '';
        const h = this.byUuid(DEVICE_NAME);
        if (h !== null) { try { name = new TextDecoder().decode(await this.readValue(h)); } catch { /* no name */ } }
        this.say({ ev: 'gatt', name, services });
        return;
      }
      case 'disconnect':
        if (this.conn !== null) this.emu.ble_disconnect(this.conn);
        return;
      case 'read':
        this.say({ ev: 'value', handle: c.handle, data: hex(await this.readValue(c.handle)) });
        return;
      case 'write':
        await this.writeValue(c.handle, unhex(c.data));
        this.say({ ev: 'written', handle: c.handle });
        return;
      case 'subscribe':
        await this.subscribeTo(c.handle, 'notify');
        this.say({ ev: 'subscribed', handle: c.handle });
        return;
      case 'console_open': {
        const rx = this.byUuid(CONSOLE_RX), tx = this.byUuid(CONSOLE_TX);
        if (rx === null || tx === null) throw new Error('the Kode Dot has no Bluetooth console');
        // Once a connection: a second subscriber would say every line twice.
        if (!this.subs.has(tx)) await this.subscribeTo(tx, 'console');
        this.consoleRx = rx;
        this.say({ ev: 'console_open' });
        return;
      }
      case 'console_write': {
        const data = unhex(c.data), step = Math.max(20, this.mtu - 3);
        for (let i = 0; i < data.length; i += step) await this.writeValue(this.consoleRx, data.subarray(i, i + step));
        this.say({ ev: 'console_written', size: data.length });
        return;
      }
      case 'pair':
      case 'passkey':
        throw new Error("the tab's phone does not pair: esp-emu's browser central answers Pairing Not Supported");
      default:
        throw new Error(`the phone does not know ${JSON.stringify(c.cmd)}`);
    }
  }
}
