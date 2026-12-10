use std::env;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

#[path = "../common/git_version.rs"]
mod git_version;

fn main() {
    git_version::GitVersion::emit(&["src", "../common/src", "Cargo.toml"]);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/sounds/startup.pcm");
    println!("cargo:rerun-if-changed=assets/sounds/shutdown.pcm");
    println!("cargo:rerun-if-changed=assets/sounds/ding.pcm");
}
