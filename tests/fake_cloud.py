"""A stand-in for Kode's cloud (api.kode.diy): the sign-in that a program on
this computer does, projects, their files by hash, revisions and builds. As
strict as the real one with what it takes, so that kode-emu does not get used
to less."""

import base64
import hashlib
import json
import re
import threading
from email import message_from_bytes
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

SHA = re.compile(r"^[a-f0-9]{64}$")


class Cloud:
    def __init__(self, app: bytes):
        self.app = app                   # what every build comes to
        self.keys, self.codes = {}, {}
        self.projects, self.blobs, self.revisions, self.builds = [], {}, [], []
        self.asked = []                  # "METHOD path", in order
        self.refuse = {}                 # "METHOD /path/end" -> (status, body)
        self.fails = None                # how the next builds end, if not well
        self.steps = ["queued", "compiling"]
        self.kodes = []                  # the account's, as GET /kodes has them
        self.apps = []                   # what was uploaded: its fields, and its `file`
        self.installs = []               # (serial, what)
        self.goes = [{"phase": "sending"}, {"phase": "installing", "pct": 40}, {"done": True, "ok": True}]
        self.hangs = 0                   # so many questions of how a build goes get no answer
        self.pace = 0                    # seconds between an install's lines
        self.closing = threading.Event()
        cloud = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def go(self):
                body = self.rfile.read(int(self.headers.get("content-length") or 0))
                path = urlsplit(self.path).path
                cloud.asked.append(f"{self.command} {path}")
                if self.command == "GET" and "/builds/" in path and cloud.hangs:
                    cloud.hangs -= 1
                    cloud.closing.wait()
                    return
                status, said = cloud.answer(self.command, path, self.headers, body)
                if isinstance(said, list):       # lines, one by one
                    self.send_response(status)
                    self.send_header("content-type", "application/x-ndjson")
                    self.end_headers()
                    for line in said:
                        self.wfile.write(json.dumps(line).encode() + b"\n")
                        self.wfile.flush()
                        cloud.closing.wait(cloud.pace)
                    return
                raw = said if isinstance(said, bytes) else b"" if said is None else json.dumps(said).encode()
                self.send_response(status)
                self.send_header("content-length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            do_GET = do_POST = do_PUT = do_DELETE = go

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.closing.set()
        self.server.shutdown()
        self.server.server_close()

    def approve(self, url: str) -> str:
        """The person presses Approve on the page at @url: where their browser goes next."""
        q = {k: v[0] for k, v in parse_qs(urlsplit(url).query).items()}
        assert len(q["client"]) <= 48 and re.fullmatch(r"[A-Za-z0-9_-]{43}", q["challenge"])
        assert re.fullmatch(r"http://127\.0\.0\.1:\d+/callback", q["redirect"])
        assert re.fullmatch(r"[A-Za-z0-9_-]{16,128}", q["state"])
        code = f"code_{len(self.codes)}"
        self.codes[code] = q
        return f"{q['redirect']}?code={code}&state={q['state']}"

    def key(self, name="Kode Emu"):
        key = f"kode_pat_{len(self.keys)}"
        self.keys[key] = name
        return key

    def answer(self, method, path, headers, body):
        for what, no in self.refuse.items():
            m, end = what.split()
            if m == method and path.endswith(end):
                return no
        if (method, path) == ("POST", "/auth/cli/exchange"):
            j = json.loads(body)
            q = self.codes.pop(j["code"], None)
            proof = base64.urlsafe_b64encode(hashlib.sha256(j["verifier"].encode()).digest()).rstrip(b"=").decode()
            if not q or q["challenge"] != proof or q["redirect"] != j["redirect"]:
                return 400, {"error": "invalid_grant"}
            return 200, {"key": self.key(q["client"]), "keyId": "k", "name": q["client"], "scopes": []}
        key = (headers.get("authorization") or "").removeprefix("Bearer ")
        if key not in self.keys:
            return 401, {"error": "unauthorized"}
        if path == "/auth/key":
            if method == "DELETE":
                del self.keys[key]
                return 204, None
            return 200, {"key": {}, "user": {"id": "u", "username": "ada", "displayName": "Ada Lovelace"}}
        if (method, path) == ("GET", "/projects/mine"):
            return 200, {"projects": self.projects}
        if (method, path) == ("POST", "/projects"):
            j = json.loads(body)
            if not re.fullmatch(r"[a-z0-9][a-z0-9._-]*", j["slug"]) or not 0 < len(j["label"]) <= 60:
                return 400, {"error": "invalid"}
            if any(p["slug"] == j["slug"] for p in self.projects):
                return 409, {"error": "slug_taken"}
            p = {"id": f"prj_{len(self.projects)}", "role": "owner", **j}
            self.projects.append(p)
            return 201, {"project": p}
        if (method, path) == ("GET", "/kodes"):
            return 200, {"kodes": self.kodes}
        if (method, path) == ("GET", "/apps/mine"):
            return 200, {"apps": [{k: v for k, v in a.items() if k != "file"} for a in self.apps]}
        if (method, path) == ("POST", "/apps/upload"):
            return self.upload(headers, body)
        if m := re.fullmatch(r"/builds/(\w+)/link", path):
            assert method == "POST" and any(b["id"] == m[1] and b["status"] == "succeeded" for b in self.builds)
            return 200, {"url": f"https://api.kode.diy/builds/dl/{m[1]:_<32}", "identity": {"project": "dimmer", "name": "Dimmer"}}
        if m := re.fullmatch(r"/kodes/([\w-]+)/install", path):
            what = json.loads(body)
            if not any(k["serial"] == m[1] for k in self.kodes):
                return 404, {"error": "not_found"}
            if "url" not in what and not any(a["id"] == what["appId"] for a in self.apps):
                return 404, {"error": "app_not_found"}
            assert headers["accept"] == "application/x-ndjson"
            self.installs.append((m[1], what))
            return 200, list(self.goes)
        _, _, project, *rest = path.split("/")
        if not any(p["id"] == project for p in self.projects):
            return 404, {"error": "not_found"}
        return self.inside(method, project, rest, body)

    def upload(self, headers, body):
        """Over a draft of the same slug, or a new app; on a published one it would go to the reviewers."""
        m = message_from_bytes(b"content-type: " + headers["content-type"].encode() + b"\r\n\r\n" + body)
        parts = {p.get_param("name", header="content-disposition"): p.get_payload(decode=True) for p in m.get_payload()}
        a = {k: v.decode() for k, v in parts.items() if k != "file"} | {"file": parts["file"], "submission": None}
        if not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", a["slug"]) or len(a["slug"]) > 64 or not (a["name"] and a["version"]) or a["category"] != "maker":
            return 400, {"error": "invalid"}
        old = next((o for o in self.apps if o["slug"] == a["slug"]), None)
        assert old is None or old["status"] == "draft", "a published app was written over"
        if old:
            old.update(a)
            return 200, {"id": old["id"], "created": False}
        self.apps.append({**a, "id": f"app_{len(self.apps)}"})
        return 201, {"id": self.apps[-1]["id"], "created": True}

    def inside(self, method, project, rest, body):
        mine = [r for r in self.revisions if r["project"] == project]
        if rest == ["blobs", "missing"]:
            return 200, {"missing": [s for s in json.loads(body)["sha256"] if s not in self.blobs]}
        if rest[0] == "blobs" and method == "PUT":
            if hashlib.sha256(body).hexdigest() != rest[1]:
                return 400, {"error": "hash_mismatch"}
            self.blobs[rest[1]] = body
            return 201, {}
        if rest[0] == "revisions" and method == "GET":
            r = mine[-1:] if rest[1] == "head" else [r for r in mine if r["id"] == rest[1]]
            return (200, {"revision": r[0]}) if r else (404, {"error": "not_found"})
        if rest == ["revisions"]:
            j = json.loads(body)
            if j["parent"] != (mine[-1]["id"] if mine else None):
                return 409, {"error": "head_moved"}
            if "blueprint.json" not in j["sources"] or not all(SHA.match(s) and s in self.blobs for s in j["sources"].values()):
                return 422, {"error": "invalid_revision"}
            self.revisions.append({"id": f"rev_{len(self.revisions)}", "project": project, **j})
            return 201, {"revision": self.revisions[-1]}
        builds = [b for b in self.builds if b["project"] == project]
        if rest == ["builds"] and method == "GET":
            return 200, {"builds": builds}
        if rest == ["builds"]:
            j = json.loads(body)
            b = {"id": f"bld_{len(self.builds)}", "project": project, "path": j["path"], "revisionId": j["revision"],
                 "status": "queued", "position": 1, "left": list(self.steps)}
            self.builds.append(b)
            return 202, {"build": b}
        b = next(b for b in builds if b["id"] == rest[1])
        if rest[2:] == ["artifact"]:
            return 200, self.app
        if b["left"]:
            b["status"] = b["left"].pop(0)
        elif self.fails:
            b.update(status="failed", **self.fails)
        else:
            b.update(status="succeeded", artifact={"name": "app.bin", "bytes": len(self.app), "sha256": hashlib.sha256(self.app).hexdigest()})
        return 200, {"build": b}
