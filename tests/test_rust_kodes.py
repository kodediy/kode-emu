"""The open app into the person's own Kode, over the air, against a stand-in
for Kode's cloud (fake_cloud.py): which Kodes are said to be there, how the
app gets to the cloud, how its going is told and why it does not arrive."""

import shutil
import struct
import urllib.error
import urllib.request
from pathlib import Path
from urllib.parse import quote

import pytest

from sim import start
from test_rust_cloud import APP, ask, cloud, compiled, inside, project, until  # noqa: F401

DOT = {"serial": "KD-1", "name": "Ada's Kode", "claimedAt": "2026-12-01T10:00:00.000Z", "lastConnectedAt": "2026-12-30T10:00:00.000Z", "online": True, "app": None, "version": "0.1.6", "os": None}


def went(s):
    k = ask(s)[1]["kode"]
    return k if k and "failed" in k else None


def send(s, serial="KD-1"):
    assert ask(s, {"do": "send", "serial": serial})[0] == 200
    return until(lambda: went(s))["failed"]


@pytest.fixture
def dots(inside, tmp_path, monkeypatch):
    """Two Kodes in the account; and a kodeOS to put the app in here, with none asked of GitHub."""
    flash = tmp_path / "tools/kodeos/v0.0.1/flash.bin"
    flash.parent.mkdir(parents=True)
    table = struct.pack("<2sBBII16sI", b"\xaa\x50", 1, 0x41, 0x1A00000, 0x600000, b"app_pending", 0)
    flash.write_bytes((b"\xff" * 0x8000 + table).ljust(32 << 20, b"\xff"))
    monkeypatch.setenv("KODE_EMU_TOOLS", str(tmp_path / "tools"))
    monkeypatch.setenv("https_proxy", "http://127.0.0.1:9")
    monkeypatch.setenv("HTTPS_PROXY", "http://127.0.0.1:9")
    inside.kodes = [DOT, {**DOT, "serial": "KD-2", "name": None, "lastConnectedAt": None, "online": False}]
    return inside


async def test_an_app_by_itself_goes_as_a_private_draft_and_its_going_is_told(exe, fake_emu, dots, tmp_path):
    app = tmp_path / 'my "best"; app.bin'
    shutil.copy(APP, app)
    s = await start(exe, tmp_path, project=f"--app={app}")
    try:
        assert ask(s, {"do": "kodes"})[1]["kodes"] == [
            {"serial": "KD-1", "name": "Ada's Kode", "online": True, "seen": "2026-12-30T10:00:00.000Z"},
            {"serial": "KD-2", "name": None, "online": False, "seen": None}]
        dots.pace = 0.4
        assert ask(s, {"do": "send", "serial": "KD-1"})[0] == 200
        assert until(lambda: ask(s)[1]["kode"].get("pct")) == 40
        assert ask(s, {"do": "send", "serial": "KD-1"})[0] == 409          # one at a time
        assert until(lambda: went(s)) == {"serial": "KD-1", "failed": None}
        [a] = dots.apps
        assert a["file"] == APP.read_bytes() and (a["slug"], a["name"], a["status"]) == ("kode-emu-dimmer", "Dimmer", "draft")
        assert dots.installs == [("KD-1", {"appId": "app_0"})]
        # Again: the same draft, and not one more in the account.
        assert send(s) is None and len(dots.apps) == 1
    finally:
        s.stop_clean()


async def test_an_app_the_person_published_is_never_written_over(exe, fake_emu, dots, tmp_path):
    sent = {"submission": {"status": "pending"}, "status": "draft"}
    dots.apps = [{"id": "app_0", "slug": "kode-emu-dimmer", "status": "published", "submission": None, "file": b"theirs"},
                 {"id": "app_1", "slug": "kode-emu-dimmer-2", "file": b"theirs", **sent}]
    s = await start(exe, tmp_path, project=f"--app={APP}")
    try:
        assert send(s) is None
        assert [a["file"] for a in dots.apps[:2]] == [b"theirs"] * 2 and dots.apps[2]["slug"] == "kode-emu-dimmer-3"
        assert dots.installs == [("KD-1", {"appId": "app_2"})]
    finally:
        s.stop_clean()


async def test_what_the_cloud_compiled_goes_from_there_and_leaves_no_draft(exe, fake_emu, dots, project, tmp_path):
    assert compiled(exe, project).returncode == 0
    s = await start(exe, tmp_path, project=project)
    try:
        assert send(s) is None
        assert dots.apps == [] and dots.installs[0][1]["url"].startswith("https://api.kode.diy/builds/dl/bld_0")
        assert dots.installs[0][1]["identity"]["name"] == "Dimmer"
        # Compiled here since: not that build any more. It goes as any other.
        dots.builds[0]["artifact"]["sha256"] = "0" * 64
        assert send(s) is None and len(dots.apps) == 1
    finally:
        s.stop_clean()


async def test_why_it_does_not_arrive_is_said(exe, fake_emu, dots, tmp_path):
    s = await start(exe, tmp_path, project=f"--app={APP}")
    try:
        for last, why in [
            ([{"done": True, "ok": False, "reason": "KD-1 is busy — try again in a moment"}], "is busy"),
            ([{"done": True, "ok": False, "reason": "broker_unreachable"}], "didn't answer"),
            (
                [{"done": True, "ok": False, "reason": "KD-1 refused the install (timeout waiting for the board to close the command)"}],
                "may still be installing",
            ),
            ([], "connection was cut"),                                    # no last word: nobody knows
        ]:
            dots.goes = [{"phase": "sending"}, *last]
            assert why in send(s)["text"]
        assert "isn't in your account" in send(s, "KD-9")["text"]
        dots.refuse["POST /install"] = (409, {"error": "usb_only"})
        assert "too big" in send(s)["text"]
        dots.refuse["GET /kodes"] = (403, {"error": "insufficient-scope"})
        status, no = ask(s, {"do": "kodes"})
        assert status == 422 and "sign in again" in no["error"]
    finally:
        s.stop_clean()


async def test_the_persons_projects_here_and_in_the_account(exe, fake_emu, dots, project, tmp_path):
    assert compiled(exe, project).returncode == 0
    dots.projects.append({"id": "prj_web", "slug": "web", "label": "Only there", "role": "owner", "thumbnail": None})
    s = await start(exe, tmp_path, project=project)
    try:
        # At once, before anything is asked of the account: what is here, and that its own are not known yet.
        dots.asked.clear()
        r = ask(s, {"do": "projects", "known": True})[1]
        assert len(r["here"]) == 1 and r["account"] is None and "GET /projects/mine" not in dots.asked
        code, r = ask(s, {"do": "projects"})
        assert code == 200 and [p["title"] for p in r["account"]] == ["Dimmer", "Only there"]
        [p] = r["here"]
        assert (p["title"], p["project"], Path(p["path"])) == ("Dimmer", "prj_0", project.resolve())
        # The account does not answer: those here are listed all the same.
        dots.refuse["GET /projects/mine"] = (500, {})
        r = ask(s, {"do": "projects"})[1]
        assert len(r["here"]) == 1 and r["account"] == [] and r["wrong"]
        # Those of the last time are still known.
        assert [p["title"] for p in ask(s, {"do": "projects", "known": True})[1]["account"]] == ["Dimmer", "Only there"]
        # How it looks is kept for the list, and only a picture is.
        at = f"{s.url}api/picture"
        jpg = b"\xff\xd8 a picture"
        urllib.request.urlopen(urllib.request.Request(at, jpg))
        assert urllib.request.urlopen(f"{at}?path={quote(p['path'])}").read() == jpg
        with pytest.raises(urllib.error.HTTPError):
            urllib.request.urlopen(urllib.request.Request(at, b"<html>"))
        # What is no longer there is not listed.
        shutil.rmtree(project)
        assert ask(s, {"do": "projects"})[1]["here"] == []
        # Signed out, nothing of the account stays.
        assert ask(s, {"do": "leave"})[0] == 200
        assert ask(s, {"do": "projects", "known": True})[1]["account"] == []
        assert not list(tmp_path.rglob("account-projects.json"))
    finally:
        s.stop_clean()
