// What a view finds as window.KODE_NET, as in Kode: the room it shares with
// its app. mqtt.js is before this in the same file, and what this page is, on
// the page itself.
(() => {
  const net = window.KODE_NET, under = `net/${net.netId}/`, waiting = [];
  const client = window.mqtt.connect(net.wssUrl, { username: "view", password: net.token, reconnectPeriod: 2000 });
  const fail = (code, detail) => Object.assign(new Error(detail ? `${code}: ${detail}` : code), { code, detail });
  const wrong = (text) => { fetch("/wrong", { method: "POST", body: String(text).slice(0, 500) }).catch(() => {}); };
  addEventListener("error", (e) => wrong(e.message));
  addEventListener("unhandledrejection", (e) => wrong(e.reason?.message ?? e.reason));

  Object.assign(net, { client, connected: false, onMessage: null, onConnect: null, renew: async () => false });
  // Kode's own room lets a page in for a day: a new key before that, or if it was shut out while the computer slept.
  if (net.tokenUrl) {
    let since = Date.now();
    net.renew = async () => {
      const r = await fetch(net.tokenUrl).catch(() => null);
      if (!r?.ok) return false;
      since = Date.now();
      client.options.password = net.token = (await r.json()).token;
      client.end();
      client.reconnect();
      return true;
    };
    setInterval(() => { if (Date.now() - since > 20 * 3600e3) net.renew(); }, 60000);
    let last = 0;
    client.on("error", () => { if (Date.now() - last > 60000) { last = Date.now(); net.renew(); } });
  }
  const send = (topic, body) => client.publish(under + topic, body, { qos: 1 });
  net.publish = (topic, payload) => {
    const name = String(topic), first = name.split("/")[0];
    const no = name.startsWith("/") ? "invalid_topic: a topic does not begin with a slash"
      : first.startsWith("$") ? "platform_topic: only Kode writes there"
      : first === "u" && !`${name}/`.startsWith(`${net.lane}/`) ? "foreign_lane: that is another person's" : null;
    if (no) { console.error(`[KODE_NET] ${no}, ${name}`); return false; }
    const body = typeof payload === "string" ? payload : JSON.stringify(payload);
    if (net.connected) send(name, body); else waiting.push([name, body]);
    return true;
  };
  client.on("connect", () => {
    client.subscribe(`${under}#`);
    net.connected = true;
    for (const [topic, body] of waiting.splice(0)) send(topic, body);
    net.onConnect?.();
  });
  client.on("close", () => { net.connected = false; });
  client.on("message", (topic, payload, { retain }) => {
    let name = topic.slice(under.length), from;
    const lane = /^u\/([^/]+)\/(?!\$|u\/)(.+)$/.exec(name);   // what someone says in their own lane
    if (lane) [, from, name] = lane;
    net.onMessage?.(name, payload.toString(), { retained: retain, from });
  });

  const ask = async (path, how) => {
    const r = await fetch(`/projects/${encodeURIComponent(net.project.id)}/${path}`, { ...how, headers: { Authorization: `Bearer ${net.token}`, ...how?.headers } });
    const is = await r.json().catch(() => ({}));
    if (!r.ok) { wrong(`${path}: ${is.error} ${is.detail ?? ""}`); throw fail(is.error ?? `http_${r.status}`, is.detail); }
    return is;
  };
  const place = (kind, name) => {
    const [component, what, more] = String(name).split(".");
    if (!component || !what || more !== undefined) throw fail("usage", `"component.${kind === "actions" ? "action" : "property"}"`);
    return `components/${encodeURIComponent(component)}/${kind}/${encodeURIComponent(what)}`;
  };
  // The same request twice is one: it has a name of its own.
  net.call = async (name, args, { key = `view-${crypto.randomUUID()}` } = {}) => {
    const headers = { "Content-Type": "application/json", "Idempotency-Key": key };
    let { invocation: is } = await ask(place("actions", name), { method: "POST", headers, body: JSON.stringify({ args }) });
    for (let i = 0; is.status === "pending" && i < 60; i++) {
      await new Promise((r) => setTimeout(r, 1000));
      ({ invocation: is } = await ask(`invocations/${encodeURIComponent(is.id)}`));
    }
    if (is.status === "succeeded") return is.result;
    const about = { invocationId: is.id, key, started: is.started ?? null };
    if (is.status === "failed") throw Object.assign(fail(is.started === false ? "action_not_started" : "action_failed", is.error), about);
    throw Object.assign(fail("timeout", "no answer in time: it may have run"), about);
  };
  net.read = async (name, query) => {
    if (query?.limit > 100) query = { ...query, limit: 100 };   // all that Kode gives at once
    const all = Object.entries(query ?? {}).filter(([, v]) => v != null).map(([k, v]) => [k, typeof v === "object" ? JSON.stringify(v) : v]);
    const is = await ask(`${place("properties", name)}${all.length ? `?${new URLSearchParams(all)}` : ""}`);
    return "items" in is ? is.items : is.value;
  };
  net.files = () => { const no = async () => { throw fail("no_api", "a project's files only open in Kode: open the view there"); }; return { list: no, get: no, url: no, text: no, json: no, bytes: no, add: no, put: no, remove: no }; };
})();
