use std::process::Command;

pub struct GitVersion;

impl GitVersion {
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

    fn pkg_major_minor() -> String {
        let pkg = std::env::var("CARGO_PKG_VERSION").unwrap();
        pkg.split('.').take(2).collect::<Vec<_>>().join(".")
    }

    pub fn emit(crate_dir_watch: &[&str]) {
        let version = match (
            Self::run(&["rev-parse", "--short=7", "HEAD"]),
            Self::run(&["rev-list", "--count", "HEAD"]),
        ) {
            (Some(hash), Some(count)) => {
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
                for path in crate_dir_watch {
                    Self::watch(path);
                }
                let dirty = Self::run(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
                format!(
                    "{}.{}+{}{}",
                    Self::pkg_major_minor(),
                    count,
                    hash,
                    if dirty { "-dirty" } else { "" }
                )
            }
            _ => format!("{}+nogit", std::env::var("CARGO_PKG_VERSION").unwrap()),
        };
        println!("cargo:rustc-env=FW_VERSION={}", version);
    }
}
