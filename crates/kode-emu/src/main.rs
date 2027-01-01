//! kode-emu: a Kode Dot on the desk.
//!
//! One binary, every command: `build` builds a project as for the board;
//! `run` builds and boots it in esp-emu with the board's chips in-process
//! and serves the page; `install` puts an app in a running kodeOS's mailbox,
//! as an Arduino upload does; `review` puts an app through a scenario,
//! headless.

mod agent;
mod appinstall;
mod ble;
mod board;
mod bridge;
mod build;
mod c5;
mod c5core;
mod c5pins;
mod chips;
mod cloud;
mod connect;
mod crash;
mod debugger;
mod design;
mod emu;
mod engine;
mod files;
mod format;
mod freed_i2c;
mod github;
mod install;
mod installed;
mod ir;
mod journal;
mod kode_project;
mod kodeos;
mod language;
mod library;
mod loads;
mod lp_core;
mod mcp;
mod measure;
mod memory;
mod mine;
mod missing;
mod open;
mod p4;
mod pace;
mod pads;
mod panel;
use kodedot_board::proto;
use kodedot_usb::{usbhost, usblink};
mod parlio;
mod parts;
mod pcb;
mod pins;
mod print;
mod project;
mod reads;
mod registers;
mod remember;
mod review;
mod room;
mod run;
mod rv;
mod saved;
mod sdcard;
mod serial;
mod sleep;
mod table;
mod touch;
mod touch_pads;
mod tree;
mod uarts;
mod uninstall;
mod update;
mod usbc;
mod web;
mod window;
mod wires;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "kode-emu", version, about = "A Kode Dot on the desk")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Build a project: the image a Kode Dot runs, the one the emulator runs.
    Build {
        /// An ESP-IDF project: a kode-sdk app or kodeOS
        project: PathBuf,
        /// Build against this kode-sdk checkout instead of the pinned one
        #[arg(long, value_name = "DIR")]
        sdk: Option<PathBuf>,
        /// Every build is the board's now; kept so older scripts run
        #[arg(long, hide = true)]
        board: bool,
        /// Also print what it built on stdout, as one JSON object:
        /// `merged_bin` (what `run --firmware` boots), `elf`, `app_bin`
        #[arg(long)]
        json: bool,
    },
    /// Build an app and install it in the kodeOS that `kode-emu run` is running.
    Install {
        /// An ESP-IDF project to build, an app image already built (.bin), or a
        /// GitHub link (https://github.com/OWNER/REPO, or .../tree/BRANCH-OR-TAG)
        project: PathBuf,
        /// Build against this kode-sdk checkout instead of the pinned one
        #[arg(long, value_name = "DIR")]
        sdk: Option<PathBuf>,
        /// The simulator whose page is on this port (default: the one started last)
        #[arg(long)]
        port: Option<u16>,
        /// The mailbox is how every install goes now; kept so older scripts run
        #[arg(long, hide = true)]
        mailbox: bool,
        /// Every build is the board's now; kept so older scripts run
        #[arg(long, hide = true)]
        board: bool,
    },
    /// Put an app through a scenario in a Kode Dot of its own, headless: a
    /// verdict, screenshots and the log (apps.kode.diy's review).
    ///
    /// Exits 0 when every check passed, 1 when one failed, 2 when the review
    /// could not run at all.
    Review {
        /// The app (kode-emu build's <app>.bin), its project to build, or a
        /// Kode project (hardware/parts.json), its app already built
        app: PathBuf,
        /// The scenario (JSON); without one, a Kode project's own (each of
        /// its tests/*.json), or the checks every review makes
        scenario: Option<PathBuf>,
        /// Where the verdict goes
        #[arg(long, default_value = "review")]
        out: PathBuf,
        /// kodeOS built (a folder with merged-binary.bin
        /// and kodeos.elf), or a KodeOS checkout [default: $KODE_EMU_KODEOS, or
        /// the official kodeOS]
        #[arg(long, env = "KODE_EMU_KODEOS")]
        kodeos: Option<PathBuf>,
    },
    /// Compile a Kode project's app where it was chosen in Kode Emu's window:
    /// on this computer, with its ESP-IDF, or in Kode's cloud, in the account
    /// that is signed in there.
    Compile {
        /// The project's folder (hardware/parts.json)
        project: PathBuf,
        /// Its folder's name in firmware/, when there are several
        #[arg(long)]
        app: Option<String>,
    },
    /// Take Kode Emu off this Mac: what it has kept, its place in the
    /// settings of the AIs, and the app. Without --yes it only says what.
    Uninstall {
        #[arg(long)]
        yes: bool,
        /// Wait for this process to end first: the app's
        #[arg(long, hide = true)]
        after: Option<i32>,
        #[arg(long, value_name = "Kode Emu.app", default_value = "/Applications/Kode Emu.app")]
        app: PathBuf,
    },
    /// The newest Kode Emu, made in a folder out of the app there is and the
    /// parts that changed. The app asks for it, and puts it in place.
    #[command(hide = true)]
    Update {
        /// Where the newest is said; without it, only whether the one in the folder is whole
        #[arg(long)]
        feed: Option<String>,
        #[arg(long)]
        key: String,
        #[arg(long)]
        app: PathBuf,
        /// The version it is
        #[arg(long)]
        now: String,
        /// One not to bring: it did not open here
        #[arg(long)]
        but: Option<String>,
        #[arg(long)]
        folder: PathBuf,
    },
    /// The language of the window, and its texts; with a CODE, such as es or
    /// en-US, that one from now on.
    Language { code: Option<String> },
    /// How to make an invention and see that it works, for whoever makes it: a
    /// person or an AI. The project's folder, the parts, the steps of a test.
    Guide,
    /// How the kode-emu that is running is, as JSON: its app, its parts, where
    /// each thing on the table is, what is wrong, the end of the console.
    Look {
        /// Also leave pictures in this folder: screen.png and table.jpg
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
    },
    /// Play a test on the kode-emu that is running, in its window, and say as
    /// JSON whether all went as it should. `review` does it with no window.
    ///
    /// Exits 0 when every check passed, 1 when one failed, 2 when the test
    /// could not be played.
    Test {
        /// The test (JSON): see `kode-emu guide`
        test: PathBuf,
        /// Go on from how things are, instead of starting again
        #[arg(long)]
        on: bool,
    },
    /// What has happened, one JSON object a line: what touches what, what
    /// starts and stops moving, how near things came, what the console said,
    /// the steps of a test, the pictures that came late. Of the kode-emu that
    /// is running, or with none, of the last one that ran.
    Log {
        /// Only what comes after the event with this number (its "n")
        #[arg(long, value_name = "N")]
        since: Option<u64>,
        /// Only these, with commas between them; "all" is everything, the
        /// figures too ("table", ten times a second, and "pictures", every second)
        #[arg(long, value_name = "KIND,...", value_delimiter = ',')]
        is: Vec<String>,
        /// Only the last so many (default 200)
        #[arg(long, value_name = "N")]
        last: Option<usize>,
        /// Go on saying what happens, until Ctrl-C
        #[arg(long)]
        follow: bool,
    },
    /// Draw a project's pieces with the CAD that kode-emu carries: one of the
    /// CAD's tools on hardware/design/<name>.sc, saved if it changes. With no
    /// tool, what the table and the physics take from the design is made again.
    Design {
        /// The project's folder
        project: PathBuf,
        /// The tool: skill_reference, find_commands, call_command, batch, inspect_design, screenshot...
        tool: Option<String>,
        /// What it takes, as a JSON object
        #[arg(default_value = "{}")]
        args: String,
        /// Where a picture goes, if it gives one
        #[arg(long, value_name = "FILE.png", default_value = "design.png")]
        picture: PathBuf,
    },
    /// Make a project's circuit board with the program that kode-emu carries
    /// for it, Kelvin: one of its tools on hardware/pcb/<name>.kicad_pro, which
    /// KiCad opens too. What it changes is saved.
    Pcb {
        /// The project's folder
        project: PathBuf,
        /// The tool: search, do, open or render
        tool: String,
        /// What it takes, as a JSON object
        #[arg(default_value = "{}")]
        args: String,
        /// Where a picture goes, if it gives one
        #[arg(long, value_name = "FILE.png", default_value = "pcb.png")]
        picture: PathBuf,
    },
    /// The same for an AI, over the Model Context Protocol on stdin and
    /// stdout: Claude, ChatGPT, Codex, Antigravity and others start it themselves.
    Mcp,
    /// The parts J3 takes, as the page's catalogue (JSON): what a page that
    /// runs the Kode Dot by itself needs to plug them in.
    #[command(hide = true)]
    Catalogue,
    /// Build a project, boot it and open the Kode Dot in a window of its own.
    ///
    /// Or boot a firmware already built, with --firmware (and --elf).
    Run {
        /// A Kode project (hardware/parts.json), its app already built; or an
        /// ESP-IDF project, built here: a kode-sdk app or kodeOS
        #[arg(required_unless_present_any = ["firmware", "app"], conflicts_with = "firmware")]
        project: Option<PathBuf>,
        /// An app already built (its .bin), installed into the official
        /// kodeOS: nothing is compiled here. With a Kode project, instead of
        /// the build found in its folder
        #[arg(long, value_name = "APP.bin", conflicts_with_all = ["firmware", "sdk", "save_state"])]
        app: Option<PathBuf>,
        /// What is on J3, as a project's bench.json, for --app
        #[arg(long, value_name = "bench.json", requires = "app", conflicts_with = "project")]
        bench: Option<PathBuf>,
        /// Build against this kode-sdk checkout instead of the pinned one
        #[arg(long, value_name = "DIR", conflicts_with = "firmware")]
        sdk: Option<PathBuf>,
        /// A bootable image already built: bootloader, partition table and app
        #[arg(long, value_name = "MERGED.bin")]
        firmware: Option<PathBuf>,
        /// The app's ELF, for esp-emu's symbols
        #[arg(long, value_name = "APP.elf", requires = "firmware")]
        elf: Option<PathBuf>,
        /// The page's port (0: one the Mac picks, said as it starts)
        #[arg(long, default_value_t = 8765)]
        port: u16,
        /// Open no window: the page stays at the address it prints
        #[arg(long)]
        no_open: bool,
        /// Make 127.0.0.1:PORT on the Mac reach the Kode Dot's port (default
        /// the same number) - a server the app opens; repeatable
        #[arg(long, value_name = "PORT[:KODE_PORT]", value_parser = run::parse_forward)]
        forward: Vec<(u16, u16)>,
        /// A Kode Dot whose C5 never comes up: no WiFi, the radio fails
        #[arg(long)]
        no_wifi: bool,
        /// No phone on its Bluetooth: nothing is installed for it
        #[arg(long)]
        no_phone: bool,
        /// A network with no way out but DNS, as a review's ("network":
        /// "none"): nothing to ask the time of, so the clock stays unset
        #[arg(long)]
        no_internet: bool,
        /// The microSD's card image, made (32 GB, FAT32) if it does not exist
        /// [default: sd/card.img in ~/Library/Application Support/Kode Emu]
        #[arg(long, value_name = "CARD.img")]
        sd: Option<PathBuf>,
        /// Start with the slot empty (the page's "SD insertada" puts the card in)
        #[arg(long)]
        no_sd: bool,
        /// Exit non-zero when the firmware crashes, instead of serving the
        /// page so it can be restarted
        #[arg(long)]
        exit_on_crash: bool,
        /// Stop when stdin closes: whoever started it (the app) has gone
        #[arg(long, hide = true)]
        until_eof: bool,
        /// Its window is open already: it was running something else
        #[arg(long, hide = true)]
        window_open: bool,
        /// Keep the flash when esp-emu stops, so what was installed is there
        /// next time: written back into MERGED.bin with --firmware; for a
        /// PROJECT, into a flash of its own in the cache (beside its build),
        /// kept until the build changes
        #[arg(long)]
        save_state: bool,
    },
}

fn main() -> ExitCode {
    // The window's, for this process alone: its allocator has read it, and esp-emu and the rest keep theirs.
    std::env::remove_var("MallocLargeCache");
    match Cli::parse().cmd {
        Cmd::Build { project, sdk, board: _, json } => {
            ExitCode::from(build::command(&project, sdk.as_deref(), json) as u8)
        }
        Cmd::Install { project, sdk, port, mailbox: _, board: _ } => {
            ExitCode::from(install::command(&project, sdk.as_deref(), port) as u8)
        }
        Cmd::Compile { project, app } => ExitCode::from(cloud::command(&project, app.as_deref()) as u8),
        Cmd::Uninstall { yes, after, app } => ExitCode::from(uninstall::command(yes, after, &app) as u8),
        Cmd::Update { feed, key, app, now, but, folder } => {
            update::command(&update::Update { feed, key, app, now, but, folder })
        }
        Cmd::Language { code } => language::command(code.as_deref()),
        Cmd::Guide => {
            println!("{}", agent::guide());
            ExitCode::SUCCESS
        }
        Cmd::Look { out } => agent::look_command(out.as_deref()),
        Cmd::Log { since, is, last, follow } => agent::log_command(journal::Wanted { since, is, last }, follow),
        Cmd::Test { test, on } => agent::test_command(&test, on),
        Cmd::Design { project, tool, args, picture } => design::command(&project, tool.as_deref(), &args, &picture),
        Cmd::Pcb { project, tool, args, picture } => pcb::command(&project, &tool, &args, &picture),
        Cmd::Mcp => {
            let rt = tokio::runtime::Runtime::new().expect("a tokio runtime");
            let code = rt.block_on(mcp::serve());
            // Not waiting on the thread that reads stdin.
            std::process::exit(code);
        }
        Cmd::Catalogue => {
            println!("{}", parts::catalogue());
            ExitCode::SUCCESS
        }
        Cmd::Review { app, scenario, out, kodeos } => {
            let rt = tokio::runtime::Runtime::new().expect("a tokio runtime");
            let code = rt.block_on(async {
                // review stops itself on SIGTERM, SIGINT and SIGHUP (128 + it).
                let code = review::command(&app, scenario.as_deref(), &out, kodeos.as_deref()).await;
                // An esp-emu outlives the process that started it.
                emu::stop_all().await;
                code
            });
            std::process::exit(code);
        }
        Cmd::Run {
            project,
            app: built_app,
            bench,
            sdk,
            firmware,
            elf,
            port,
            no_open,
            forward,
            no_wifi,
            no_phone,
            no_internet,
            sd,
            no_sd,
            exit_on_crash,
            until_eof,
            window_open,
            save_state,
        } => {
            // Held until kode-emu exits: the saved flash is this run's.
            let mut _flash_lock = None;
            let mut project = project;
            let mut app = built_app;
            // A Kode project: its circuit is what J3 starts with, and its app
            // is run as it was built, never built here.
            let mut kode = None;
            let folder = project.as_deref().filter(|p| kode_project::KodeProject::is(p));
            let read = match (folder, app.take()) {
                (Some(_), _) if sdk.is_some() || save_state => {
                    eprintln!("kode-emu: --sdk and --save-state are for a project built here, not a Kode project");
                    return ExitCode::FAILURE;
                }
                (Some(dir), app) => Some(open::project(dir, app)),
                (None, Some(_)) if project.is_some() => {
                    eprintln!("kode-emu: --app goes with a Kode project (one with hardware/parts.json), or alone");
                    return ExitCode::FAILURE;
                }
                (None, Some(app)) => Some(open::app(app)),
                (None, None) => None,
            };
            match read {
                Some(Ok(o)) => {
                    if let Some(k) = &o.kode {
                        k.say(o.app.as_deref());
                        project = None;
                    }
                    for n in o.notes.iter().map(ToString::to_string).chain(o.details.iter().cloned()) {
                        eprintln!("kode-emu:   {n}");
                    }
                    app = o.app.clone();
                    kode = Some(o);
                }
                Some(Err(e)) => {
                    eprintln!("kode-emu: {e}");
                    return ExitCode::FAILURE;
                }
                None => {}
            }
            // A project (firmware/<app> and a bench.json): its app is what is
            // built, and its bench is what J3 starts with.
            let opened = project.as_deref().and_then(project::Project::open);
            let about = kode.as_ref().map(open::Opened::about);
            let kode = kode.and_then(|o| o.kode);
            let table = kode.as_ref().and_then(kode_project::KodeProject::scene);
            let j3 = match kode.map(|k| Ok(k.j3)).or_else(|| opened.as_ref().map(project::Project::bench)) {
                Some(Err(e)) => {
                    eprintln!("kode-emu: {e}");
                    return ExitCode::FAILURE;
                }
                Some(Ok(j3)) => j3,
                None => match bench.as_deref().map(project::read_bench) {
                    Some(Err(e)) => {
                        eprintln!("kode-emu: {e}");
                        return ExitCode::FAILURE;
                    }
                    Some(Ok(j3)) => j3,
                    None => vec![],
                },
            };
            // A project's app is installed into the official kodeOS, as on
            // the board: it boots kodeOS, and a reset goes back to it.
            let mut elf = elf;
            let mut app_build = None;
            if let Some(p) = &opened {
                match build::built(&p.app, sdk.as_deref()) {
                    Ok(fw) => {
                        app = fw.app_bin.clone();
                        // esp-emu uses it only while the app runs (by its SHA).
                        elf = Some(fw.elf.clone());
                        app_build = Some(fw.merged_bin);
                    }
                    Err(code) => return ExitCode::from(code as u8),
                }
                project = None;
            }
            // A Kode project with no app yet is its table, and the Kode Dot at home.
            let kodeos_flash = if opened.is_some() || app.is_some() || about.is_some() {
                match kodeos::ensure() {
                    Ok((tag, flash)) => {
                        eprintln!(
                            "kode-emu: the official kodeOS {tag}{}",
                            if app.is_some() { ", the app installed into it" } else { "" }
                        );
                        Some(flash)
                    }
                    Err(e) => {
                        eprintln!("kode-emu: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                None
            };
            // --save-state on a project: a kodeOS of its own that esp-emu
            // writes back into, never the factory one every project starts from.
            let kodeos_flash = match (kodeos_flash, &app_build) {
                (Some(factory), Some(merged)) if save_state => match run::saved_kodeos(&factory, merged) {
                    Ok((flash, lock)) => {
                        _flash_lock = Some(lock);
                        Some(flash)
                    }
                    Err(e) => {
                        eprintln!("kode-emu: could not keep a kodeOS flash beside {}: {e}", merged.display());
                        return ExitCode::FAILURE;
                    }
                },
                (k, _) => k,
            };
            let (firmware, elf) = match (project, firmware.or(kodeos_flash)) {
                (Some(project), _) => match build::built(&project, sdk.as_deref()) {
                    // The build's own image is made again by the next build.
                    Ok(fw) if save_state => match run::saved_flash(&fw.merged_bin) {
                        Ok((flash, lock)) => {
                            _flash_lock = Some(lock);
                            (flash, Some(fw.elf))
                        }
                        Err(e) => {
                            eprintln!("kode-emu: could not keep a flash beside {}: {e}", fw.merged_bin.display());
                            return ExitCode::FAILURE;
                        }
                    },
                    Ok(fw) => (fw.merged_bin, Some(fw.elf)),
                    Err(code) => return ExitCode::from(code as u8),
                },
                (None, Some(firmware)) => (firmware, elf),
                (None, None) => unreachable!("clap requires one"),
            };
            let args = run::Args {
                firmware,
                elf,
                port,
                open: !no_open,
                forwards: forward,
                wifi: !no_wifi,
                phone: !no_phone,
                restrict: no_internet,
                sd: sd.unwrap_or_else(sdcard::default_path),
                sd_in: !no_sd,
                exit_on_crash,
                until_eof,
                save_state,
                table,
                about,
                window_open,
                project: opened,
                j3,
                sdk,
                app,
            };
            let rt = tokio::runtime::Runtime::new().expect("a tokio runtime");
            let code = rt.block_on(run::run(args));
            // Not waiting on the thread that reads the terminal.
            std::process::exit(code);
        }
    }
}
