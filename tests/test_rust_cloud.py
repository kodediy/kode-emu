"""Compiling in Kode's cloud, in the person's own account, against a stand-in
for it (fake_cloud.py): the sign-in through the browser, what is sent, what
comes back and how it is said when it fails."""

import json
import shutil
import stat
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path

import pytest

from fake_cloud import Cloud
from sim import start

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "examples/dimmer/.kode/artifacts/firmware/dimmer/dimmer.bin"


@pytest.fixture
def cloud(tmp_path, monkeypatch):
    """The cloud, and a home of its own for the key."""
    c = Cloud(APP.read_bytes())
    home = tmp_path / "home"
    home.mkdir()
    monkeypatch.setenv("HOME", str(home))
    monkeypatch.setenv("KODE_API_URL", c.url)
    monkeypatch.setenv("KODE_APPS_URL", "https://app.example")
    c.kept = home / ".config/kode-emu/account.json"
    yield c
    c.close()


@pytest.fixture
def inside(cloud):
    """Signed in already."""
    cloud.kept.parent.mkdir(parents=True)
    cloud.kept.write_text(json.dumps({"key": cloud.key(), "name": "Ada Lovelace", "username": "ada"}))
    return cloud


@pytest.fixture
def project(tmp_path):
    to = tmp_path / "lamp"
    shutil.copytree(ROOT / "examples/dimmer", to, ignore=shutil.ignore_patterns(".kode", "build"))
    return to


def compiled(exe, project, *args):
    return subprocess.run([exe, "compile", project, *args], capture_output=True, text=True, timeout=60)


def ask(s, what=None):
    """GET or POST /api/cloud: its status and what it says."""
    r = urllib.request.Request(f"{s.url}api/cloud", json.dumps(what).encode() if what else None, {"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(r) as a:
            return a.status, json.load(a)
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


def until(is_, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        if got := is_():
            return got
        time.sleep(0.05)
    raise AssertionError("it did not come")


def test_the_app_comes_back_compiled_and_only_it_goes_up(exe, inside, project):
    (project / "firmware/dimmer/.env").write_text("SECRET=1")
    (project / "firmware/dimmer/sdkconfig").write_text("made")
    r = compiled(exe, project)
    assert r.returncode == 0, r.stderr
    app = project / ".kode/artifacts/firmware/dimmer/dimmer.bin"
    assert Path(r.stdout.strip()) == app.resolve() and app.read_bytes() == APP.read_bytes()
    sent = set(inside.revisions[0]["sources"])
    here = {str(f.relative_to(project)) for f in (project / "firmware").rglob("*") if f.is_file()}
    assert sent == here - {"firmware/dimmer/.env", "firmware/dimmer/sdkconfig"} | {"blueprint.json"}
    assert inside.projects[0]["label"] == "Dimmer"
    assert json.loads((project / ".kode/head").read_text()) == {"projectId": "prj_0", "revision": "rev_0"}


def test_the_same_app_is_not_paid_for_twice_and_a_change_is_compiled(exe, inside, project):
    assert compiled(exe, project).returncode == compiled(exe, project).returncode == 0
    assert len(inside.builds) == len(inside.revisions) == 1
    main = next((project / "firmware/dimmer/main").glob("*.c"))
    main.write_text(main.read_text() + "\n// more\n")
    before = len(inside.blobs)
    assert compiled(exe, project).returncode == 0
    assert (len(inside.projects), len(inside.builds), len(inside.blobs) - before) == (1, 2, 1)


def test_what_the_project_has_in_the_account_stays(exe, inside, project):
    assert compiled(exe, project).returncode == 0
    other = "0" * 64
    inside.blobs[other] = b""
    r = inside.revisions[-1]
    inside.revisions.append({**r, "id": "rev_web", "parent": r["id"], "sources": {**r["sources"], "functions/a.ts": other}})
    (project / "firmware/dimmer/CMakeLists.txt").open("a").write("# more\n")
    assert compiled(exe, project).returncode == 0
    assert inside.revisions[-1]["sources"]["functions/a.ts"] == other
    # The app changed there and here: neither is lost.
    r = inside.revisions[-1]
    inside.revisions.append({**r, "id": "rev_b", "parent": r["id"], "sources": {**r["sources"], "firmware/dimmer/CMakeLists.txt": other}})
    no = compiled(exe, project)
    assert no.returncode == 1 and "that this folder doesn't have" in no.stderr
    assert inside.revisions[-1]["id"] == "rev_b"


def test_another_project_of_the_same_name_is_left_alone(exe, inside, project):
    inside.projects.append({"id": "prj_x", "slug": "dimmer", "label": "Mine", "role": "owner"})
    assert compiled(exe, project).returncode == 0
    assert [p["slug"] for p in inside.projects] == ["dimmer", "dimmer-2"]
    assert all(r["project"] == "prj_1" for r in inside.revisions)


def test_its_errors_are_said_with_their_file_and_line(exe, inside, project):
    main = next((project / "firmware/dimmer/main").glob("*.c")).name
    inside.fails = {"error": "compile_error", "log": "ninja: build stopped", "errors": [
        {"file": f"../..main/{main}", "line": 12, "col": 3, "message": "expected ';'"}]}
    r = compiled(exe, project)
    assert r.returncode == 1
    said = json.loads(r.stderr[r.stderr.index("{"):])
    assert said["error"] == "The app has an error" and said["log"] == "ninja: build stopped"
    assert said["errors"] == [{"file": f"firmware/dimmer/main/{main}", "line": 12, "message": "expected ';'"}]
    assert not (project / ".kode/artifacts").exists()


@pytest.mark.parametrize("no, why", [
    ((403, {"error": "cloud_beta"}), "invite-only"),
    ((402, {"error": "build_no_koins"}), "no usage left"),
    ((503, {"error": "builder_busy"}), "is busy"),
    ((422, {"error": "firmware_invalid", "reasons": [{"code": "no_icon", "path": "firmware/dimmer/appdata"}]}), "no_icon"),
])
def test_the_clouds_no_is_said_in_words(exe, inside, project, no, why):
    inside.refuse["POST /builds"] = no
    r = compiled(exe, project)
    assert r.returncode == 1 and why in r.stderr


def test_an_answer_that_never_comes_is_asked_for_again(exe, inside, project):
    """As when the network goes to sleep: the build is paid for, and is not lost nor waited for minutes."""
    inside.hangs = 1
    began = time.time()
    r = compiled(exe, project)
    assert r.returncode == 0, r.stderr
    assert inside.hangs == 0 and 15 < time.time() - began < 40


def test_nobody_signed_in_or_a_key_that_was_ended(exe, cloud, project):
    r = compiled(exe, project)
    assert r.returncode == 1 and "Sign in to your Kode account" in r.stderr and "sending" not in r.stderr and cloud.asked == []
    cloud.kept.parent.mkdir(parents=True)
    cloud.kept.write_text(json.dumps({"key": "ended", "name": "Ada"}))
    r = compiled(exe, project)
    assert r.returncode == 1 and "Sign in to your Kode account" in r.stderr and not cloud.kept.exists()


async def test_signing_in_through_the_browser_and_out(exe, fake_emu, cloud, tmp_path):
    s = await start(exe, tmp_path)
    try:
        assert ask(s)[1]["account"] is None
        url = ask(s, {"do": "enter"})[1]["url"]
        assert url.startswith("https://app.example/token/authorize?") and ask(s)[1]["entering"] == url
        back = cloud.approve(url)
        # Another page that knows the port gets nowhere: it does not know the secret.
        with pytest.raises(urllib.error.HTTPError):
            urllib.request.urlopen(back.split("&state=")[0] + "&state=guessed")
        assert ask(s)[1]["entering"]
        assert b"Kode Emu" in urllib.request.urlopen(back).read()
        is_ = until(lambda: (a := ask(s)[1])["account"] and a)
        assert is_["account"] == {"name": "Ada Lovelace", "username": "ada"} and not is_["entering"]
        assert "kode_pat" not in json.dumps(is_)          # the key is never the page's
        assert stat.S_IMODE(cloud.kept.stat().st_mode) == 0o600
        assert ask(s, {"do": "leave"})[0] == 200
        assert cloud.keys == {} and not cloud.kept.exists() and ask(s)[1]["account"] is None
    finally:
        s.stop_clean()


async def test_a_no_in_the_browser_and_a_change_of_mind(exe, fake_emu, cloud, tmp_path):
    s = await start(exe, tmp_path)
    try:
        url = ask(s, {"do": "enter"})[1]["url"]
        back = cloud.approve(url)
        urllib.request.urlopen(back.split("?")[0] + "?error=access_denied&state=" + back.split("&state=")[1]).read()
        failed = until(lambda: ask(s)[1]["failed"])
        assert failed["of"] == "account" and "approved in" in failed["error"]
        ask(s, {"do": "heard"})
        assert ask(s)[1]["failed"] is None
        ask(s, {"do": "enter"})
        ask(s, {"do": "cancel"})
        assert (ask(s)[1]["entering"], cloud.keys) == (None, {})
    finally:
        s.stop_clean()


async def test_the_plan_is_said_once_the_cloud_says_it(exe, fake_emu, inside, tmp_path):
    s = await start(exe, tmp_path)
    try:
        # As it is today: a key is not told, and that ends nobody's session.
        assert ask(s, {"do": "plan"}) == (200, {"ok": True, "month": None})
        assert inside.kept.exists() and ask(s)[1]["account"]["username"] == "ada"
        inside.month = {"tier": "maker", "usedPct": 36, "now": "2027-01-04T10:00:00.000Z", "from": "2026-12-14T00:00:00.000Z",
                        "parts": {"kody": 22, "builds": 10, "running": 3, "storage": 1}, "builds": {"count": 14, "pct": 10},
                        "kody": [{"title": "A chat of mine", "pct": 5}]}
        month = ask(s, {"do": "plan"})[1]["month"]
        assert month["usedPct"] == 36 and month["parts"]["kody"] == 22 and "chat of mine" not in json.dumps(month)
        inside.month = {"usedPct": 36}          # another shape: no figure is made up
        assert ask(s, {"do": "plan"})[1]["month"] is None
    finally:
        s.stop_clean()


async def test_another_sites_page_cannot_ask_for_it(exe, fake_emu, inside, tmp_path):
    s = await start(exe, tmp_path)
    try:
        r = urllib.request.Request(f"{s.url}api/cloud", b'{"do": "leave"}', {"Content-Type": "application/json", "Origin": "https://evil.example"})
        with pytest.raises(urllib.error.HTTPError) as no:
            urllib.request.urlopen(r)
        assert no.value.code == 403 and inside.kept.exists()
    finally:
        s.stop_clean()


# ---- On this computer ----

@pytest.fixture
def idf(cloud, tmp_path, monkeypatch):
    """A stand-in for ESP-IDF: it compiles to the same app, or fails as gcc does where a source says BROKEN."""
    at = tmp_path / "esp-idf"
    (at / "bin").mkdir(parents=True)
    (at / "export.sh").write_text(f'export PATH="{at}/bin:$PATH"\n')
    (at / "bin/idf.py").write_text(f"""#!/usr/bin/env python3
import json, pathlib, sys
src, out = (pathlib.Path(sys.argv[sys.argv.index(f) + 1]) for f in ("-C", "-B"))
for f in sorted(src.rglob("*.c")):
    for n, line in enumerate(f.read_text().splitlines(), 1):
        if "BROKEN" in line:
            print(f"\\x1b[01m\\x1b[K{{f}}:{{n}}:1:\\x1b[m\\x1b[K \\x1b[01;31m\\x1b[Kerror: \\x1b[m\\x1b[Kunknown type name 'BROKEN'")
            sys.exit("ninja: build stopped")
out.mkdir(exist_ok=True)
(out / "app.bin").write_bytes(pathlib.Path({str(APP)!r}).read_bytes())
(out / "project_description.json").write_text(json.dumps({{"app_bin": "app.bin", "app_elf": "app.elf"}}))
(out / "flasher_args.json").write_text(json.dumps({{"flash_files": {{"0x2000": "bootloader/bootloader.bin"}}}}))
""")
    (at / "bin/idf.py").chmod(0o755)
    monkeypatch.setenv("IDF_PATH", str(at))
    monkeypatch.setenv("KODE_EMU_CACHE", str(tmp_path / "cache"))
    return at


def files(project):
    return {str(f.relative_to(project)) for f in project.rglob("*") if f.is_file()}


def test_with_esp_idf_it_is_compiled_here_and_nothing_goes_up(exe, inside, idf, project):
    before = files(project)
    r = compiled(exe, project)
    assert r.returncode == 0, r.stderr
    app = project / ".kode/artifacts/firmware/dimmer/dimmer.bin"
    assert Path(r.stdout.strip()) == app.resolve() and app.read_bytes() == APP.read_bytes()
    assert inside.asked == [] and files(project) == before | {str(app.relative_to(project))}


def test_an_error_here_is_said_with_its_file_and_line_too(exe, inside, idf, project):
    main = next((project / "firmware/dimmer/main").glob("*.c"))
    main.write_text("BROKEN x;\n" + main.read_text())
    r = compiled(exe, project)
    said = json.loads(r.stderr[r.stderr.index("{"):])
    assert r.returncode == 1 and said["error"] == "The app has an error" and "\x1b" not in said["log"]
    assert said["errors"] == [{"file": f"firmware/dimmer/main/{main.name}", "line": 1, "message": "unknown type name 'BROKEN'"}]
    assert not (project / ".kode/artifacts").exists() and inside.asked == []


async def test_where_to_compile_is_the_persons_choice(exe, fake_emu, inside, idf, project, tmp_path, monkeypatch):
    s = await start(exe, tmp_path)
    try:
        assert ask(s)[1]["compiles"] == {"at": "here", "idf": "6.1"}
        assert ask(s, {"do": "where", "at": "moon"})[0] != 200
        assert ask(s, {"do": "where", "at": "kode"})[0] == 200
        assert ask(s)[1]["compiles"]["at"] == "kode"
        assert compiled(exe, project).returncode == 0 and len(inside.builds) == 1
        # Chosen, and no ESP-IDF: their plan is not spent instead.
        assert ask(s, {"do": "where", "at": "here"})[0] == 200
        monkeypatch.delenv("IDF_PATH")
        (project / "firmware/dimmer/CMakeLists.txt").open("a").write("# more\n")
        r = compiled(exe, project)
        assert r.returncode == 1 and "isn't installed on it yet" in r.stderr and len(inside.builds) == 1
    finally:
        s.stop_clean()
