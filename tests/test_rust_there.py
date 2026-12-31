"""An app's views and data in the person's own Kode account, against a
stand-in for it (fake_cloud.py): only when they say so and only what the
project names, the Kode Dot here and the window in that room, and a real one
told of it with a key of its own."""

import json
import re

from sim import start
from test_rust_cloud import APP, ask, cloud, inside, until  # noqa: F401
from test_rust_kodes import dots, send  # noqa: F401
from test_rust_views import console, get, lamp, room  # noqa: F401


def named(lamp):
    """The project with only what can go up as it is."""
    at = lamp / "blueprint.json"
    is_ = json.loads(at.read_text())
    is_["functions"], is_["views"] = [], is_["views"][:1]
    at.write_text(json.dumps(is_, indent=2))
    (lamp / "notes.txt").write_text("mine")
    return lamp


def publish(s):
    assert ask(s, {"do": "publish"})[0] == 200
    return until(lambda: (a := ask(s)[1]) and not a["publishing"] and [a["failed"]])[0]


def net_of(s):
    status, head, html = get(room(s)["views"][0]["url"])
    assert status == 200, html
    return head["Content-Security-Policy"], json.loads(re.search(r"KODE_NET=(.*?)</script>", html)[1])


async def test_it_goes_up_when_the_person_says_and_what_is_here_joins_it(exe, fake_emu, dots, lamp, tmp_path):
    named(lamp)
    s = await start(exe, tmp_path, project=lamp)
    try:
        assert ask(s)[1]["views"] == "here" and room(s)["kode"] is None
        until(lambda: console(s).count("fake: restart") == 1)
        assert ask(s, {"do": "where", "of": "views", "at": "moon"})[0] != 200
        assert ask(s, {"do": "where", "of": "views", "at": "kode"})[0] == 200
        # Chosen, and nothing has left: it goes on here.
        assert room(s)["kode"] == "out" and net_of(s)[1]["netId"] == "net_kode_emu"
        assert not [a for a in dots.asked if not a.startswith("GET /auth")]

        assert publish(s) is None
        assert set(dots.revisions[-1]["sources"]) == {"blueprint.json", "views/panel.html"}
        assert json.loads((lamp / "blueprint.json").read_text())["networks"] == [{"name": "main"}]
        r = room(s)
        assert (r["kode"], r["more"], r["views"][0]["out"]) == ("in", False, "https://views.example/v/s0")

        # The page is in Kode's room, and only there may it go; the account's key is nowhere in it.
        may, net = net_of(s)
        assert net["netId"] == "net_prj_0" and net["wssUrl"] == "wss://net.example/mqtt" and net["project"]["id"] == "prj_0"
        assert "connect-src 'self' wss://net.example;" in may
        assert not any(k in json.dumps(net) for k in dots.keys)
        # What it asks of the project goes on to Kode, as the page.
        at, mine = r["views"][0]["url"].split("/v/")[0], {"Authorization": f"Bearer {net['token']}", "Content-Type": "application/json"}
        assert json.loads(get(f"{at}/projects/prj_0/components/lamp/properties/colour", mine)[2]) == {"value": {"r": 9}}
        said = get(f"{at}/projects/prj_0/components/lamp/actions/blink", {**mine, "Idempotency-Key": "k"}, b'{"args":{"n":2}}')
        assert json.loads(said[2])["invocation"]["result"] == {"n": 2}
        assert get(f"{at}/projects/prj_0/components/lamp/properties/colour", {"Authorization": "Bearer no"})[0] == 401

        # The Kode Dot starts again, told of the other room, and comes in with its own key and not the account's.
        until(lambda: "its room is another now" in console(s))
        key = next(f for f in tmp_path.rglob("room") if f.is_file()).read_text()
        joined = json.loads(get(f"{at}/networks/join", {"Authorization": f"Bearer {key}"}, b'{"netId":"net_prj_0"}')[2])
        assert joined["brokerUrl"] == "mqtts://net.example:8883" and joined["token"].startswith("room-net_prj_0")
        assert room(s)["app"] and len(dots.joins) == 1          # one way in is enough for all
        assert get(f"{at}/networks/join", {"Authorization": f"Bearer {key}"}, b'{"netId":"net_kode_emu"}')[0] == 404

        # Changed here: it is said, and goes up only when the person says.
        (lamp / "views/panel.html").write_text("<p>two")
        assert room(s)["kode"] == "changed" and len(dots.revisions) == 1
        assert publish(s) is None and room(s)["kode"] == "in"
        assert dots.views["prj_0"]["views/panel.html"] == b"<p>two" and len(dots.projects) == 1
        # And back to this computer.
        ask(s, {"do": "where", "of": "views", "at": "here"})
        assert room(s)["kode"] is None and net_of(s)[1]["netId"] == "net_kode_emu"
    finally:
        s.stop_clean()


async def test_why_it_did_not_go_up_is_said_and_nothing_is_lost_there(exe, fake_emu, dots, lamp, tmp_path):
    s = await start(exe, tmp_path, project=lamp)
    try:
        ask(s, {"do": "where", "of": "views", "at": "kode"})
        # One of its pieces has to be made first; and there is a file that is not the project's.
        assert "kode command" in publish(s)["error"] and not dots.projects
        named(lamp)
        dots.refuse["POST /apply"] = (422, {"error": "plan_invalid", "issues": [{"kind": "view", "file": "views/panel.html", "error": "view_too_large", "detail": "2 MB"}]})
        why = publish(s)
        assert why["of"] == "views" and why["errors"] == [{"file": "views/panel.html", "line": 0, "message": "view_too_large: 2 MB"}]
        assert room(s)["kode"] == "out"
        dots.refuse = {"POST /apply": (403, {"error": "cloud_beta"})}
        assert "invite-only" in publish(s)["error"]
        dots.refuse = {}
        assert publish(s) is None
        # Changed there by another: it is not written over.
        r = dots.revisions[-1]
        dots.blobs["0" * 64] = b""
        dots.revisions.append({**r, "id": "rev_b", "parent": r["id"], "sources": {**r["sources"], "views/panel.html": "0" * 64}})
        (lamp / "views/panel.html").write_text("<p>two")
        assert "this folder doesn't have" in publish(s)["error"] and dots.revisions[-1]["id"] == "rev_b"
        # No way in: the page says why, and does not pretend with a room of here.
        dots.refuse = {"POST /networks/join": (503, {"error": "x"})}
        status, _, html = get(room(s)["views"][0]["url"])
        assert status == 502 and "answering right now" in html
    finally:
        s.stop_clean()


async def test_a_real_kode_is_told_of_the_room_with_a_key_of_its_own(exe, fake_emu, dots, lamp, tmp_path):
    named(lamp)
    app = lamp / ".kode/artifacts/firmware/dimmer/dimmer.bin"
    app.parent.mkdir(parents=True, exist_ok=True)
    app.write_bytes(APP.read_bytes())
    s = await start(exe, tmp_path, project=lamp)
    try:
        # Not in Kode: nothing is written in it.
        assert send(s) is None and not dots.held
        ask(s, {"do": "where", "of": "views", "at": "kode"})
        assert publish(s) is None
        dots.approvals = ["access_denied"]
        assert "approved" in send(s)["text"] and not dots.held["KD-1"] and len(dots.installs) == 1
        dots.approvals = ["authorization_pending", "yes"]
        assert send(s) is None and len(dots.installs) == 2
        assert dots.held["KD-1"] == {"pat": "kode_pat_board_dev1", "name": "ada_s_kode", "n.dimmer": "net_prj_0"}
        # What it has already stays, and nobody is asked twice.
        dots.held["KD-1"].update(name="lab", pat="mine")
        assert send(s) is None and len(dots.boards) == 2
        assert dots.held["KD-1"] == {"pat": "mine", "name": "lab", "n.dimmer": "net_prj_0"}
        everything = console(s) + json.dumps(ask(s)[1])
        assert "kode_pat" not in everything
    finally:
        s.stop_clean()


async def test_a_whole_project_goes_up_as_it_is_once_it_can_be_used(exe, fake_emu, dots, lamp, tmp_path, monkeypatch):
    named(lamp)
    (lamp / ".env").write_text("SECRET=1")
    here = {str(f.relative_to(lamp)) for f in lamp.rglob("*") if f.is_file() and ".kode" not in f.parts} - {".env"}
    s = await start(exe, tmp_path, project=lamp)
    try:
        [p] = ask(s, {"do": "projects"})[1]["here"]
        assert ask(s, {"do": "projects"})[1]["uploads"] is False
        assert ask(s, {"do": "upload", "path": p["path"]})[0] == 501 and not dots.projects
    finally:
        s.stop_clean()
    monkeypatch.setenv("KODE_EMU_UPLOADS", "1")
    s = await start(exe, tmp_path, project=lamp)
    try:
        assert ask(s, {"do": "upload", "path": str(tmp_path)})[0] == 404
        assert ask(s, {"do": "weigh", "path": p["path"]})[1]["hardware"] > 0
        assert ask(s, {"do": "upload", "path": p["path"]})[0] == 200
        until(lambda: not ask(s)[1]["uploading"])
        [r] = dots.revisions
        assert set(r["sources"]) == {f for f in here if not f.endswith(("sdkconfig", ".bin"))}
        assert all(dots.blobs[sha] == (lamp / f).read_bytes() for f, sha in r["sources"].items())
        assert not dots.views and ask(s, {"do": "projects"})[1]["here"][0]["project"] == "prj_0"
    finally:
        s.stop_clean()
