use std::{path::Path, process::Command};

fn source_commit() -> String {
    // An unpacked archive may itself live inside an unrelated checkout.
    if !Path::new(".git").exists() {
        return "unavailable".into();
    }
    let output = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD^{commit}"])
        .output()
        .expect("read source commit with git");
    assert!(
        output.status.success(),
        "git could not resolve the source commit"
    );
    let sha = String::from_utf8(output.stdout).expect("Git object ID is ASCII");
    let sha = sha.trim();
    assert!(matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit()));
    sha.into()
}

fn main() {
    // A freshly requested build must get a new identity even at the same HEAD.
    // Cargo reruns a build script when a watched path does not exist.
    println!(
        "cargo:rerun-if-changed={}/fresh-build",
        std::env::var("OUT_DIR").unwrap()
    );
    println!("cargo:rustc-env=DOCDEX_GIT_COMMIT={}", source_commit());
    println!(
        "cargo:rustc-env=DOCDEX_BUILD_VERSION={}",
        env!("CARGO_PKG_VERSION")
    );
    println!("cargo:rustc-env=DOCDEX_BUILD_ID={}", uuid::Uuid::new_v4());
}
