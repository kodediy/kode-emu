"""`kode-emu mcp`, from outside: what any program that speaks MCP over stdio sees."""

import json
import os
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

import pytest


class Client:
    def __init__(self, exe, cache, hello="initialize"):
        self.n, self.meta = 0, {}
        self.p = subprocess.Popen([str(exe), "mcp"], env={**os.environ, "KODE_EMU_CACHE": str(cache)},
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        if hello == "server/discover":      # MCP 2026-07-28: no introduction, each request says who asks
            of = "io.modelcontextprotocol/"
            self.meta = {"_meta": {of + "protocolVersion": "2026-07-28", of + "clientCapabilities": {},
                                   of + "clientInfo": {"name": "some-ai", "title": "Some AI", "version": "0"}}}
            self.hello = self.ask(hello, {})
            self.ask("tools/list", {})
            return
        self.hello = self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                             "clientInfo": {"name": "test", "version": "0"}})
        self.send({"method": "notifications/initialized"})

    def send(self, message):
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.p.stdin.flush()

    def ask(self, method, params):
        self.n += 1
        self.send({"id": self.n, "method": method, "params": {**params, **self.meta}})
        while True:
            said = json.loads(self.p.stdout.readline())      # nothing but the protocol goes to stdout
            if said.get("id") == self.n:
                return said["result"]

    def call(self, tool, **arguments):
        r = self.ask("tools/call", {"name": tool, "arguments": arguments})
        return r.get("isError", False), r["content"][0]["text"]


@pytest.fixture
def client(exe, tmp_path):
    c = Client(exe, tmp_path / "cache")
    yield c
    if c.p.poll() is None:
        c.p.kill()


def test_it_says_what_it_does_to_any_client(client):
    assert client.hello["serverInfo"]["name"] == "kode-emu"
    tools = client.ask("tools/list", {})["tools"]
    assert sorted(t["name"] for t in tools) == ["close", "compile", "design", "guide", "log", "look", "open", "test", "wait"]
    said = client.hello["instructions"] + json.dumps(tools)
    assert not [name for name in ("Claude", "ChatGPT", "Codex", "Gemini") if name in said]


def test_the_guide_has_the_parts_and_the_steps(client):
    wrong, guide = client.call("guide")
    assert not wrong and "| `sg90` |" in guide and "`overcome_ms`" in guide and "<!--" not in guide


def test_what_cannot_be_opened_is_said_and_nothing_starts(client, tmp_path):
    wrong, why = client.call("open", path=str(tmp_path))
    assert wrong and "hardware/parts.json" in why
    wrong, why = client.call("open", path=str(tmp_path / "nothing"))
    assert wrong and "nothing" in why


def test_it_ends_with_whoever_started_it(client):
    client.p.stdin.close()
    assert client.p.wait(10) == 0


@pytest.mark.parametrize("hello,called", [("initialize", "test"), ("server/discover", "Some AI")])
def test_the_window_hears_who_is_there(exe, tmp_path, hello, called):
    """The kode-emu that is running is told which AI is connected, with no tool called yet."""
    heard, got = [], threading.Event()

    class Page(BaseHTTPRequestHandler):
        def do_POST(self):
            heard.append((self.path, json.loads(self.rfile.read(int(self.headers["Content-Length"])))))
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"{}")
            got.set()

        def log_message(self, *a):
            pass

    page = HTTPServer(("127.0.0.1", 0), Page)
    threading.Thread(target=page.serve_forever, daemon=True).start()
    running = tmp_path / "cache" / "running"
    running.mkdir(parents=True)
    note = {"pid": os.getpid(), "serial": str(tmp_path), "url": f"http://127.0.0.1:{page.server_port}/"}
    (running / "one.json").write_text(json.dumps(note))
    c = Client(exe, tmp_path / "cache", hello)
    try:
        assert got.wait(10)
        assert heard[0] == ("/api/ai", {"from": c.p.pid, "client": called, "does": None})
    finally:
        c.p.kill()
        page.shutdown()
