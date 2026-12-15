use mumei_core::proof_cert::{CoreBuildIdentity, ProofCertificate};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TREE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TREE_ENTRIES: usize = 100_000;

pub(super) fn record(cert: &mut ProofCertificate, source: &str) {
    cert.core_build_identity = Some(CoreBuildIdentity::current());
    cert.std_tree_digest = std_roots(Path::new(source))
        .find_map(|root| match fs::symlink_metadata(&root) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            _ => Some(tree_digest(&root)),
        })
        .and_then(Result::ok);
}

fn std_roots(source: &Path) -> impl Iterator<Item = PathBuf> {
    [
        source.parent().map(|path| path.join("std")),
        env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|path| path.join("std"))),
        env::current_dir().ok().map(|path| path.join("std")),
        env::var_os("CARGO_MANIFEST_DIR").map(|path| PathBuf::from(path).join("std")),
        env::var_os("MUMEI_STD_PATH").map(PathBuf::from),
        Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("std")),
    ]
    .into_iter()
    .flatten()
}

fn tree_digest(root: &Path) -> Result<String, &'static str> {
    for parent in root.ancestors().filter(|path| !path.as_os_str().is_empty()) {
        if !fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.is_dir()) {
            return Err("unsupported std directory");
        }
    }

    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    let mut remaining_entries = MAX_TREE_ENTRIES;
    while let Some(dir) = pending.pop() {
        if !fs::symlink_metadata(&dir).is_ok_and(|metadata| metadata.is_dir()) {
            return Err("unsupported std directory");
        }
        for entry in fs::read_dir(dir).map_err(|_| "cannot list std directory")? {
            remaining_entries = remaining_entries
                .checked_sub(1)
                .ok_or("too many std entries")?;
            let entry = entry.map_err(|_| "cannot list std entry")?;
            let kind = entry.file_type().map_err(|_| "cannot inspect std entry")?;
            let path = entry.path();
            if kind.is_symlink() {
                return Err("unsupported std symlink");
            }
            if kind.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "mm") {
                if !kind.is_file() {
                    return Err("unsupported std file");
                }
                let relative = path.strip_prefix(root).map_err(|_| "invalid std path")?;
                let key = relative
                    .components()
                    .map(|part| part.as_os_str().to_str().ok_or("invalid std path"))
                    .collect::<Result<Vec<_>, _>>()?
                    .join("/");
                files.push((key, path));
            }
        }
    }

    files.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    let mut hash = Sha256::new();
    hash.update(b"mumei.std-tree/v1\0");
    let mut remaining_bytes = MAX_TREE_BYTES;
    for (key, path) in files {
        let contents =
            super::input::read_regular_no_symlinks(&path, remaining_bytes.min(MAX_FILE_BYTES))?;
        for field in [key.as_bytes(), &contents] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field);
        }
        remaining_bytes -= contents.len() as u64;
    }
    Ok(hex::encode(hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_paths_and_contents_in_stable_order() {
        let hash = |files: &[(&str, &str)]| {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("nested")).unwrap();
            for (path, contents) in files {
                fs::write(dir.path().join(path), contents).unwrap();
            }
            tree_digest(dir.path()).unwrap()
        };
        let original = hash(&[("b.mm", "b"), ("nested/a.mm", "a")]);
        assert_eq!(
            original,
            hash(&[("nested/a.mm", "a"), ("b.mm", "b"), ("readme", "ignored")])
        );
        assert_ne!(original, hash(&[("b.mm", "b"), ("nested/a.mm", "changed")]));
        assert_ne!(original, hash(&[("b.mm", "b"), ("nested/c.mm", "a")]));
        assert_ne!(original, hash(&[]));
    }

    #[test]
    fn rejects_missing_and_oversized_input() {
        let dir = tempfile::tempdir().unwrap();
        assert!(tree_digest(&dir.path().join("missing")).is_err());
        let oversized = fs::File::create(dir.path().join("oversized.mm")).unwrap();
        oversized.set_len(MAX_FILE_BYTES + 1).unwrap();
        assert!(tree_digest(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_roots_and_entries() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let std = dir.path().join("std");
        fs::create_dir(&std).unwrap();
        let sibling = dir.path().join("sibling");
        symlink(&std, &sibling).unwrap();
        assert!(tree_digest(&sibling).is_err());
        symlink("missing.mm", std.join("alias.mm")).unwrap();
        assert!(tree_digest(&std).is_err());
    }
}
