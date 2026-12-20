use super::cache::VerificationCacheEntry;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};

const SCHEMA: &str = "mumei.proof-store-entry/v1";
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct ProofStore {
    root: PathBuf,
    #[cfg(unix)]
    owner_uid: u32,
}

#[derive(Debug)]
pub enum StoreLookup {
    Hit(Box<VerificationCacheEntry>),
    Miss,
    Invalid(String),
}

#[derive(Serialize, Deserialize)]
struct KeyInputs {
    proof_hash: String,
    z3_version: String,
    mumei_version: String,
}

#[derive(Serialize, Deserialize)]
struct StoreEntry {
    schema: String,
    key: String,
    atom_name: String,
    key_inputs: KeyInputs,
    entry: VerificationCacheEntry,
    content_digest: String,
}

#[derive(Serialize)]
struct UnsignedStoreEntry<'a> {
    schema: &'a str,
    key: &'a str,
    atom_name: &'a str,
    key_inputs: KeyInputsRef<'a>,
    entry: &'a VerificationCacheEntry,
}

#[derive(Serialize)]
struct KeyInputsRef<'a> {
    proof_hash: &'a str,
    z3_version: &'a str,
    mumei_version: &'a str,
}

impl ProofStore {
    pub fn open(dir: Option<&Path>) -> std::io::Result<Self> {
        let root = if let Some(dir) = dir {
            dir.to_path_buf()
        } else if let Some(dir) = std::env::var_os("MUMEI_PROOF_STORE") {
            PathBuf::from(dir)
        } else if let Some(home) = std::env::var_os("HOME") {
            PathBuf::from(home).join(".mumei/proof-store")
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "HOME and MUMEI_PROOF_STORE are unset",
            ));
        };
        create_private_dirs(&root)?;
        let store = Self {
            root,
            #[cfg(unix)]
            owner_uid: unsafe { libc::geteuid() },
        };
        store
            .check_directory_permissions(&store.root)
            .map_err(|reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason))?;
        Ok(store)
    }

    #[cfg(all(test, unix))]
    fn with_owner_uid(mut self, uid: u32) -> Self {
        self.owner_uid = uid;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn key(proof_hash: &str, z3_version: &str) -> String {
        digest(format!(
            "mumei-proof-store/v1|{proof_hash}|z3:{z3_version}|mumei:{}",
            env!("CARGO_PKG_VERSION")
        ))
    }

    fn path(&self, key: &str) -> PathBuf {
        self.root
            .join("v1")
            .join(&key[..2])
            .join(format!("{key}.json"))
    }

    pub fn lookup(&self, key: &str, proof_hash: &str, z3_version: &str) -> StoreLookup {
        if !valid_key(key) {
            return StoreLookup::Invalid("invalid key".to_string());
        }
        let path = self.path(key);
        if let Err(reason) = self.check_path_permissions(&path, true) {
            return StoreLookup::Invalid(reason);
        }
        let expected_key = Self::key(proof_hash, z3_version);
        if key != expected_key {
            return StoreLookup::Invalid("key mismatch".to_string());
        }
        match std::fs::metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return StoreLookup::Miss;
            }
            Err(error) => return StoreLookup::Invalid(error.to_string()),
            Ok(_) => {}
        }
        let stored = match self.read_valid_entry(&path) {
            Ok(stored) => stored,
            Err(reason) => return StoreLookup::Invalid(reason),
        };
        if stored.key != key
            || stored.key_inputs.proof_hash != proof_hash
            || stored.key_inputs.z3_version != z3_version
        {
            return StoreLookup::Invalid("key_inputs mismatch".to_string());
        }
        StoreLookup::Hit(Box::new(stored.entry))
    }

    pub fn validate_file(&self, path: &Path) -> Result<(), String> {
        self.check_path_permissions(path, true)?;
        self.read_valid_entry(path).map(|_| ())
    }

    /// Check the full persisted payload against a fresh verification result, not just its key.
    pub fn compare_fresh_entry(
        &self,
        atom_name: &str,
        proof_hash: &str,
        z3_version: &str,
        fresh: &VerificationCacheEntry,
    ) -> Result<(), String> {
        let key = Self::key(proof_hash, z3_version);
        let path = self.path(&key);
        self.check_path_permissions(&path, true)?;
        let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
        let stored: StoreEntry = crate::strict_json::decode_generated(&bytes)
            .map_err(|_| "invalid proof-store identity representation")?;
        self.validate_entry(&path, &stored)?;
        if stored.atom_name != atom_name
            || stored.key_inputs.proof_hash != proof_hash
            || stored.key_inputs.z3_version != z3_version
            || entry_identity(&stored.entry)? != entry_identity(fresh)?
        {
            return Err("proof-store evidence identity mismatch".into());
        }
        Ok(())
    }

    pub fn record(
        &self,
        atom_name: &str,
        proof_hash: &str,
        z3_version: &str,
        entry: &VerificationCacheEntry,
    ) -> std::io::Result<()> {
        self.check_directory_permissions(&self.root)
            .map_err(|reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason))?;
        if entry.result != "verified" || entry.proof_hash != proof_hash || entry.skipped_clauses > 0
        {
            return Ok(());
        }
        let key = Self::key(proof_hash, z3_version);
        if matches!(
            self.lookup(&key, proof_hash, z3_version),
            StoreLookup::Hit(_)
        ) {
            return Ok(());
        }
        let path = self.path(&key);
        let parent = path.parent().expect("proof-store key has a parent");
        self.check_path_permissions(&path, false)
            .map_err(|reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason))?;
        create_private_dirs(parent)?;
        self.check_path_permissions(&path, false)
            .map_err(|reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason))?;
        let key_inputs = KeyInputs {
            proof_hash: proof_hash.to_string(),
            z3_version: z3_version.to_string(),
            mumei_version: env!("CARGO_PKG_VERSION").to_string(),
        };
        let content_digest = content_digest(&key, atom_name, &key_inputs, entry);
        let stored = StoreEntry {
            schema: SCHEMA.to_string(),
            key: key.clone(),
            atom_name: atom_name.to_string(),
            key_inputs,
            entry: entry.clone(),
            content_digest,
        };
        let bytes = serde_json::to_vec(&stored)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            ".{key}.{}.{}.{sequence}.tmp",
            std::process::id(),
            nanos
        ));
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temp)?;
        #[cfg(unix)]
        if let Err(error) = file.set_permissions(std::fs::Permissions::from_mode(0o600)) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        if let Err(error) = file.write_all(&bytes) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        drop(file);
        if let Err(error) = std::fs::rename(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        Ok(())
    }

    fn read_valid_entry(&self, path: &Path) -> Result<StoreEntry, String> {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        let stored: StoreEntry =
            serde_json::from_slice(&bytes).map_err(|error| format!("invalid JSON: {error}"))?;
        self.validate_entry(path, &stored)?;
        Ok(stored)
    }

    fn validate_entry(&self, path: &Path, stored: &StoreEntry) -> Result<(), String> {
        if stored.schema != SCHEMA {
            return Err("schema mismatch".to_string());
        }
        if !valid_key(&stored.key) {
            return Err("invalid key".to_string());
        }
        if self.path(&stored.key) != path {
            return Err("entry is not at its canonical path".to_string());
        }
        if stored.key_inputs.mumei_version != env!("CARGO_PKG_VERSION")
            || stored.key != Self::key(&stored.key_inputs.proof_hash, &stored.key_inputs.z3_version)
        {
            return Err("key_inputs mismatch".to_string());
        }
        let expected_digest = content_digest(
            &stored.key,
            &stored.atom_name,
            &stored.key_inputs,
            &stored.entry,
        );
        if stored.content_digest != expected_digest {
            return Err("content_digest mismatch".to_string());
        }
        if stored.entry.result != "verified" {
            return Err("entry is not verified".to_string());
        }
        if stored.entry.skipped_clauses > 0 {
            return Err("entry contains skipped contract clauses".to_string());
        }
        if stored.entry.proof_hash != stored.key_inputs.proof_hash {
            return Err("entry proof_hash mismatch".to_string());
        }
        Ok(())
    }

    fn check_path_permissions(&self, path: &Path, check_file: bool) -> Result<(), String> {
        let parent = path
            .parent()
            .ok_or_else(|| format!("invalid proof store path {}", path.display()))?;
        self.check_directory_permissions(parent)?;
        #[cfg(unix)]
        {
            if check_file {
                match std::fs::metadata(path) {
                    Ok(metadata) if metadata.mode() & 0o022 != 0 => Err(shared_path_warning(path)),
                    Ok(metadata) if metadata.uid() != self.owner_uid => {
                        Err(foreign_owner_warning(path))
                    }
                    Ok(_) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(error.to_string()),
                }
            } else {
                Ok(())
            }
        }
        #[cfg(not(unix))]
        {
            let _ = check_file;
            Ok(())
        }
    }

    fn check_directory_permissions(&self, path: &Path) -> Result<(), String> {
        #[cfg(unix)]
        {
            let relative = path.strip_prefix(&self.root).map_err(|_| {
                format!(
                    "proof store path {} is outside {}",
                    path.display(),
                    self.root.display()
                )
            })?;
            let mut current = self.root.clone();
            for directory in
                std::iter::once(current.clone()).chain(relative.components().map(|component| {
                    current.push(component);
                    current.clone()
                }))
            {
                match std::fs::metadata(&directory) {
                    Ok(metadata) if metadata.mode() & 0o022 != 0 => {
                        return Err(shared_path_warning(&directory));
                    }
                    Ok(metadata) if metadata.uid() != self.owner_uid => {
                        return Err(foreign_owner_warning(&directory));
                    }
                    Ok(metadata) if !metadata.is_dir() => {
                        return Err(format!(
                            "proof store path {} is not a directory; ignoring it",
                            directory.display()
                        ));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(error) => return Err(error.to_string()),
                }
            }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }
}

fn entry_identity(entry: &VerificationCacheEntry) -> Result<serde_json::Value, String> {
    let mut entry = entry.clone();
    entry.timestamp.clear();
    // The verifier collects direct dependencies from a HashSet.
    entry.dependencies.sort_unstable();
    serde_json::to_value(entry).map_err(|_| "cannot normalize proof-store entry".into())
}

#[cfg(unix)]
fn shared_path_warning(path: &Path) -> String {
    format!(
        "proof store {} is writable by other users; ignoring it",
        path.display()
    )
}

#[cfg(unix)]
fn foreign_owner_warning(path: &Path) -> String {
    format!(
        "proof store {} is owned by another user; ignoring it",
        path.display()
    )
}

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn create_private_dirs(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        builder.mode(0o700);
        builder.create(path)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)
    }
}

fn content_digest(
    key: &str,
    atom_name: &str,
    key_inputs: &KeyInputs,
    entry: &VerificationCacheEntry,
) -> String {
    let unsigned = UnsignedStoreEntry {
        schema: SCHEMA,
        key,
        atom_name,
        key_inputs: KeyInputsRef {
            proof_hash: &key_inputs.proof_hash,
            z3_version: &key_inputs.z3_version,
            mumei_version: &key_inputs.mumei_version,
        },
        entry,
    };
    digest(serde_json::to_vec(&unsigned).expect("serializable proof-store entry"))
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(test)]
#[path = "proof_store_model.rs"]
mod sequence_model;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    pub(super) fn cache_entry(hash: &str) -> VerificationCacheEntry {
        VerificationCacheEntry {
            proof_hash: hash.to_string(),
            z3_version: crate::verification::linked_z3_version_string(),
            result: "verified".to_string(),
            dependencies: Vec::new(),
            type_deps: Vec::new(),
            timestamp: "0s".to_string(),
            skipped_clauses: 0,
            inferred_invariants: Vec::new(),
            cover_results: Vec::new(),
            assurance: None,
        }
    }

    #[test]
    fn compares_full_entry_with_fresh_evidence() {
        let root = tempfile::tempdir().unwrap();
        let store = ProofStore::open(Some(root.path())).unwrap();
        let hash = "proof-hash";
        let solver = "z3-test";
        let mut original = cache_entry(hash);
        original.dependencies = vec!["second".into(), "first".into()];
        store.record("atom", hash, solver, &original).unwrap();

        let mut fresh = original.clone();
        fresh.timestamp = "later".into();
        fresh.dependencies.reverse();
        assert!(store
            .compare_fresh_entry("atom", hash, solver, &fresh)
            .is_ok());
        assert!(store
            .compare_fresh_entry("other", hash, solver, &fresh)
            .is_err());
        assert!(store
            .compare_fresh_entry("atom", hash, "other", &fresh)
            .is_err());

        let payload = serde_json::to_value(&fresh).unwrap();
        for (field, replacement) in [
            ("proof_hash", serde_json::json!("other")),
            ("z3_version", serde_json::json!("other")),
            ("result", serde_json::json!("failed")),
            ("dependencies", serde_json::json!(["callee"])),
            ("type_deps", serde_json::json!(["refinement"])),
            ("skipped_clauses", serde_json::json!(1)),
            (
                "cover_results",
                serde_json::json!([{"status": "unreachable"}]),
            ),
        ] {
            let mut changed = payload.clone();
            changed[field] = replacement;
            let changed = serde_json::from_value(changed).unwrap();
            assert_eq!(
                store.compare_fresh_entry("atom", hash, solver, &changed),
                Err("proof-store evidence identity mismatch".into()),
                "{field}"
            );
        }
        let key = ProofStore::key(hash, solver);
        let path = store.path(&key);
        let mut omitted: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        omitted["entry"]
            .as_object_mut()
            .unwrap()
            .remove("skipped_clauses");
        std::fs::write(path, serde_json::to_vec(&omitted).unwrap()).unwrap();
        assert!(matches!(
            store.lookup(&key, hash, solver),
            StoreLookup::Hit(_)
        ));
        assert_eq!(
            store.compare_fresh_entry("atom", hash, solver, &fresh),
            Err("invalid proof-store identity representation".into())
        );
    }

    #[test]
    fn proof_store_does_not_record_partial_verification() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProofStore::open(Some(dir.path())).unwrap();
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);
        let mut entry = cache_entry(proof_hash);
        entry.skipped_clauses = 1;
        store
            .record("atom", proof_hash, z3_version, &entry)
            .unwrap();
        assert!(matches!(
            store.lookup(&key, proof_hash, z3_version),
            StoreLookup::Miss
        ));
    }

    #[test]
    fn proof_store_legacy_entry_without_z3_version_keeps_its_digest() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProofStore::open(Some(dir.path())).unwrap();
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);
        let mut entry = cache_entry(proof_hash);
        entry.z3_version.clear();

        store
            .record("atom", proof_hash, z3_version, &entry)
            .unwrap();

        let stored: serde_json::Value =
            serde_json::from_slice(&std::fs::read(store.path(&key)).unwrap()).unwrap();
        assert!(stored["entry"].get("z3_version").is_none());
        assert!(matches!(
            store.lookup(&key, proof_hash, z3_version),
            StoreLookup::Hit(_)
        ));
    }

    #[cfg(unix)]
    fn foreign_owner_uid() -> u32 {
        unsafe { libc::geteuid() }.wrapping_add(1)
    }

    #[cfg(unix)]
    fn skip_unless_root(test_name: &str) -> bool {
        if unsafe { libc::geteuid() } == 0 {
            true
        } else {
            eprintln!("skipping {test_name}: requires effective UID 0");
            false
        }
    }

    #[cfg(unix)]
    fn proof_store_artifact_files(root: &Path) -> Vec<PathBuf> {
        let mut pending = vec![root.to_path_buf()];
        let mut artifacts = Vec::new();
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else if path
                    .extension()
                    .is_some_and(|extension| extension == "json" || extension == "tmp")
                {
                    artifacts.push(path);
                }
            }
        }
        artifacts
    }

    #[cfg(unix)]
    fn assert_private_modes(store: &ProofStore, key: &str) {
        let prefix = store.root().join("v1").join(&key[..2]);
        assert_eq!(
            std::fs::metadata(store.root()).unwrap().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(store.root().join("v1")).unwrap().mode() & 0o777,
            0o700
        );
        assert_eq!(std::fs::metadata(prefix).unwrap().mode() & 0o777, 0o700);
        assert_eq!(
            std::fs::metadata(store.path(key)).unwrap().mode() & 0o777,
            0o600
        );
    }

    #[cfg(unix)]
    #[test]
    fn proof_store_lookup_rejects_foreign_owner() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProofStore::open(Some(dir.path()))
            .unwrap()
            .with_owner_uid(foreign_owner_uid());
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);

        match store.lookup(&key, proof_hash, z3_version) {
            StoreLookup::Invalid(reason) => {
                assert!(reason.contains("owned by another user"), "{reason}");
            }
            other => panic!("expected foreign-owner lookup to be invalid, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn proof_store_record_rejects_foreign_owner_without_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProofStore::open(Some(dir.path()))
            .unwrap()
            .with_owner_uid(foreign_owner_uid());
        let proof_hash = "proof-hash";

        let error = store
            .record("atom", proof_hash, "z3-test", &cache_entry(proof_hash))
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(proof_store_artifact_files(store.root()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn proof_store_validate_file_rejects_foreign_owner() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProofStore::open(Some(dir.path())).unwrap();
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);
        store
            .record("atom", proof_hash, z3_version, &cache_entry(proof_hash))
            .unwrap();
        let path = store.path(&key);
        let foreign_store = store.with_owner_uid(foreign_owner_uid());

        let reason = foreign_store.validate_file(&path).unwrap_err();
        assert!(reason.contains("owned by another user"), "{reason}");
    }

    #[cfg(unix)]
    #[test]
    fn proof_store_reuses_entries_with_matching_owner() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProofStore::open(Some(dir.path())).unwrap();
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);
        store
            .record("atom", proof_hash, z3_version, &cache_entry(proof_hash))
            .unwrap();

        assert!(matches!(
            store.lookup(&key, proof_hash, z3_version),
            StoreLookup::Hit(_)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn proof_store_lookup_rejects_foreign_owned_prefix_directory() {
        if !skip_unless_root("proof_store_lookup_rejects_foreign_owned_prefix_directory") {
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("store");
        let store = ProofStore::open(Some(&root)).unwrap();
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);
        store
            .record("atom", proof_hash, z3_version, &cache_entry(proof_hash))
            .unwrap();
        assert_private_modes(&store, &key);

        let prefix = store.root().join("v1").join(&key[..2]);
        std::os::unix::fs::chown(&prefix, Some(65534), None).unwrap();
        let metadata = std::fs::metadata(&prefix).unwrap();
        assert_eq!(metadata.uid(), 65534);
        assert_eq!(metadata.mode() & 0o777, 0o700);

        match store.lookup(&key, proof_hash, z3_version) {
            StoreLookup::Invalid(reason) => {
                assert!(reason.contains("owned by another user"), "{reason}");
            }
            other => panic!("expected foreign-owner lookup to be invalid, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn proof_store_lookup_and_validation_reject_foreign_owned_entry() {
        if !skip_unless_root("proof_store_lookup_and_validation_reject_foreign_owned_entry") {
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("store");
        let store = ProofStore::open(Some(&root)).unwrap();
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);
        store
            .record("atom", proof_hash, z3_version, &cache_entry(proof_hash))
            .unwrap();
        assert_private_modes(&store, &key);

        let path = store.path(&key);
        std::os::unix::fs::chown(&path, Some(65534), None).unwrap();
        let metadata = std::fs::metadata(&path).unwrap();
        assert_eq!(metadata.uid(), 65534);
        assert_eq!(metadata.mode() & 0o777, 0o600);

        match store.lookup(&key, proof_hash, z3_version) {
            StoreLookup::Invalid(reason) => {
                assert!(reason.contains("owned by another user"), "{reason}");
            }
            other => panic!("expected foreign-owner lookup to be invalid, got {other:?}"),
        }
        let reason = store.validate_file(&path).unwrap_err();
        assert!(reason.contains("owned by another user"), "{reason}");
    }

    #[cfg(unix)]
    #[test]
    fn proof_store_open_rejects_foreign_owned_root() {
        if !skip_unless_root("proof_store_open_rejects_foreign_owned_root") {
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("store");
        let store = ProofStore::open(Some(&root)).unwrap();
        let proof_hash = "proof-hash";
        let z3_version = "z3-test";
        let key = ProofStore::key(proof_hash, z3_version);
        store
            .record("atom", proof_hash, z3_version, &cache_entry(proof_hash))
            .unwrap();
        assert_private_modes(&store, &key);

        std::os::unix::fs::chown(&root, Some(65534), None).unwrap();
        let metadata = std::fs::metadata(&root).unwrap();
        assert_eq!(metadata.uid(), 65534);
        assert_eq!(metadata.mode() & 0o777, 0o700);

        let error = ProofStore::open(Some(&root)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn key_is_deterministic_and_tracks_proof_and_solver_versions() {
        assert_eq!(
            ProofStore::key("proof", "z3"),
            ProofStore::key("proof", "z3")
        );
        assert_ne!(
            ProofStore::key("proof", "z3"),
            ProofStore::key("other", "z3")
        );
        assert_ne!(
            ProofStore::key("proof", "z3"),
            ProofStore::key("proof", "other")
        );
    }

    #[test]
    fn concurrent_records_leave_a_valid_entry_without_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(ProofStore::open(Some(dir.path())).unwrap());
        let hash = "proof-hash";
        let z3 = "z3-test";
        let entry = cache_entry(hash);
        let writers: Vec<_> = (0..8)
            .map(|_| {
                let store = Arc::clone(&store);
                let entry = entry.clone();
                thread::spawn(move || store.record("atom", hash, z3, &entry).unwrap())
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let key = ProofStore::key(hash, z3);
        assert!(matches!(store.lookup(&key, hash, z3), StoreLookup::Hit(_)));
        let dir = store.root().join("v1").join(&key[..2]);
        assert_eq!(
            std::fs::read_dir(dir)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "tmp"))
                .count(),
            0
        );
    }
}
