use std::{path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!(
        "cargo:rustc-env=MUMEI_CORE_BUILD_PROFILE={}",
        std::env::var("PROFILE").unwrap()
    );
    if let Ok(target) = std::env::var("TARGET") {
        println!("cargo:rustc-env=MUMEI_CORE_BUILD_TARGET={target}");
    }

    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let root = Path::new(&manifest).parent().unwrap();
    let mut commit = String::new();
    let git_entry = root.join(".git");
    if git_entry.is_file() {
        println!("cargo:rerun-if-changed={}", git_entry.display());
    }
    if git_entry.exists() {
        for name in ["HEAD", "packed-refs"]
            .into_iter()
            .map(str::to_owned)
            .chain(git(root, &["symbolic-ref", "-q", "HEAD"]))
        {
            if let Some(path) = git(root, &["rev-parse", "--git-path", &name]) {
                let path = root.join(path);
                if let Some(existing) = path.ancestors().find(|candidate| {
                    candidate.exists() && (name != "packed-refs" || *candidate == path)
                }) {
                    println!("cargo:rerun-if-changed={}", existing.display());
                }
            }
        }
        commit = git(root, &["rev-parse", "--verify", "HEAD^{commit}"])
            .filter(|sha| {
                matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
            })
            .unwrap_or_default();
    }
    println!("cargo:rustc-env=MUMEI_CORE_GIT_COMMIT={commit}");
}
