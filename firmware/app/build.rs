use std::process::Command;

fn main() {
    println!("cargo::rustc-link-search={}", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo::rerun-if-changed=memory.x");
    for arg in ["--nmagic", "-Tlink.x"] {
        println!("cargo::rustc-link-arg-bins={arg}");
    }

    // Every build gets its own version, so the laptop can tell which one is running.
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed=../../core/src");
    println!("cargo::rerun-if-env-changed=SAAB_BUILD");
    let run = |cmd: &str, args: &[&str]| {
        let out = Command::new(cmd).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let commit = run("git", &["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "nogit".into());
    let build = std::env::var("SAAB_BUILD").ok().or_else(|| run("date", &["+%y%m%d%H%M%S"])).unwrap_or_default();
    println!("cargo::rustc-env=SAAB_VERSION={}+{commit}.{build}", env!("CARGO_PKG_VERSION"));
}
