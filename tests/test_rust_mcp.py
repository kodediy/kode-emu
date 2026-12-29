"""`kode-emu mcp`, from outside: what any program that speaks MCP over stdio sees."""

import json
import os
import subprocess

import pytest


class Client:
    def __init__(self, exe, cache):
        self.n = 0
        self.p = subprocess.Popen([str(exe), "mcp"], env={**os.environ, "KODE_EMU_CACHE": str(cache)},
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.hello = self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                             "clientInfo": {"name": "test", "version": "0"}})
        self.send({"method": "notifications/initialized"})

    def send(self, message):
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.p.stdin.flush()

    def ask(self, method, params):
        self.n += 1
        self.send({"id": self.n, "method": method, "params": params})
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
    assert sorted(t["name"] for t in tools) == ["close", "guide", "look", "open", "test", "wait"]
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
