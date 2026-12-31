"""`kode-emu update` makes the newest app out of the one there is and the parts
that changed, as tools/make_feed.mjs leaves them for a release. The app here is
a small one, whose programs are scripts; the packages, the key and the signature
are as the real ones."""

import http.server
import json
import os
import shutil
import subprocess
import threading
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parent.parent
CLI = ["npx", "--yes", "@tauri-apps/cli@2.13.1", "signer"]
pytestmark = pytest.mark.skipif(shutil.which("node") is None, reason="no node, which makes the feed")


def write(app, path, text, runs=False):
    at = app / "Contents" / path
    at.parent.mkdir(parents=True, exist_ok=True)
    at.write_bytes(text if isinstance(text, bytes) else text.encode())
    at.chmod(0o755 if runs else 0o644)


def an_app(at, version, cad="cad 1", ui="the page"):
    says = "#!/bin/sh\n# {}\necho {}\n"
    for program in ("kode-emu", "kode-emu-app"):
        write(at, f"MacOS/{program}", says.format(version, version), True)
    write(at, "MacOS/solidcraft-cli", says.format(cad, cad), True)
    write(at, "MacOS/kelvin", says.format("pcb", "pcb"), True)
    write(at, "Info.plist", version)
    write(at, "Resources/ui/index.html", ui)
    write(at, "Resources/web/a model.glb", "a model")
    write(at, "Resources/pcb/libraries.tar.xz", os.urandom(300_000) if at.name == "new" else b"")
    return at


def files(app):
    return {p.relative_to(app): (p.read_bytes(), p.stat().st_mode & 0o111 != 0) for p in app.rglob("*") if p.is_file()}


@pytest.fixture(scope="module")
def keys(tmp_path_factory):
    d = tmp_path_factory.mktemp("keys")
    for k in ("ours", "strange"):
        subprocess.run([*CLI, "generate", "--ci", "-p", "", "-w", d / k], check=True, capture_output=True)
    return d


class There:
    """A server with the feed, and the app that asks it."""

    def __init__(self, exe, keys, tmp):
        self.exe, self.keys, self.tmp = exe, keys, tmp
        self.out, self.folder = tmp / "feed", tmp / "cache" / "update"
        self.old = an_app(tmp / "old", "1.0.0-alpha.9")
        self.asked, self.cut, self.ranges = [], None, True
        me = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                name = self.path[1:]
                me.asked.append(name)
                if not (me.out / name).is_file():
                    return self.send_error(404)
                body, since = (me.out / name).read_bytes(), 0
                asked = self.headers.get("Range")
                if asked and me.ranges:
                    since = int(asked.removeprefix("bytes=").rstrip("-"))
                    self.send_response(206)
                    self.send_header("Content-Range", f"bytes {since}-{len(body) - 1}/{len(body)}")
                    me.asked[-1] += f" from {since}"
                else:
                    self.send_response(200)
                body = body[since:]
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body[: me.cut] if name.endswith(".xz") else body)

            def log_message(self, *_):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}"

    def release(self, app, version, key="ours"):
        env = {**os.environ, "TAURI_SIGNING_PRIVATE_KEY": (self.keys / key).read_text(),
               "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": ""}
        subprocess.run(["node", REPO / "tools/make_feed.mjs", app, version, self.url, self.out],
                       check=True, env=env, capture_output=True)

    def update(self, *more, feed=True):
        self.asked.clear()
        args = ["--feed", f"{self.url}/latest.json"] if feed else []
        done = subprocess.run(
            [self.exe, "update", *args, "--key", (self.keys / "ours.pub").read_text().strip(), "--app", self.old,
             "--now", "1.0.0-alpha.9", "--folder", self.folder, *more], capture_output=True, text=True, timeout=60)
        self.said = done.stderr
        return done.stdout.strip() if done.returncode == 0 else None

    def new_one(self, version="1.0.0-alpha.10", **how):
        new = an_app(self.tmp / "new", version, **how)
        # What did not change is the same.
        shutil.copy2(self.old / "Contents/Resources/pcb/libraries.tar.xz", new / "Contents/Resources/pcb/libraries.tar.xz")
        return new


@pytest.fixture
def there(exe, keys, tmp_path):
    t = There(exe, keys, tmp_path)
    yield t
    t.server.shutdown()


def packs(there):
    return [a.removeprefix("Kode-Emu-").removesuffix(".tar.xz") for a in there.asked if a != "latest.json"]


def test_only_the_parts_that_changed_come(there):
    new = there.new_one()
    there.release(new, "1.0.0-alpha.10")
    assert there.update() == "1.0.0-alpha.10", there.said
    assert packs(there) == ["program"]
    assert files(there.folder / "new") == files(new)
    # It is here already: nothing is brought again.
    assert there.update() == "1.0.0-alpha.10" and packs(there) == []
    assert there.update(feed=False) == "1.0.0-alpha.10"
    assert sorted(p.name for p in there.folder.iterdir()) == ["latest.json", "lock", "new"]


def test_a_new_engine_comes_with_the_program_and_nothing_else(there):
    new = there.new_one(cad="cad 2")
    there.release(new, "1.0.0-alpha.10")
    assert there.update() == "1.0.0-alpha.10", there.said
    assert packs(there) == ["cad", "program"]
    assert files(there.folder / "new") == files(new)


def test_what_is_not_newer_or_is_in_place_or_did_not_open_is_left(there):
    there.release(there.new_one(), "1.0.0-alpha.9")
    assert there.update() == "" and packs(there) == []
    there.release(there.new_one("1.0.0-alpha.10"), "1.0.0-alpha.10")
    assert there.update("--but", "1.0.0-alpha.10") == "" and packs(there) == []
    # Another window has put it in place under this one.
    there.old = there.tmp / "new"
    assert there.update() == "" and packs(there) == []


def test_an_app_that_was_changed_is_made_good(there):
    new = there.new_one()
    there.release(new, "1.0.0-alpha.10")
    write(there.old, "MacOS/kelvin", "broken", True)
    write(there.old, "Resources/ui/left over.js", "from another time")
    assert there.update() == "1.0.0-alpha.10", there.said
    assert sorted(packs(there)) == ["pcb", "program"]
    assert files(there.folder / "new") == files(new)


@pytest.mark.parametrize("ranges", [True, False])
def test_one_that_was_cut_goes_on(there, ranges):
    new = there.new_one(ui=os.urandom(200_000))
    there.release(new, "1.0.0-alpha.10")
    there.cut, there.ranges = 50_000, ranges
    assert there.update() is None
    assert not (there.folder / "new").exists()
    there.cut = None
    assert there.update() == "1.0.0-alpha.10", there.said
    assert ("Kode-Emu-program.tar.xz from 50000" in there.asked) == ranges, there.asked
    assert files(there.folder / "new") == files(new)


def test_with_no_one_to_answer_nothing_changes(there):
    there.release(there.new_one(), "1.0.0-alpha.10")
    assert there.update() == "1.0.0-alpha.10"
    (there.out / "latest.json").unlink()
    assert there.update() is None
    assert there.update(feed=False) == "1.0.0-alpha.10"      # what was ready still is


def test_what_is_not_to_be_trusted_is_refused(there):
    new = there.new_one()
    there.release(new, "1.0.0-alpha.10", key="strange")
    assert there.update() is None and "not to be trusted" in there.said and packs(there) == []

    there.release(new, "1.0.0-alpha.10")
    feed = json.loads((there.out / "latest.json").read_text())
    (there.out / "latest.json").write_text(json.dumps({**feed, "signed": feed["signed"].replace("alpha.10", "alpha.11")}))
    assert there.update() is None and "not to be trusted" in there.said

    there.release(new, "1.0.0-alpha.10")
    pack = there.out / "Kode-Emu-program.tar.xz"
    b = bytearray(pack.read_bytes())
    b[len(b) // 2] ^= 1
    pack.write_bytes(b)
    assert there.update() is None and "not as it was signed" in there.said
    assert sorted(p.name for p in there.folder.iterdir()) == ["lock"]


def test_a_path_out_of_the_app_is_refused(there):
    new = there.new_one()
    there.release(new, "1.0.0-alpha.10")
    signed = json.loads(json.loads((there.out / "latest.json").read_text())["signed"])
    signed["parts"][0]["files"][0]["path"] = "../../out"
    said = there.tmp / "said"
    said.write_text(json.dumps(signed))
    env = {**os.environ, "TAURI_SIGNING_PRIVATE_KEY": (there.keys / "ours").read_text(), "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": ""}
    subprocess.run([*CLI, "sign", said], check=True, env=env, capture_output=True)
    (there.out / "latest.json").write_text(json.dumps(
        {"signed": said.read_text(), "signature": Path(f"{said}.sig").read_text()}))
    assert there.update() is None and "not to be trusted" in there.said


def test_one_changed_while_it_waited_is_not_put_in_place(there):
    there.release(there.new_one(), "1.0.0-alpha.10")
    assert there.update() == "1.0.0-alpha.10"
    write(there.folder / "new", "Resources/ui/more.js", "not signed")
    assert there.update(feed=False) is None and "was not signed" in there.said
    write(there.folder / "new", "MacOS/kode-emu", "#!/bin/sh\n", True)
    assert there.update(feed=False) is None
    assert there.update() == "1.0.0-alpha.10"                # and it is made again
    assert there.update(feed=False) == "1.0.0-alpha.10"


def test_one_that_this_computer_does_not_start_is_left(there):
    new = there.new_one()
    write(new, "MacOS/kelvin", "#!/bin/sh\nexit 3\n", True)
    there.release(new, "1.0.0-alpha.10")
    assert there.update() is None and "kelvin does not start on this computer" in there.said
    assert not (there.folder / "new").exists()
