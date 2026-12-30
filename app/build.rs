use std::path::Path;

/// What the Mac asks with, as Info.plist says it in English.
const NETWORK: &str = "The Kode Dot on the table uses this Mac's network: it looks up names on your router, and its app may talk to other devices at home.";
const MICROPHONE: &str = "The Kode Dot on the table hears through this Mac's microphone while you let it, on its card.";

fn main() {
    lproj();
    tauri_build::build()
}

/// A folder for each language in ui/languages/, as the Mac wants them in an
/// app: having it, the Mac writes its own part (the window to pick a file, the
/// questions for the network and the microphone) in that language too.
fn lproj() {
    let (plist, languages) = ("Info.plist", Path::new("../ui/languages"));
    for f in [plist, "../ui/languages"] {
        println!("cargo:rerun-if-changed={f}");
    }
    let plist = std::fs::read_to_string(plist).expect("Info.plist");
    let asked = [("NSLocalNetworkUsageDescription", NETWORK), ("NSMicrophoneUsageDescription", MICROPHONE)];
    for (what, text) in asked {
        assert!(plist.contains(&format!("<key>{what}</key>\n  <string>{text}</string>")), "Info.plist says {what} in other words");
    }
    let _ = std::fs::remove_dir_all("lproj");
    let write = |code: &str, words: &serde_json::Value| {
        let folder = Path::new("lproj").join(format!("{code}.lproj"));
        std::fs::create_dir_all(&folder).expect("a folder");
        let lines = asked.map(|(what, text)| format!("\"{what}\" = {};\n", serde_json::json!(words[text].as_str().unwrap_or(text))));
        std::fs::write(folder.join("InfoPlist.strings"), lines.concat()).expect("its texts");
    };
    write("en", &serde_json::Value::Null);
    for f in std::fs::read_dir(languages).expect("ui/languages").flatten().map(|f| f.path()) {
        if f.extension().is_some_and(|x| x == "json") {
            let words: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&f).expect("a language")).expect("a language's JSON");
            write(&f.file_stem().unwrap_or_default().to_string_lossy(), &words);
        }
    }
}
