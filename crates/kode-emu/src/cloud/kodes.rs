//! The person's own Kodes: which ones their account has, and an app into one
//! of them over the air, `POST /kodes/SERIAL/install` of api.kode.diy.
//!
//! A Kode downloads the app itself, from the cloud. One that Kode's cloud
//! compiled is there already and goes by a link to its build. Any other is
//! kept first in the person's account as a private draft, which is what the
//! `kode` CLI does too; a draft of Kode Emu's own, never an app they made there.

use std::io::{BufRead, BufReader};

use super::*;

/// The api gives an install 10 minutes; this waits a little longer for its word.
const INSTALL: u32 = 11 * 60;

/// How an app's going is: a word, and how much of 100 the Kode has, if it says.
pub type Going = (&'static str, Option<u64>);

impl Cloud {
    /// The account's Kodes: each one's `serial`, `name`, whether it is `online`, and when it was last `seen`.
    pub fn kodes(&self) -> Result<Vec<Value>, Failed> {
        let all = self.call_or(("GET", "/kodes", None), no)?.json();
        let kode = |k: &Value| json!({"serial": k["serial"], "name": k["name"], "online": k["online"] == true, "seen": k["lastConnectedAt"]});
        Ok(all["kodes"].as_array().into_iter().flatten().map(kode).collect())
    }

    /// @app into the Kode @serial, which opens it. @root: its project, if it is one's.
    pub fn send_app(&self, serial: &str, app: &Path, root: Option<&Path>, step: impl Fn(Going)) -> Result<(), Failed> {
        if serial.is_empty() || !serial.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(refuse_kode(404, "not_found"));
        }
        step(("uploading", None));
        let bin = std::fs::read(app).map_err(|e| said!("{0} cannot be read: {1}", name(app), e))?;
        let what = match root.and_then(|r| self.built(r, &hex(&Sha256::digest(bin)))) {
            Some(link) => link,
            None => json!({"appId": self.draft(app)?}),
        };
        step(("sending", None));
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

    fn install(&self, serial: &str, what: &Value, step: impl Fn(Going)) -> Result<(), Failed> {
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
                        step(("installing", j["pct"].as_u64().map(|p| p.min(100))));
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
    fn why_a_kode_took_no_app_is_said_in_words() {
        for (reason, is) in [
            ("KD-1 is busy — try again in a moment", "is busy"),
            ("no space left on KD-1", "no room"),
            ("KD-1 couldn't download the app. Check its connection", "Check its Wi-Fi"),
            ("KD-1 is still in kodeOS after 2 min — the install did not go through", "didn't answer"),
            ("KD-1 went out of reach before the install ended — look at its screen", "was cut"),
            ("something new", "wasn't installed"),
        ] {
            assert!(why(reason).to_string().contains(is), "{reason}");
        }
    }
}
