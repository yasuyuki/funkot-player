use std::process::Command;

/// Records the committed content this crate was built from, for
/// scripts/keep_built_crates.py. Empty outside a Git checkout.
fn main() {
    let tree = Command::new("git")
        .args(["-c", "safe.directory=*", "rev-parse", "HEAD:shell"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .unwrap_or_default();
    // Without these, Cargo compares the exact modification times that the script changes.
    for input in ["build.rs", "Cargo.toml", "src"] {
        println!("cargo:rerun-if-changed={input}");
    }
    println!("cargo:rustc-env=FUNKOT_SHELL_TREE={}", tree.trim());
}
