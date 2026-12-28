//! Where the program finds MuJoCo: beside the app that carries it, or in the
//! checkout it was built from.

fn main() {
    let lib = std::env::var("DEP_MUJOCO_LIB").expect("kode-physics says where MuJoCo is");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    } else {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN/../lib");
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,{lib}");
    println!("cargo:rerun-if-changed=build.rs");
}
