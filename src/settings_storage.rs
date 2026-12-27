//! Reviewed portability for the two operational Router intervals.

use crate::{
    config::{self, Config},
    config_store::{Error, Intent, Plan, Status, Store},
    first_endpoint,
    product_settings::{
        Change, Constraint, Field, FieldValue, Product, Snapshot, validate_changes,
    },
};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs::{File, Metadata},
    io,
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Path, PathBuf},
};

const MAX_POLICY: u64 = 1024 * 1024;
const REFRESH: &str = "refresh_seconds";
const AFFINITY: &str = "affinity_lease_seconds";

struct Source {
    root: PathBuf,
    directory: File,
    leaf: CString,
    bytes: Vec<u8>,
    metadata: Metadata,
    config: Config,
}

impl Source {
    fn read(path: &Path, lock: bool) -> Result<Self, Error> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let (root, directory) =
            first_endpoint::private_directory(parent).map_err(|_| Error::Unsafe)?;
        let leaf = path.file_name().ok_or(Error::Invalid)?;
        let leaf = CString::new(leaf.as_bytes()).map_err(|_| Error::Invalid)?;
        if lock {
            // The same lock serializes Router onboarding writes in this directory.
            let rc = unsafe { libc::flock(directory.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let error = io::Error::last_os_error();
                return Err(if error.kind() == io::ErrorKind::WouldBlock {
                    Error::Conflict
                } else {
                    Error::Unsafe
                });
            }
        }
        let (bytes, metadata) =
            first_endpoint::snapshot(&directory, &leaf, MAX_POLICY).map_err(|_| Error::Unsafe)?;
        let config = serde_yaml::from_slice(&bytes).map_err(|_| Error::Incompatible)?;
        Ok(Self {
            root,
            directory,
            leaf,
            bytes,
            metadata,
            config,
        })
    }

    fn store(&self) -> Result<Store, Error> {
        // Two operator-selected policies sharing a directory get separate records.
        let instance = format!("{:x}", Sha256::digest(self.leaf.as_bytes()));
        Store::new(&self.root, Product::Router, &instance)
    }

    fn review(&self, plan: &Plan) -> String {
        let mut hash = Sha256::new();
        hash.update(b"soulsteads-router-storage-review-v1\0");
        hash.update(plan.confirmation.as_bytes());
        hash.update(self.metadata.dev().to_be_bytes());
        hash.update(self.metadata.ino().to_be_bytes());
        hash.update(Sha256::digest(&self.bytes));
        format!("{:x}", hash.finalize())
    }

    fn candidate(&self, changes: &[Change]) -> Result<Option<(Vec<u8>, Snapshot)>, Error> {
        if changes.is_empty() {
            config::load_parsed(self.config.clone()).map_err(|_| Error::Incompatible)?;
            return Ok(None);
        }
        validate_changes(&project(&self.config), changes).map_err(|_| Error::Invalid)?;
        let mut expected = self.config.clone();
        let mut refresh = None;
        let mut affinity = None;
        for change in changes {
            let FieldValue::Integer(value) = change.value else {
                return Err(Error::Invalid);
            };
            let value = u64::try_from(value).map_err(|_| Error::Invalid)?;
            match change.field.as_str() {
                REFRESH => {
                    refresh = Some(value);
                    expected.refresh_seconds = value;
                }
                AFFINITY => {
                    affinity = Some(value);
                    expected.affinity_lease_seconds = value;
                }
                _ => return Err(Error::Invalid),
            }
        }
        let managed = self.leaf.as_bytes() == b"config.yaml";
        let candidate = if managed {
            first_endpoint::portable_candidate(&self.root, &self.bytes, refresh, affinity)
                .map_err(|_| Error::Incompatible)?
        } else {
            None
        };
        let bytes = match candidate {
            Some(bytes) => bytes,
            None => textual_changes(&self.bytes, &self.config, refresh, affinity)?,
        };
        if bytes.len() as u64 > MAX_POLICY {
            return Err(Error::Invalid);
        }
        let parsed: Config = serde_yaml::from_slice(&bytes).map_err(|_| Error::Incompatible)?;
        if parsed != expected || config::load_parsed(parsed).is_err() {
            return Err(Error::Incompatible);
        }
        Ok(Some((bytes, project(&expected))))
    }

    fn publish(&self, bytes: &[u8]) -> Result<(), Error> {
        let (_, rebound) =
            first_endpoint::private_directory(&self.root).map_err(|_| Error::Unsafe)?;
        let before = self.directory.metadata().map_err(|_| Error::Unsafe)?;
        let after = rebound.metadata().map_err(|_| Error::Unsafe)?;
        if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
            return Err(Error::Conflict);
        }
        let nonce: [u8; 16] = {
            let mut nonce = [0; 16];
            getrandom::fill(&mut nonce).map_err(|_| Error::Unavailable)?;
            nonce
        };
        let temp = CString::new(format!(
            ".router-settings-{:x}.tmp",
            u128::from_be_bytes(nonce)
        ))
        .map_err(|_| Error::Unavailable)?;
        let fd = self.directory.as_raw_fd();
        let mut staged_here = false;
        let result = (|| {
            let file = first_endpoint::write_new(&self.directory, &temp, bytes)
                .map_err(|_| Error::Unavailable)?;
            staged_here = true;
            let (current, metadata) = first_endpoint::snapshot(&rebound, &self.leaf, MAX_POLICY)
                .map_err(|_| Error::Conflict)?;
            let (_, staged) = first_endpoint::snapshot(&rebound, &temp, MAX_POLICY)
                .map_err(|_| Error::Conflict)?;
            if current != self.bytes
                || first_endpoint::identity(&metadata) != first_endpoint::identity(&self.metadata)
                || first_endpoint::identity(&staged)
                    != first_endpoint::identity(&file.metadata().map_err(|_| Error::Unavailable)?)
            {
                return Err(Error::Conflict);
            }
            // Rename the verified staging file within the retained private directory.
            if unsafe { libc::renameat(fd, temp.as_ptr(), fd, self.leaf.as_ptr()) } != 0 {
                return Err(Error::Unavailable);
            }
            self.directory.sync_all().map_err(|_| Error::Unconfirmed)?;
            let (_, final_dir) =
                first_endpoint::private_directory(&self.root).map_err(|_| Error::Unconfirmed)?;
            let (saved, final_metadata) =
                first_endpoint::snapshot(&final_dir, &self.leaf, MAX_POLICY)
                    .map_err(|_| Error::Unconfirmed)?;
            if saved != bytes
                || (final_metadata.dev(), final_metadata.ino()) != (staged.dev(), staged.ino())
            {
                return Err(Error::Unconfirmed);
            }
            Ok(())
        })();
        if staged_here && result.is_err() {
            // This name was generated by the process inside the retained private directory.
            unsafe { libc::unlinkat(fd, temp.as_ptr(), 0) };
        }
        result
    }
}

#[derive(clap::Parser)]
#[command(name = "soulsteads-router storage")]
struct StorageCli {
    /// Router policy to inspect or stage. Uses the ordinary user policy by default.
    #[arg(long, global = true, value_name = "CONFIG.yaml")]
    config: Option<PathBuf>,
    #[command(flatten)]
    storage: crate::config_cli::StorageArgs,
}

pub(crate) async fn cli(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use clap::Parser;
    let args =
        StorageCli::parse_from(std::iter::once("storage").chain(args.iter().map(String::as_str)));
    let path = match args.config {
        Some(path) => path,
        None => crate::layout::user_policy()?,
    };
    if let Some(intent) = args.storage.request()? {
        if let Some(review) = &args.storage.confirmation {
            let saved = apply(&path, &intent, review).await?;
            if args.storage.json {
                println!("{}", serde_json::to_string_pretty(&saved)?);
            } else {
                println!("{}", crate::config_cli::status_text(&saved));
                println!("Restart Router to activate any policy values staged by the review.");
            }
        } else {
            let plan = preview(&path, &intent).await?;
            if args.storage.json {
                println!("{}", serde_json::to_string_pretty(&plan)?);
            } else {
                println!("{}", crate::config_cli::review_text(&plan));
            }
        }
    } else {
        let saved = status(&path).await?;
        if args.storage.json {
            println!("{}", serde_json::to_string_pretty(&saved)?);
        } else {
            println!("{}", crate::config_cli::status_text(&saved));
        }
    }
    Ok(())
}

fn project(config: &Config) -> Snapshot {
    Snapshot {
        fields: [
            (
                REFRESH,
                "Route health poll interval (seconds)",
                config.refresh_seconds,
                30,
            ),
            (
                AFFINITY,
                "Route affinity lease (seconds)",
                config.affinity_lease_seconds,
                1,
            ),
        ]
        .into_iter()
        .map(|(id, label, value, min)| Field {
            id: id.into(),
            label: label.into(),
            value: FieldValue::Integer(i64::try_from(value).unwrap_or(i64::MAX)),
            constraint: Constraint::Integer { min, max: 3600 },
            restart_required: true,
        })
        .collect(),
    }
}

fn textual_changes(
    source: &[u8],
    current: &Config,
    refresh: Option<u64>,
    affinity: Option<u64>,
) -> Result<Vec<u8>, Error> {
    let mut text = std::str::from_utf8(source)
        .map_err(|_| Error::Incompatible)?
        .to_owned();
    for (field, prior, requested) in [
        (REFRESH, current.refresh_seconds, refresh),
        (AFFINITY, current.affinity_lease_seconds, affinity),
    ] {
        let Some(requested) = requested else { continue };
        if text.trim_start().starts_with('{') {
            crate::product_json_fields::put_field(&mut text, &[field], &requested.into())
                .map_err(|_| Error::Incompatible)?;
        } else {
            put_yaml_integer(&mut text, field, prior, requested)?;
        }
    }
    Ok(text.into_bytes())
}

fn put_yaml_integer(
    source: &mut String,
    field: &str,
    prior: u64,
    requested: u64,
) -> Result<(), Error> {
    let mut offset = 0;
    let mut found = None;
    let mut end = source.len();
    for line in source.split_inclusive('\n') {
        if line.strip_prefix("...").is_some_and(|tail| {
            let tail = tail.trim();
            tail.is_empty() || tail.starts_with('#')
        }) {
            end = offset;
        }
        if let Some((key, tail)) = line.split_once(':')
            && key.trim_end() == field
        {
            let value = tail.trim_start();
            let first = value.split_whitespace().next().ok_or(Error::Incompatible)?;
            if found.is_some() || first.parse::<u64>().ok() != Some(prior) {
                return Err(Error::Incompatible);
            }
            let start = offset + key.len() + 1 + tail.len() - value.len();
            found = Some(start..start + first.len());
        }
        offset += line.len();
    }
    if let Some(span) = found {
        source.replace_range(span, &requested.to_string());
    } else {
        let newline = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let prefix = if source[..end].ends_with('\n') {
            ""
        } else {
            newline
        };
        source.insert_str(end, &format!("{prefix}{field}: {requested}{newline}"));
    }
    Ok(())
}

pub(crate) async fn status(path: &Path) -> Result<Status, Error> {
    let source = Source::read(path, false)?;
    source.store()?.status(&project(&source.config)).await
}

pub(crate) async fn preview(path: &Path, intent: &Intent) -> Result<Plan, Error> {
    let source = Source::read(path, false)?;
    let mut plan = source
        .store()?
        .preview(&project(&source.config), intent)
        .await?;
    source.candidate(&plan.changes)?;
    plan.confirmation = source.review(&plan);
    Ok(plan)
}

pub(crate) async fn apply(path: &Path, intent: &Intent, review: &str) -> Result<Status, Error> {
    let source = Source::read(path, true)?;
    let store = source.store()?;
    let snapshot = project(&source.config);
    let plan = store.preview(&snapshot, intent).await?;
    if review != source.review(&plan) {
        return Err(Error::Conflict);
    }
    let candidate = source.candidate(&plan.changes)?;
    store.commit(&snapshot, intent, &plan.confirmation).await?;
    if let Some((bytes, applied)) = candidate {
        source.publish(&bytes).map_err(|_| Error::Unconfirmed)?;
        store.status(&applied).await.map_err(|_| Error::Unconfirmed)
    } else {
        store
            .status(&snapshot)
            .await
            .map_err(|_| Error::Unconfirmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[tokio::test]
    async fn local_restore_preserves_yaml_and_refuses_stale_reviews() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let path = root.path().join("policy.yaml");
        let invalid = "bind: 127.0.0.1\nlistener_mode: loopback\nport: 48793\nrefresh_seconds: 60 # keep\nroutes: []\naliases: {}\n";
        fs::write(&path, invalid).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let local = Intent::Local {};
        assert_eq!(preview(&path, &local).await, Err(Error::Incompatible));
        let key = root.path().join("fixture.key");
        fs::write(&key, b"qualification-only-router-client-key\n").unwrap();
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
        let original = format!(
            "{invalid}credentials:\n  - name: fixture\n    key_file: {}\n    aliases: []\n    class: interactive\n... # end\n",
            key.display()
        );
        fs::write(&path, &original).unwrap();
        assert_eq!(status(&path).await.unwrap().revision, 0);
        let reviewed = preview(&path, &local).await.unwrap();
        assert!(!root.path().join("settings-router.sqlite3").exists());
        apply(&path, &local, &reviewed.confirmation).await.unwrap();
        assert!(root.path().join("settings-router.sqlite3").is_file());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);

        let changed = original.replace("60 # keep", "90 # keep");
        fs::write(&path, &changed).unwrap();
        let pull = Intent::Pull {};
        let reviewed = preview(&path, &pull).await.unwrap();
        assert_eq!(reviewed.changes[0].field, REFRESH);
        let changed = changed.replace("# end", "# updated by owner");
        fs::write(&path, &changed).unwrap();
        assert_eq!(
            apply(&path, &pull, &reviewed.confirmation).await,
            Err(Error::Conflict)
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        let reviewed = preview(&path, &pull).await.unwrap();
        apply(&path, &pull, &reviewed.confirmation).await.unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original.replace("# end", "# updated by owner")
        );
    }
}
