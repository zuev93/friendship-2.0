use std::path::PathBuf;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("build");

    match cmd {
        "build" => {
            if !run("cargo", &["build"]) {
                return ExitCode::FAILURE;
            }
            clean_generated();
            if !run_tests() {
                return ExitCode::FAILURE;
            }
            eprintln!("\n=== Build + tests passed ===");
            ExitCode::SUCCESS
        }
        "test" => {
            clean_generated();
            if !run_tests() {
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("Usage: cargo xtask [build|test]");
            eprintln!("  build  - firmware build + all tests (default)");
            eprintln!("  test   - all host test suites (common, front, main)");
            ExitCode::FAILURE
        }
    }
}

fn host_target() -> &'static str {
    if cfg!(target_os = "windows") {
        "x86_64-pc-windows-msvc"
    } else if cfg!(target_os = "macos") {
        "aarch64-apple-darwin"
    } else {
        "x86_64-unknown-linux-gnu"
    }
}

fn project_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn clean_generated() {
    let test_output = project_root().join("main-controller/test-output");
    if test_output.exists() {
        if let Err(e) = std::fs::remove_dir_all(&test_output) {
            eprintln!("warning: cannot clean {}: {e}", test_output.display());
        }
        eprintln!("Cleaned: {}", test_output.display());
    }
}

struct Suite {
    name: String,
    args: Vec<String>,
}

impl Suite {
    fn new(name: &str, package: &str, no_default: bool, selector: &[&str]) -> Self {
        let mut args: Vec<String> = ["test", "--target", host_target(), "-p", package]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if no_default {
            args.push("--no-default-features".to_string());
        }
        args.extend(selector.iter().map(|s| s.to_string()));
        args.extend(extra_cargo_args());
        Suite {
            name: name.to_string(),
            args,
        }
    }
}

fn extra_cargo_args() -> Vec<String> {
    let mut v = Vec::new();
    if std::env::args().skip(2).any(|a| a == "--locked") {
        v.push("--locked".to_string());
    }
    v.push("--".to_string());
    v.push("--nocapture".to_string());
    v
}

fn suites() -> Vec<Suite> {
    let main_pkg = "druzhba-main-controller";
    let mut v = vec![
        Suite::new("common lib", "druzhba-common", false, &["--lib"]),
        Suite::new(
            "front lib",
            "druzhba-front-panel-controller",
            true,
            &["--lib"],
        ),
        Suite::new(
            "front screenshots",
            "druzhba-front-panel-controller",
            true,
            &["--test", "screenshots"],
        ),
        Suite::new("main lib", main_pkg, true, &["--lib"]),
    ];
    for t in [
        "audio_chain",
        "buffer_phase",
        "dsp_features",
        "dsp_loopback",
        "hf_amp_safety",
        "mixer_pcm",
        "speaker_flow",
        "tone_pcm",
        "volume_live",
        "warmup_melody",
    ] {
        v.push(Suite::new(
            &format!("main {t}"),
            main_pkg,
            true,
            &["--test", t],
        ));
    }
    v
}

fn run_tests() -> bool {
    setup_windows_env();
    if std::env::var_os("CARGO_TARGET_DIR").is_none_or(|v| v.is_empty()) {
        let dir = project_root().join("target/host-tests");
        eprintln!("CARGO_TARGET_DIR auto-set: {}", dir.display());
        std::env::set_var("CARGO_TARGET_DIR", dir);
    }
    let mut failed = Vec::new();
    let all = suites();
    for suite in &all {
        let args: Vec<&str> = suite.args.iter().map(|s| s.as_str()).collect();
        if !run("cargo", &args) {
            failed.push(suite.name.clone());
        }
    }
    if failed.is_empty() {
        eprintln!("\n=== {} suites passed ===", all.len());
        true
    } else {
        eprintln!(
            "\n=== {} of {} suites FAILED: {} ===",
            failed.len(),
            all.len(),
            failed.join(", ")
        );
        false
    }
}

fn setup_windows_env() {
    let lib_set = std::env::var_os("LIB").is_some_and(|v| !v.is_empty());
    if !cfg!(target_os = "windows") || lib_set {
        return;
    }
    let mut libs: Vec<PathBuf> = Vec::new();
    if let Some(kit) = newest_subdir(&PathBuf::from(
        "C:/Program Files (x86)/Windows Kits/10/Lib",
    )) {
        libs.push(kit.join("um/x64"));
        libs.push(kit.join("ucrt/x64"));
    }
    if let Some(msvc) = msvc_tools_dir() {
        libs.push(msvc.join("lib/x64"));
    }
    libs.retain(|p| p.is_dir());
    if libs.is_empty() {
        eprintln!("warning: no Windows SDK / MSVC lib directories found; LIB left unset");
        return;
    }
    match std::env::join_paths(&libs) {
        Ok(v) => {
            eprintln!("LIB auto-set: {}", v.to_string_lossy());
            std::env::set_var("LIB", v);
        }
        Err(e) => eprintln!("warning: cannot build LIB: {e}"),
    }
}

fn newest_subdir(dir: &std::path::Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort_by_key(|p| {
        p.file_name()
            .map(|n| {
                n.to_string_lossy()
                    .split('.')
                    .map(|x| x.parse::<u64>().unwrap_or(0))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    dirs.pop()
}

fn msvc_tools_dir() -> Option<PathBuf> {
    let vswhere = PathBuf::from(
        "C:/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe",
    );
    let mut roots: Vec<PathBuf> = Vec::new();
    if vswhere.is_file() {
        if let Ok(out) = Command::new(&vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationPath",
            ])
            .output()
        {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !path.is_empty() {
                roots.push(PathBuf::from(path));
            }
        }
    }
    roots.push(PathBuf::from(
        "C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools",
    ));
    roots
        .iter()
        .find_map(|r| newest_subdir(&r.join("VC/Tools/MSVC")))
}

fn run(program: &str, args: &[&str]) -> bool {
    eprintln!("\n> {} {}", program, args.join(" "));
    Command::new(program)
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
