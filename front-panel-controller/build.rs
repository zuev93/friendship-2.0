use std::env;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

struct Git;

impl Git {
    fn run(args: &[&str]) -> Option<String> {
        Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    fn watch(path: &str) {
        println!("cargo:rerun-if-changed={}", path);
    }

    fn build_id() -> String {
        let Some(hash) = Self::run(&["rev-parse", "--short=7", "HEAD"]) else {
            return "nogit".to_string();
        };
        for rev in ["HEAD", "packed-refs"] {
            if let Some(path) = Self::run(&["rev-parse", "--git-path", rev]) {
                Self::watch(&path);
            }
        }
        if let Some(full_ref) = Self::run(&["rev-parse", "--symbolic-full-name", "HEAD"]) {
            if let Some(path) = Self::run(&["rev-parse", "--git-path", &full_ref]) {
                Self::watch(&path);
            }
        }
        Self::watch("src");
        Self::watch("../common/src");
        Self::watch("Cargo.toml");
        let dirty = Self::run(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
        if dirty {
            format!("{}-dirty", hash)
        } else {
            hash
        }
    }
}

fn main() {
    println!("cargo:rustc-env=FRONT_BUILD_ID={}", Git::build_id());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");
}
