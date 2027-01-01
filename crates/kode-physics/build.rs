//! Links MuJoCo's own library, as tools/get_mujoco.sh fetches it.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=MUJOCO_DIR");
    println!("cargo:rerun-if-changed=src/shim.c");
    println!("cargo:rerun-if-changed=src/clear.c");
    let dir = std::env::var_os("MUJOCO_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/mujoco")));
    println!("cargo:rerun-if-changed={}", dir.join("version").display());
    if !dir.join("include/mujoco/mujoco.h").is_file() {
        eprintln!("MuJoCo is not in {}: run tools/get_mujoco.sh once", dir.display());
        std::process::exit(1);
    }
    let lib = dir.join("lib").canonicalize().expect("MuJoCo's lib/");
    cc::Build::new().file("src/shim.c").file("src/clear.c").include(dir.join("include")).compile("kode_physics_shim");
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=dylib=mujoco");
    // For this crate's own tests; what links it says where MuJoCo is (kode-emu's build.rs).
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib.display());
    println!("cargo:lib={}", lib.display());
}
