//! The person's own Kodes: which ones their account has, and an app into one
//! of them over the air, `POST /kodes/SERIAL/install` of api.kode.diy.
//!
//! A Kode downloads the app itself, from the cloud. One that Kode's cloud
//! compiled is there already and goes by a link to its build. Any other is
//! kept first in the person's account as a private draft, which is what the
//! `kode` CLI does too; a draft of Kode Emu's own, never an app they made there.
//!
//! An app whose views and data are in Kode (views.rs) finds its room by itself:
//! the Kode is told of it first, over the same line. To come in it needs a key
//! of its own, which can do nothing else, and the person approves it once.

use std::io::{BufRead, BufReader};

use super::*;

/// The api gives an install 10 minutes; this waits a little longer for its word.
const INSTALL: u32 = 11 * 60;

/// How often it is asked whether the person approved it, and for how long.
const POLL: Duration = Duration::from_secs(5);
/// As many keys as kodeOS lists.
const LISTED: usize = 24;

impl Cloud {
    /// The account's Kodes: each one's `serial`, `name`, whether it is `online`, and when it was last `seen`.
    pub fn kodes(&self) -> Result<Vec<Value>, Failed> {
        let all = self.call_or(("GET", "/kodes", None), no)?.json();
        let kode = |k: &Value| json!({"serial": k["serial"], "name": k["name"], "online": k["online"] == true, "seen": k["lastConnectedAt"]});
        Ok(all["kodes"].as_array().into_iter().flatten().map(kode).collect())
    }

    /// @app into the Kode @serial, which opens it. @root: its project, if it is one's.
    /// @step is told what it `does`, with the `pct` of 100 the Kode has, or the `url` to approve it.
    pub fn send_app(&self, serial: &str, app: &Path, root: Option<&Path>, step: impl Fn(Value)) -> Result<(), Failed> {
        if serial.is_empty() || !serial.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(refuse_kode(404, "not_found"));
        }
        step(json!({"does": "uploading"}));
        let bin = std::fs::read(app).map_err(|e| said!("{0} cannot be read: {1}", name(app), e))?;
        let what = match root.and_then(|r| self.built(r, &hex(&Sha256::digest(bin)))) {
            Some(link) => link,
            None => json!({"appId": self.draft(app)?}),
        };
        if let Some(there) = root.and_then(views::there) {
            self.tell(serial, app, &there.net, &step)?;
        }
        step(json!({"does": "sending"}));
        self.install(serial, &what, step)
    }

    /// The cloud's own build that came to the app of this @sha: its link, as an install takes it.
    /// With none, or if it cannot be told, the app goes as any other.
    fn built(&self, root: &Path, sha: &str) -> Option<Value> {
        let project = json_of(&root.join(".kode/head"))["projectId"].as_str()?.to_string();
        let builds = self.get(&format!("/projects/{}/builds", encoded(&project))).ok()?;
        let is = |b: &&Value| b["status"] == "succeeded" && b["artifact"]["sha256"] == sha;
        let id = builds["builds"].as_array()?.iter().find(is)?["id"].as_str()?.to_string();
        let mut link = self.post(&format!("/builds/{id}/link"), json!({})).ok()?;
        let mut what = json!({"url": link["url"].as_str()?});
        if link["identity"].is_object() {
            what["identity"] = link["identity"].take();
        }
        Some(what)
    }

    /// @app kept in the account as a private draft: its id.
    fn draft(&self, app: &Path) -> Result<String, Failed> {
        let key = self.key()?;
        let (project, title) = crate::open::names(app)?;
        let mine = self.call_or(("GET", "/apps/mine", None), no)?.json();
        let mine: Vec<&Value> = mine["apps"].as_array().into_iter().flatten().collect();
        // One the person published, or sent to be, is theirs now: writing over it would send this to Kode's reviewers.
        let free = |slug: &String| {
            mine.iter().all(|a| a["slug"] != slug.as_str() || a["status"] == "draft" && a["submission"].is_null())
        };
        let base = app_slug(&project);
        let slug = (1..=50).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(free);
        let slug = slug.ok_or_else(|| refuse_kode(409, "slug_taken"))?;
        let mut c = format!(
            "url = {}\nwrite-out = \"\\n%{{http_code}}\"\n{}",
            quoted(&format!("{}/apps/upload", self.api)),
            head(Some(&key), 300)
        );
        let file = app.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
        c += &format!(
            "form = {}\n",
            quoted(&format!("file=@\"{file}\";filename=app.bin;type=application/octet-stream"))
        );
        let title: String = title.chars().take(60).collect();
        for (k, v) in
            [("version", "0.0.1"), ("slug", &slug), ("name", &title), ("category", "maker"), ("status", "draft")]
        {
            c += &format!("form-string = {}\n", quoted(&format!("{k}={v}")));
        }
        let a = answer(curl(&c)?)?;
        if a.0 >= 300 {
            return Err(no(a.0, &a.json()));
        }
        Ok(a.json()["id"].as_str().ok_or_else(unreachable)?.to_string())
    }

    /// The Kode @serial knows of the room @net of @app's: what is missing in it, and nothing written over but that.
    fn tell(&self, serial: &str, app: &Path, net: &str, step: &impl Fn(Value)) -> Result<(), Failed> {
        let Some(room) = room_key(&crate::open::names(app)?.0) else { return Ok(()) };
        step(json!({"does": "joining"}));
        let say = |line: &str| -> Result<Value, Failed> {
            let is = self.call_or(("POST", &format!("/kodes/{serial}/send"), Some(json!({"line": line}))), no)?.json();
            if is["ok"] == true {
                return Ok(is);
            }
            Err(why(is["reason"].as_str().or(is["msg"].as_str()).unwrap_or("broker_unreachable")).into())
        };
        let set = |key: &str, value: &str| say(&format!("nvs_set key=\"{key}\" value=\"{value}\"")).map(|_| ());
        // The names of what it keeps, and not what they say: one of them is its key.
        let list = say("nvs_list")?;
        let list: Vec<&str> = records(&list).filter_map(|f| f["key"].as_str()).collect();
        let has = |key: &str| -> Result<bool, Failed> {
            if list.contains(&key) || list.len() < LISTED {
                return Ok(list.contains(&key));
            }
            let is = say(&format!("nvs_get key=\"{key}\""))?;
            let has = records(&is).any(|f| f["value"].is_string());
            Ok(has)
        };
        let named = self.kodes()?.into_iter().find(|k| k["serial"] == serial).unwrap_or_default();
        let peer = peer(named["name"].as_str().unwrap_or(""), serial);
        if !has("pat")? {
            set("pat", &self.key_for(&peer, step)?)?;
            step(json!({"does": "joining"}));
        }
        if !has("name")? {
            set("name", &peer)?;
        }
        set(&room, net)
    }

    /// A key for the Kode called @peer, which only lets it into its rooms: the person approves it in the browser.
    fn key_for(&self, peer: &str, step: &impl Fn(Value)) -> Result<String, Failed> {
        let is =
            self.call_or(("POST", "/auth/cli/start", Some(json!({"kind": "board", "deviceName": peer}))), no)?.json();
        let (Some(code), Some(url)) = (is["deviceCode"].as_str(), is["verificationUriComplete"].as_str()) else {
            return Err(unreachable().into());
        };
        // It is opened in the person's browser: nowhere but in Kode.
        if !url.starts_with(&format!("{}/", self.apps)) {
            return Err(unreachable().into());
        }
        crate::window::browse(url);
        step(json!({"does": "approving", "url": url}));
        let until = Instant::now() + Duration::from_secs(is["expiresIn"].as_u64().unwrap_or(600)).min(APPROVAL);
        let mut every = is["interval"].as_u64().map_or(POLL, Duration::from_secs);
        while Instant::now() < until {
            std::thread::sleep(every);
            // A line that is lost for a moment is not a no.
            let Ok(a) = self.ask(None, ("POST", "/auth/cli/token", Some(json!({"deviceCode": code})))) else {
                continue;
            };
            let is = a.json();
            match (is["key"].as_str(), is["error"].as_str().unwrap_or("")) {
                (Some(key), _) if a.0 < 300 => return Ok(key.into()),
                (_, "slow_down") => every += POLL,
                (_, "access_denied") => return Err(said!("It wasn't approved in the browser").into()),
                (_, "expired_token") => break,
                _ => {}
            }
        }
        Err(said!("It was never approved in the browser").into())
    }

    fn install(&self, serial: &str, what: &Value, step: impl Fn(Value)) -> Result<(), Failed> {
        let c = format!(
            "url = {}\nrequest = POST\nno-buffer\nwrite-out = \"\\n%{{http_code}}\\n\"\n{}\
             header = \"content-type: application/json\"\nheader = \"accept: application/x-ndjson\"\ndata-raw = {}\n",
            quoted(&format!("{}/kodes/{serial}/install", self.api)),
            head(Some(&self.key()?), INSTALL),
            quoted(&what.to_string())
        );
        let mut curl = start(&c)?;
        let (mut last, mut status, mut done) = (Value::Null, 0, None);
        for line in curl.stdout.take().into_iter().flat_map(|out| BufReader::new(out).lines()).map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(Value::Number(n)) => status = n.as_u64().unwrap_or(0) as u16,
                Ok(j @ Value::Object(_)) => {
                    if j["phase"] == "installing" {
                        step(json!({"does": "installing", "pct": j["pct"].as_u64().map(|p| p.min(100))}));
                    }
                    // Without the lines it asked for, the answer is one: the outcome.
                    if j["done"] == true || j["ok"].is_boolean() {
                        done = Some(j.clone());
                    }
                    last = j;
                }
                _ => {}
            }
        }
        let _ = curl.wait();
        match done {
            Some(d) if d["ok"] == true => Ok(()),
            Some(d) => Err(why(d["reason"].as_str().unwrap_or("")).into()),
            None if status >= 300 => Err(no(status, &last)),
            // It may be going on by itself: only its screen knows.
            None => Err(lost().into()),
        }
    }
}

/// What each line of a Kode's answer has.
fn records(is: &Value) -> impl Iterator<Item = &Value> {
    is["records"].as_array().into_iter().flatten().map(|r| &r["fields"])
}

/// Where the Kode Dot keeps the room of the app called @project, as its own
/// firmware looks for it: 15 letters are all that a name may have there.
fn room_key(project: &str) -> Option<String> {
    let fits = |b: u8| b.is_ascii_graphic() && !b"=\"\\".contains(&b);
    if project.is_empty() || !project.bytes().all(fits) {
        return None;
    }
    if project.len() <= 13 {
        return Some(format!("n.{project}"));
    }
    let fnv = project.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    Some(format!("n.{}~{:04x}", &project[..8], fnv & 0xffff))
}

/// What a Kode is called in a room: up to 12 of `[a-z0-9_]`.
fn peer(name: &str, serial: &str) -> String {
    let clean = |s: &str| -> String {
        let s: String = s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
        s.split_whitespace().collect::<Vec<_>>().join("_")
    };
    let is: String = clean(name).chars().take(12).collect();
    match is.trim_end_matches('_') {
        "" => {
            let of = clean(serial).replace('_', "");
            format!("kode_{}", &of[of.len().saturating_sub(4)..])
        }
        is => is.into(),
    }
}

/// A draft's name in the account, of the app's own: `[a-z0-9]+(-[a-z0-9]+)*`, 64 at most.
fn app_slug(project: &str) -> String {
    let clean: String =
        project.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(48).collect();
    let words = std::iter::once("kode-emu").chain(clean.split('-').filter(|w| !w.is_empty()));
    words.collect::<Vec<_>>().join("-")
}

fn lost() -> Said {
    said!("The connection was cut. Check your Kode Dot's screen")
}

/// Why a Kode did not take the app, out of what the api says of it, in English and for a console.
fn why(reason: &str) -> Said {
    let r = reason.to_lowercase();
    let has = |some: &[&str]| some.iter().any(|s| r.contains(s));
    if has(&["busy"]) {
        said!("Your Kode Dot is busy. Try again in a moment")
    } else if has(&["no room", "no space"]) {
        said!("There's no room left on your Kode Dot")
    } else if has(&["isn't valid"]) {
        said!("This app isn't made for your Kode Dot")
    } else if has(&["couldn't download", "could not fetch"]) {
        said!("Your Kode Dot couldn't download the app. Check its Wi-Fi")
    } else if has(&["timeout waiting"]) {
        // It took the app and said no more in time: it may well end by itself.
        said!("Your Kode Dot is slow to answer, and may still be installing the app. Look at its screen")
    } else if has(&["out of reach"]) {
        lost()
    } else if has(&["broker_unreachable", "still in kodeos"]) {
        said!("Your Kode Dot didn't answer. Check that it's on, in kodeOS and on Wi-Fi")
    } else {
        said!("The app wasn't installed. Check your Kode Dot's screen")
    }
}

fn no(status: u16, body: &Value) -> Failed {
    refuse_kode(status, body["error"].as_str().unwrap_or(""))
}

/// What the cloud says no with, in words.
fn refuse_kode(status: u16, code: &str) -> Failed {
    match (status, code) {
        (401, _) => signed_out(),
        // A key from before Kodes could be reached with one.
        (_, "insufficient-scope") => said!("Sign out of Kode and sign in again to reach your Kodes").into(),
        (_, "not_found") => said!("That Kode Dot isn't in your account any more").into(),
        (_, "usb_only") => said!("This app is too big to install over Wi-Fi").into(),
        (429, _) => said!("Kode's cloud is busy. Try again in a minute").into(),
        (_, "broker_unreachable") => why(code).into(),
        (500.., _) => said!("Kode's cloud isn't answering right now. Try again later").into(),
        _ => said!("Kode's cloud refused it ({0})", if code.is_empty() { status.to_string() } else { code.into() })
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drafts_name_is_as_the_account_takes_it() {
        assert_eq!(app_slug("line_follower"), "kode-emu-line-follower");
        assert_eq!(app_slug("__Leaf & Latte!"), "kode-emu-leaf-latte");
        assert_eq!(app_slug("ñ"), "kode-emu");
        assert!(app_slug(&"a".repeat(200)).len() <= 64);
    }

    #[test]
    fn a_room_is_where_the_firmware_looks_for_it() {
        assert_eq!(room_key("lampnet").unwrap(), "n.lampnet");
        assert_eq!(room_key("thirteen_char").unwrap(), "n.thirteen_char");
        assert_eq!(room_key("line_follower_lift").unwrap(), "n.line_fol~2b16");
        assert!(room_key("with space").is_none() && room_key("").is_none());
        assert_eq!(peer("Ada's Kode", "KD-1"), "ada_s_kode");
        assert_eq!(peer("The Kode of the lab", "KD-1"), "the_kode_of");
        assert_eq!(peer("ñ", "KD-00a1F"), "kode_0a1f");
    }

    #[test]
    fn why_a_kode_took_no_app_is_said_in_words() {
        for (reason, is) in [
            ("KD-1 is busy — try again in a moment", "is busy"),
            ("no space left on KD-1", "no room"),
            ("KD-1 couldn't download the app. Check its connection", "Check its Wi-Fi"),
            ("KD-1 is still in kodeOS after 2 min — the install did not go through", "didn't answer"),
            ("KD-1 went out of reach before the install ended — look at its screen", "was cut"),
            (
                "KD-1 refused the install (timeout waiting for the board to close the command)",
                "may still be installing",
            ),
            ("something new", "wasn't installed"),
        ] {
            assert!(why(reason).to_string().contains(is), "{reason}");
        }
    }
}
