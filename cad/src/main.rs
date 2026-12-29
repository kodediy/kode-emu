//! Kode Emu's design engine: the same tools `solidcraft-cli mcp --headless`
//! serves, on stdin and stdout, and nothing else of that program.
//!
//!     kode-cad FOLDER...    the folders it may read and write

use solidcraft_mcp::{Headless, Options, Server, agent_scope};

fn main() {
    solidcraft_engine_app::install();
    solidcraft_engine::io::set_evaluation_source(env!("SOLIDCRAFT_EVALUATION_SOURCE"));
    solidcraft_engine::kernel::start();
    solidcraft_engine::kernel::rigor::follow_designs();
    solidcraft_engine::kernel::held_kernel::install(vec![]);
    solidcraft_engine::use_step_import_store();
    let folders = std::env::args_os().skip(1).map(Into::into);
    let options = Options { structured: true, compact: true, ..Options::default() };
    let ended = Server::new(Box::new(Headless::default()))
        .with_path_scope(Some(agent_scope(folders)))
        .with_options(options)
        .serve_stdio(std::io::BufReader::new(std::io::stdin()), std::io::stdout());
    solidcraft_mcp::cleanup_scratch_dir();
    if let Err(e) = ended {
        eprintln!("kode-cad: {e}");
        std::process::exit(1);
    }
}
