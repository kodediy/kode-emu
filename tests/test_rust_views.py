"""The room of a project with views: the app is told of it and joins it over
MQTT, as it would Kode's, its view is served with what Kode gives a view, and
nobody else comes in."""

import asyncio
import json
import re
import shutil
import subprocess
import urllib.error
import urllib.request
from pathlib import Path

import aiohttp
import pytest

from sim import start
from test_rust_kodes import dots  # noqa: F401
from test_rust_cloud import cloud, inside, until  # noqa: F401

ROOT = Path(__file__).resolve().parents[1]


@pytest.fixture
def lamp(tmp_path):
    to = tmp_path / "lamp"
    shutil.copytree(ROOT / "examples/dimmer", to)
    (to / "views").mkdir()
    (to / "views/panel.html").write_text("<!DOCTYPE html><title>Panel</title><p id=here>")
    (to / "blueprint.json").write_text(json.dumps({
        "blueprint": 1, "name": "Lamp</script>", "networks": [], "functions": [{"file": "functions/a.ts"}],
        "data": {"seed": {"colour": {"r": 1}}},
        "views": [{"file": "views/panel.html", "label": "The panel"}, {"entry": "views/built/main.tsx"}, {"file": "../../out.html"}]}))
    return to


def get(url, head={}, body=None):
    try:
        with urllib.request.urlopen(urllib.request.Request(url, body, head)) as a:
            return a.status, a.headers, a.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, e.headers, e.read().decode()


def console(s):
    return "\n".join(s.printed())


def room(s):
    return json.loads(get(f"{s.url}api/stats")[2])["room"]


def packet(kind, body):
    assert len(body) < 128
    return bytes([kind, len(body)]) + body


def text(s):
    return len(s).to_bytes(2, "big") + s.encode()


def hello(name, word):
    return packet(0x10, text("MQTT") + bytes([4, 0xC2, 0, 60]) + text(name) + text(name) + text(word))


def says(topic, body, keep=False):
    return packet(0x31 if keep else 0x30, text(topic) + body)


async def heard(stream):
    kind, n = await asyncio.wait_for(stream.readexactly(2), 5)
    return kind, await stream.readexactly(n)


async def test_the_app_and_its_view_talk_in_a_room_of_their_own(exe, fake_emu, dots, lamp, tmp_path):
    s = await start(exe, tmp_path, project=lamp)
    try:
        r = room(s)
        [panel] = [v for v in r["views"] if v["name"] == "panel"]
        assert (panel["label"], r["app"], r["more"]) == ("The panel", False, True)
        port = int(panel["url"].split(":")[2].split("/")[0])
        at = f"http://127.0.0.1:{port}"

        # The Kode Dot was told where it is, and started again only once.
        until(lambda: "fake: restart" in console(s))
        line = until(lambda: re.search(r"starting it again, to join it", console(s)))
        assert line and console(s).count("fake: restart") == 1
        # The page, with Kode's own things in it and nothing let out.
        status, head, html = get(panel["url"])
        net = json.loads(re.search(r"KODE_NET=(.*?)</script>", html)[1])
        assert status == 200 and "id=here" in html and html.lower().count("<!doctype") == 1
        assert net["project"]["name"] == "Lamp</script>" and net["netId"]
        may = head["Content-Security-Policy"]
        assert "default-src 'none'" in may and f"ws://127.0.0.1:{port}" in may
        assert get(f"{at}/v/out")[0] == get(f"{at}/v/none")[0] == 404
        assert get(panel["url"], {"Host": "evil.example"})[0] == 403
        assert get(f"{at}/networks/join", {"Authorization": "Bearer no"}, b"{}")[0] == 401

        # A view, and one more: what one says the other hears.
        async with aiohttp.ClientSession() as web:
            async with web.ws_connect(net["wssUrl"], protocols=["mqtt"]) as view, web.ws_connect(net["wssUrl"], protocols=["mqtt"]) as app:
                for w, name in ((view, "view"), (app, "kode_dot")):
                    await w.send_bytes(hello(name, net["token"]))
                    assert (await w.receive_bytes(timeout=5))[0] == 0x20
                assert room(s)["app"]
                await view.send_bytes(packet(0x82, b"\0\1" + text(f"net/{net['netId']}/#") + b"\0"))
                got = [await view.receive_bytes(timeout=5) for _ in range(2)]
                assert any(b"$data/colour" in g and b'{"r":1}' in g for g in got)
                await app.send_bytes(says(f"net/{net['netId']}/light", b'{"pct":40}'))
                assert b'light{"pct":40}' in await view.receive_bytes(timeout=5)
            async with web.ws_connect(net["wssUrl"], protocols=["mqtt"]) as no:
                await no.send_bytes(hello("x", "wrong"))
                assert (await no.receive_bytes(timeout=5))[3] != 0
        until(lambda: not room(s)["app"])
        # What only runs in Kode says so.
        status, _, why = get(f"{at}/projects/local/components/a/actions/b", body=b"")
        assert status == 501 and json.loads(why)["error"] == "no_api"
    finally:
        s.stop_clean()


async def test_the_dot_comes_in_with_the_key_it_was_given(exe, fake_emu, dots, lamp, tmp_path):
    s = await start(exe, tmp_path, project=lamp)
    try:
        until(lambda: "fake: restart" in console(s))
        kept = [f for f in Path(tmp_path).rglob("room") if f.is_file()]
        assert len(kept) == 1
        port = room(s)["views"][0]["url"].split(":")[2].split("/")[0]
        status, _, body = get(f"http://127.0.0.1:{port}/networks/join", {"Authorization": f"Bearer {kept[0].read_text()}"}, b"{}")
        joined = json.loads(body)
        assert status == 200 and joined["brokerUrl"].startswith("mqtt://192.168.4.1:")
        into, out = await asyncio.open_connection("127.0.0.1", int(joined["brokerUrl"].split(":")[2]))
        out.write(hello("kode_dot", joined["token"]))
        assert await heard(into) == (0x20, b"\0\0")
        assert room(s)["app"]
        out.close()
    finally:
        s.stop_clean()


async def test_a_page_can_tell_that_the_room_is_of_another_run(exe, fake_emu, dots, lamp, tmp_path):
    """The page of the project being left asks at the same address: it must not take the next one's view for its own."""
    s = await start(exe, tmp_path, project=lamp)
    try:
        run, stats = (json.loads(get(f"{s.url}api/{what}")[2]) for what in ("open", "stats"))
        assert run["run"] and stats["run"] == run["run"]
    finally:
        s.stop_clean()


async def test_what_the_window_says_of_memory_is_kept_as_a_project_is_opened(exe, fake_emu, dots, lamp, tmp_path, monkeypatch):
    """MallocLargeCache is read as a program starts: kode-emu, which starts itself again for another project,
    must have it then too, and esp-emu never."""
    def ps(*how):
        return subprocess.run(["ps", *how], capture_output=True, text=True).stdout

    def has(pid):
        return "MallocLargeCache=0" in ps("eww", "-o", "command=", "-p", str(pid))

    def of(pid):
        rows = (line.split() for line in ps("-ax", "-o", "pid=,ppid=").splitlines())
        return [int(p) for p, its in rows if int(its) == pid and ps("-o", "command=", "-p", p)]
    monkeypatch.setenv("MallocLargeCache", "0")
    s = await start(exe, tmp_path, project=ROOT / "examples/dimmer")
    try:
        was = json.loads(get(f"{s.url}api/open")[2])["run"]
        for _ in range(2):
            status, _, body = get(f"{s.url}api/open", {"Content-Type": "application/json", "Origin": s.url[:-1]}, json.dumps({"path": str(lamp)}).encode())
            assert status == 200, body

            def other():
                try:
                    return json.loads(get(f"{s.url}api/open")[2])["run"] != was
                except OSError:              # between one and the other
                    return False
            until(other)
            was = json.loads(get(f"{s.url}api/open")[2])["run"]
            until(lambda: of(s.proc.pid))
            assert has(s.proc.pid)
            assert not any(has(p) for p in of(s.proc.pid))
    finally:
        s.stop_clean()


async def test_a_project_with_no_views_has_none_and_is_left_alone(exe, fake_emu, dots, tmp_path):
    s = await start(exe, tmp_path, project=ROOT / "examples/dimmer")
    try:
        until(lambda: "kcli console up" in console(s))
        await asyncio.sleep(1)
        assert room(s)["views"] == [] and "fake: restart" not in console(s)
    finally:
        s.stop_clean()
