use mumei_core::proof_cert::{CoreBuildIdentity, ProofCertificate};
use mumei_core::resolver::resolve_prelude_root;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TREE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TREE_ENTRIES: usize = 100_000;

pub(super) fn record(cert: &mut ProofCertificate, source: &str) {
    cert.core_build_identity = Some(CoreBuildIdentity::current());
    let base_dir = Path::new(source).parent().unwrap_or(Path::new("."));
    cert.std_tree_digest = resolve_prelude_root(base_dir)
        .filter(|root| fs::symlink_metadata(root.join("prelude.mm")).is_ok_and(|m| m.is_file()))
        .and_then(|root| tree_digest(&root).ok());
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
    fn empty_tree_has_a_digest() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            tree_digest(dir.path()).unwrap(),
            "b6e697f7768d68ae7e3daed9bd2a6f404756a80d804b034bb8e39e2080a57682"
        );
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
