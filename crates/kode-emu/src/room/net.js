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

  const ask = async (kind, name, how) => {
    const [component, what, more] = String(name).split(".");
    if (!component || !what || more !== undefined) throw fail("usage", `"component.${kind === "actions" ? "action" : "property"}"`);
    const r = await fetch(`/projects/local/components/${encodeURIComponent(component)}/${kind}/${encodeURIComponent(what)}`, { ...how, headers: { Authorization: `Bearer ${net.token}` } });
    const is = await r.json().catch(() => ({}));
    if (!r.ok) { wrong(`${name}: ${is.error} ${is.detail ?? ""}`); throw fail(is.error ?? `http_${r.status}`, is.detail); }
    return is;
  };
  net.call = (name) => ask("actions", name, { method: "POST" });
  net.read = async (name) => (await ask("properties", name)).value;
  net.files = () => { const no = async () => { throw fail("no_api", "a project's files are in Kode's cloud"); }; return { list: no, get: no, url: no, text: no, json: no, bytes: no, add: no, put: no, remove: no }; };
})();
