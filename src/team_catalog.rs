//! R1 isolated synthetic catalog and membership pilot. Compiled only in tests.
//! No existing configuration, credential, listener, provider or routing code
//! uses this module. IDs and admission inputs are supplied by fixture hosts.
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;

const APP_ID: i64 = 0x52544331; // RTC1, unrelated to the key verifier database
const VERSION: i64 = 1;
const MAX_GRANTS: usize = 128;
const FILE: &str = "r1-catalog.sqlite3";

#[derive(Debug)]
enum CatalogError {
    Denied,
    Invalid,
    Stale,
    Limit,
    UnsafeStorage,
    Storage,
}
type Result<T> = std::result::Result<T, CatalogError>;
impl From<rusqlite::Error> for CatalogError {
    fn from(_: rusqlite::Error) -> Self {
        // The pilot exposes no database contents or raw engine error text.
        Self::Storage
    }
}
impl From<std::io::Error> for CatalogError {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}

macro_rules! id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct $name(i64);
        impl $name {
            fn new(value: i64) -> Result<Self> {
                if value > 0 {
                    Ok(Self(value))
                } else {
                    Err(CatalogError::Invalid)
                }
            }
        }
    };
}
id!(WorkspaceId);
id!(PrincipalId);
id!(RouteId);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Alias(String);
impl Alias {
    fn new(value: &str) -> Result<Self> {
        if value.is_empty()
            || value.len() > 96
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        {
            return Err(CatalogError::Invalid);
        }
        Ok(Self(value.into()))
    }
}

/// A non-wire value constructed only by the fixture's verified-admission
/// lookup. Scope belongs to the originating catalog instance and revision.
#[derive(Clone, Debug)]
struct VerifiedScope {
    instance: Vec<u8>,
    workspace: WorkspaceId,
    principal: PrincipalId,
    revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CatalogEntry {
    alias: Alias,
    route: RouteId,
    cloud: bool,
}

struct Catalog {
    conn: Connection,
    instance: Vec<u8>,
}

fn check_private(path: &Path, directory: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
        || if directory {
            !meta.is_dir()
        } else {
            !meta.is_file() || meta.nlink() != 1
        }
    {
        return Err(CatalogError::UnsafeStorage);
    }
    Ok(())
}

fn path(root: &TempDir) -> Result<PathBuf> {
    check_private(root.path(), true)?;
    // Test-only callers own and retain this new TempDir. No remote path or
    // production directory is accepted by the pilot.
    let path = root.path().join(FILE);
    for suffix in ["-journal", "-wal", "-shm"] {
        let auxiliary = root.path().join(format!("{FILE}{suffix}"));
        match fs::symlink_metadata(auxiliary) {
            Ok(_) => return Err(CatalogError::UnsafeStorage),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

fn connection(path: &Path) -> Result<Connection> {
    check_private(path, false)?;
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;",
    )?;
    if conn.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))? != 1
        || conn.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))? != "delete"
    {
        return Err(CatalogError::UnsafeStorage);
    }
    Ok(conn)
}

impl Catalog {
    fn create(root: &TempDir) -> Result<Self> {
        let path = path(root)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        let mut conn = connection(&path)?;
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|_| CatalogError::Storage)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("CREATE TABLE metadata (singleton INTEGER PRIMARY KEY CHECK(singleton=1), instance BLOB NOT NULL CHECK(length(instance)=16));
            CREATE TABLE workspace (id INTEGER PRIMARY KEY CHECK(id>0));
            CREATE TABLE principal (id INTEGER PRIMARY KEY CHECK(id>0), workspace INTEGER NOT NULL REFERENCES workspace(id), UNIQUE(workspace,id));
            CREATE TABLE membership (workspace INTEGER NOT NULL REFERENCES workspace(id), principal INTEGER NOT NULL,
                revision INTEGER NOT NULL CHECK(revision>0), active INTEGER NOT NULL CHECK(active IN(0,1)),
                PRIMARY KEY(workspace,principal), FOREIGN KEY(workspace,principal) REFERENCES principal(workspace,id)) WITHOUT ROWID;
            CREATE TABLE host_route (id INTEGER PRIMARY KEY CHECK(id>0), cloud INTEGER NOT NULL CHECK(cloud IN(0,1)));
            CREATE TABLE workspace_alias (workspace INTEGER NOT NULL REFERENCES workspace(id), alias TEXT NOT NULL, route INTEGER NOT NULL REFERENCES host_route(id),
                PRIMARY KEY(workspace,alias)) WITHOUT ROWID;
            CREATE TABLE entitlement (workspace INTEGER NOT NULL, principal INTEGER NOT NULL, alias TEXT NOT NULL,
                cloud_allowed INTEGER NOT NULL CHECK(cloud_allowed IN(0,1)), PRIMARY KEY(workspace,principal,alias),
                FOREIGN KEY(workspace,principal) REFERENCES membership(workspace,principal),
                FOREIGN KEY(workspace,alias) REFERENCES workspace_alias(workspace,alias)) WITHOUT ROWID;")?;
        tx.execute("INSERT INTO metadata VALUES (1,?1)", [id.as_slice()])?;
        tx.pragma_update(None, "application_id", APP_ID)?;
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()?;
        drop(conn);
        Self::open(root)
    }

    fn open(root: &TempDir) -> Result<Self> {
        let conn = connection(&path(root)?)?;
        if conn.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? != APP_ID
            || conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != VERSION
            || conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok"
            || conn
                .prepare("PRAGMA foreign_key_check")?
                .query([])?
                .next()?
                .is_some()
        {
            return Err(CatalogError::Invalid);
        }
        let instance: Vec<u8> =
            conn.query_row("SELECT instance FROM metadata WHERE singleton=1", [], |r| {
                r.get(0)
            })?;
        if instance.len() != 16 {
            return Err(CatalogError::Invalid);
        }
        Ok(Self { conn, instance })
    }

    // These functions are deliberately fixture-only host provisioning. They
    // are not an authorization or user enrollment API.
    fn workspace(&self, id: WorkspaceId) -> Result<()> {
        self.conn
            .execute("INSERT INTO workspace VALUES (?1)", [id.0])?;
        Ok(())
    }
    // The first pilot models a synthetic workload principal bound to one
    // host-selected workspace; human memberships are a separate later model.
    fn principal(&self, workspace: WorkspaceId, id: PrincipalId) -> Result<()> {
        self.conn.execute(
            "INSERT INTO principal VALUES (?1,?2)",
            params![id.0, workspace.0],
        )?;
        Ok(())
    }
    fn enroll(&self, w: WorkspaceId, p: PrincipalId) -> Result<()> {
        self.conn.execute(
            "INSERT INTO membership VALUES (?1,?2,1,1)",
            params![w.0, p.0],
        )?;
        Ok(())
    }
    fn host_route(&self, route: RouteId, cloud: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO host_route VALUES (?1,?2)",
            params![route.0, cloud],
        )?;
        Ok(())
    }
    fn alias(&self, w: WorkspaceId, alias: &Alias, route: RouteId) -> Result<()> {
        self.conn.execute(
            "INSERT INTO workspace_alias VALUES (?1,?2,?3)",
            params![w.0, alias.0, route.0],
        )?;
        Ok(())
    }

    fn set_active(
        &mut self,
        w: WorkspaceId,
        p: PrincipalId,
        expected: i64,
        active: bool,
    ) -> Result<i64> {
        let next = expected
            .checked_add(1)
            .filter(|&n| n > 1)
            .ok_or(CatalogError::Invalid)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute("UPDATE membership SET revision=?1,active=?2 WHERE workspace=?3 AND principal=?4 AND revision=?5 AND active<>?2",
                      params![next,active,w.0,p.0,expected])? != 1 { return Err(CatalogError::Stale); }
        // Re-enrollment must not silently restore prior grants.
        tx.execute(
            "DELETE FROM entitlement WHERE workspace=?1 AND principal=?2",
            params![w.0, p.0],
        )?;
        tx.commit()?;
        Ok(next)
    }

    fn replace_entitlements(
        &mut self,
        w: WorkspaceId,
        p: PrincipalId,
        expected: i64,
        grants: &[(&Alias, bool)],
    ) -> Result<i64> {
        if grants.len() > MAX_GRANTS {
            return Err(CatalogError::Limit);
        }
        let next = expected
            .checked_add(1)
            .filter(|&n| n > 1)
            .ok_or(CatalogError::Invalid)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute("UPDATE membership SET revision=?1 WHERE workspace=?2 AND principal=?3 AND revision=?4 AND active=1",
                      params![next,w.0,p.0,expected])? != 1 { return Err(CatalogError::Stale); }
        tx.execute(
            "DELETE FROM entitlement WHERE workspace=?1 AND principal=?2",
            params![w.0, p.0],
        )?;
        for (alias, cloud_allowed) in grants {
            // Both foreign keys must match; a workspace never inherits another
            // team's alias. Duplicate/unknown inputs roll back the whole change.
            tx.execute(
                "INSERT INTO entitlement VALUES (?1,?2,?3,?4)",
                params![w.0, p.0, alias.0, cloud_allowed],
            )?;
        }
        tx.commit()?;
        Ok(next)
    }

    /// This is a fixture-host admission seam, not authentication. A future
    /// caller must authenticate the principal and selected workspace first.
    fn admit(&self, workspace: WorkspaceId, principal: PrincipalId) -> Result<VerifiedScope> {
        let revision = self
            .conn
            .query_row(
                "SELECT revision FROM membership WHERE workspace=?1 AND principal=?2 AND active=1",
                params![workspace.0, principal.0],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .ok_or(CatalogError::Denied)?;
        Ok(VerifiedScope {
            instance: self.instance.clone(),
            workspace,
            principal,
            revision,
        })
    }

    // Point-in-time projection under one read transaction, not a durable
    // authority to dispatch later. A later runtime must revalidate before
    // effects; this prototype has no dispatch path.
    fn project(&mut self, scope: &VerifiedScope) -> Result<Vec<CatalogEntry>> {
        if scope.instance != self.instance {
            return Err(CatalogError::Denied);
        }
        let tx = self.conn.transaction()?;
        let persisted: Vec<u8> =
            tx.query_row("SELECT instance FROM metadata WHERE singleton=1", [], |r| {
                r.get(0)
            })?;
        if persisted != self.instance {
            return Err(CatalogError::Invalid);
        }
        let current = tx
            .query_row(
                "SELECT revision FROM membership WHERE workspace=?1 AND principal=?2 AND active=1",
                params![scope.workspace.0, scope.principal.0],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        if current != Some(scope.revision) {
            return Err(CatalogError::Stale);
        }
        let mut query = tx.prepare(
            "SELECT e.alias,r.id,r.cloud,e.cloud_allowed FROM entitlement e
            LEFT JOIN workspace_alias a ON a.workspace=e.workspace AND a.alias=e.alias
            LEFT JOIN host_route r ON r.id=a.route
            WHERE e.workspace=?1 AND e.principal=?2
            ORDER BY e.alias LIMIT ?3",
        )?;
        let mut rows = query.query(params![
            scope.workspace.0,
            scope.principal.0,
            MAX_GRANTS + 1
        ])?;
        let mut result = Vec::new();
        let mut seen = 0;
        while let Some(row) = rows.next()? {
            seen += 1;
            if seen > MAX_GRANTS {
                return Err(CatalogError::Limit);
            }
            let alias = Alias::new(&row.get::<_, String>(0)?)?;
            let route = RouteId::new(row.get::<_, Option<i64>>(1)?.ok_or(CatalogError::Invalid)?)?;
            let cloud = row
                .get::<_, Option<bool>>(2)?
                .ok_or(CatalogError::Invalid)?;
            let cloud_allowed: bool = row.get(3)?;
            if !cloud || cloud_allowed {
                result.push(CatalogEntry {
                    alias,
                    route,
                    cloud,
                });
            }
        }
        drop(rows);
        drop(query);
        tx.commit()?;
        Ok(result)
    }

    fn allow_route(&mut self, scope: &VerifiedScope, alias: &Alias, route: RouteId) -> Result<()> {
        self.project(scope)?
            .into_iter()
            .any(|e| &e.alias == alias && e.route == route)
            .then_some(())
            .ok_or(CatalogError::Denied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn fresh_root() -> TempDir {
        tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }

    struct Fixture {
        root: TempDir,
        catalog: Catalog,
        a: WorkspaceId,
        b: WorkspaceId,
        pa: PrincipalId,
        pb: PrincipalId,
        ra: RouteId,
        rb: RouteId,
        cloud: RouteId,
        same: Alias,
        online: Alias,
    }

    fn setup() -> Fixture {
        let root = fresh_root();
        let mut c = Catalog::create(&root).unwrap();
        let a = WorkspaceId::new(1).unwrap();
        let b = WorkspaceId::new(2).unwrap();
        let pa = PrincipalId::new(1).unwrap();
        let pb = PrincipalId::new(2).unwrap();
        let ra = RouteId::new(1).unwrap();
        let rb = RouteId::new(2).unwrap();
        let cloud = RouteId::new(3).unwrap();
        let same = Alias::new("assistant").unwrap();
        let online = Alias::new("online").unwrap();
        c.workspace(a).unwrap();
        c.workspace(b).unwrap();
        c.principal(a, pa).unwrap();
        c.principal(b, pb).unwrap();
        c.enroll(a, pa).unwrap();
        c.enroll(b, pb).unwrap();
        c.host_route(ra, false).unwrap();
        c.host_route(rb, false).unwrap();
        c.host_route(cloud, true).unwrap();
        c.alias(a, &same, ra).unwrap();
        c.alias(b, &same, rb).unwrap();
        c.alias(a, &online, cloud).unwrap();
        c.replace_entitlements(a, pa, 1, &[(&same, false), (&online, false)])
            .unwrap();
        c.replace_entitlements(b, pb, 1, &[(&same, false)]).unwrap();
        Fixture {
            root,
            catalog: c,
            a,
            b,
            pa,
            pb,
            ra,
            rb,
            cloud,
            same,
            online,
        }
    }

    #[test]
    fn same_alias_distinct_teams_and_explicit_route_only() {
        let Fixture {
            root: _root,
            catalog: mut c,
            a,
            b,
            pa,
            pb,
            ra,
            rb,
            cloud,
            same,
            online,
        } = setup();
        let sa = c.admit(a, pa).unwrap();
        let sb = c.admit(b, pb).unwrap();
        assert!(matches!(c.admit(a, pb), Err(CatalogError::Denied)));
        assert!(matches!(c.admit(b, pa), Err(CatalogError::Denied)));
        assert!(c.enroll(b, pa).is_err());
        assert!(c.enroll(a, pb).is_err());
        assert_eq!(
            c.project(&sa).unwrap(),
            vec![CatalogEntry {
                alias: same.clone(),
                route: ra,
                cloud: false
            }]
        );
        assert_eq!(
            c.project(&sb).unwrap(),
            vec![CatalogEntry {
                alias: same.clone(),
                route: rb,
                cloud: false
            }]
        );
        assert!(c.allow_route(&sa, &same, ra).is_ok());
        assert!(c.allow_route(&sb, &same, rb).is_ok());
        assert!(matches!(
            c.allow_route(&sa, &same, rb),
            Err(CatalogError::Denied)
        ));
        assert!(matches!(
            c.allow_route(&sb, &same, ra),
            Err(CatalogError::Denied)
        ));
        assert!(matches!(
            c.allow_route(&sa, &online, cloud),
            Err(CatalogError::Denied)
        ));
        c.replace_entitlements(a, pa, 2, &[(&same, false), (&online, true)])
            .unwrap();
        assert!(matches!(c.project(&sa), Err(CatalogError::Stale)));
        let sa2 = c.admit(a, pa).unwrap();
        assert!(c.allow_route(&sa2, &online, cloud).is_ok());
        assert!(matches!(
            c.allow_route(&sb, &online, cloud),
            Err(CatalogError::Denied)
        ));
    }

    #[test]
    fn stale_revoked_and_reenrolled_scope_never_restores_entitlement() {
        let Fixture {
            root,
            catalog: mut c,
            a,
            b,
            pa,
            pb,
            ra,
            rb,
            same,
            ..
        } = setup();
        let stale = c.admit(a, pa).unwrap();
        let sb = c.admit(b, pb).unwrap();
        // Revoke through a separate connection, then exercise the held scope
        // on the original connection. A cached grant is not sufficient.
        let mut writer = Catalog::open(&root).unwrap();
        assert_eq!(writer.set_active(a, pa, 2, false).unwrap(), 3);
        drop(writer);
        assert!(matches!(c.admit(a, pa), Err(CatalogError::Denied)));
        assert!(matches!(c.project(&stale), Err(CatalogError::Stale)));
        assert!(c.allow_route(&sb, &same, rb).is_ok());
        assert_eq!(c.set_active(a, pa, 3, true).unwrap(), 4);
        let empty = c.admit(a, pa).unwrap();
        assert!(c.project(&empty).unwrap().is_empty());
        assert!(matches!(
            c.allow_route(&empty, &same, ra),
            Err(CatalogError::Denied)
        ));
        assert!(matches!(c.project(&stale), Err(CatalogError::Stale)));
        c.replace_entitlements(a, pa, 4, &[(&same, false)]).unwrap();
        let fresh = c.admit(a, pa).unwrap();
        drop(c);
        let mut c = Catalog::open(&root).unwrap();
        assert!(matches!(c.project(&stale), Err(CatalogError::Stale)));
        assert!(matches!(c.project(&empty), Err(CatalogError::Stale)));
        assert!(c.allow_route(&fresh, &same, ra).is_ok());
        assert!(c.allow_route(&sb, &same, rb).is_ok());
        let Fixture {
            root: _other_root,
            catalog: mut other,
            ..
        } = setup();
        assert!(matches!(other.project(&fresh), Err(CatalogError::Denied)));
    }

    #[test]
    fn foreign_keys_and_failed_replacement_preserve_prior_revision_and_grants() {
        let Fixture {
            root: _root,
            catalog: mut c,
            a,
            b,
            pa,
            pb,
            ra,
            rb,
            same,
            online,
            ..
        } = setup();
        let sa = c.admit(a, pa).unwrap();
        let sb = c.admit(b, pb).unwrap();
        assert!(
            c.replace_entitlements(b, pb, 2, &[(&same, false), (&online, true)])
                .is_err()
        );
        assert!(c.allow_route(&sb, &same, rb).is_ok());
        assert!(
            c.replace_entitlements(a, pa, 2, &[(&same, false), (&same, false)])
                .is_err()
        );
        assert!(c.allow_route(&sa, &same, ra).is_ok());
        assert!(matches!(
            c.replace_entitlements(a, pa, 1, &[]),
            Err(CatalogError::Stale)
        ));
        assert!(c.replace_entitlements(b, pa, 1, &[(&same, false)]).is_err());
        assert!(
            c.alias(
                a,
                &Alias::new("unknown").unwrap(),
                RouteId::new(88).unwrap()
            )
            .is_err()
        );
        assert!(matches!(Alias::new(""), Err(CatalogError::Invalid)));
        assert!(matches!(WorkspaceId::new(0), Err(CatalogError::Invalid)));
        assert!(matches!(PrincipalId::new(-1), Err(CatalogError::Invalid)));
        assert!(matches!(
            c.replace_entitlements(a, pa, 2, &vec![(&same, false); MAX_GRANTS + 1]),
            Err(CatalogError::Limit)
        ));
        assert!(c.allow_route(&sa, &same, ra).is_ok());
        c.replace_entitlements(a, pa, 2, &[]).unwrap();
        let empty = c.admit(a, pa).unwrap();
        assert!(c.project(&empty).unwrap().is_empty());
        assert!(matches!(
            c.allow_route(&empty, &same, ra),
            Err(CatalogError::Denied)
        ));
    }

    #[test]
    fn missing_catalog_reference_fails_entire_projection() {
        let Fixture {
            root,
            catalog: mut c,
            a,
            pa,
            cloud,
            ..
        } = setup();
        let scope = c.admit(a, pa).unwrap();
        // Controlled corruption of a disposable fixture only; neither open
        // nor projection may silently accept an unresolved catalog reference.
        c.conn.pragma_update(None, "foreign_keys", false).unwrap();
        c.conn
            .execute("DELETE FROM host_route WHERE id=?1", [cloud.0])
            .unwrap();
        c.conn.pragma_update(None, "foreign_keys", true).unwrap();
        assert!(matches!(c.project(&scope), Err(CatalogError::Invalid)));
        drop(c);
        assert!(matches!(Catalog::open(&root), Err(CatalogError::Invalid)));
    }

    #[test]
    fn private_storage_no_clobber_no_follow_and_invalid_schema_refuse() {
        let root = fresh_root();
        assert!(Catalog::open(&root).is_err());
        assert!(!root.path().join(FILE).exists());
        let c = Catalog::create(&root).unwrap();
        let file = root.path().join(FILE);
        drop(c);
        assert_eq!(fs::symlink_metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert!(Catalog::create(&root).is_err());
        assert!(Catalog::open(&root).is_ok());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            Catalog::open(&root),
            Err(CatalogError::UnsafeStorage)
        ));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let journal = root.path().join(format!("{FILE}-journal"));
        fs::write(&journal, b"fixture").unwrap();
        assert!(matches!(
            Catalog::open(&root),
            Err(CatalogError::UnsafeStorage)
        ));
        fs::remove_file(journal).unwrap();
        let c = Catalog::open(&root).unwrap();
        c.conn.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(matches!(Catalog::open(&root), Err(CatalogError::Invalid)));
        let other = fresh_root();
        symlink(&file, other.path().join(FILE)).unwrap();
        assert!(matches!(
            Catalog::open(&other),
            Err(CatalogError::UnsafeStorage)
        ));
        assert!(Catalog::create(&other).is_err());
    }

    // R2 is a deliberately synchronous, in-memory fixture policy. It models
    // admission and a synthetic start as one operation; it does not establish
    // distributed atomicity with a provider, or a production limiter contract.
    mod r2 {
        use super::*;
        use std::sync::Arc;

        #[derive(Debug, PartialEq, Eq)]
        enum Refusal {
            Catalog,
            Selection,
            TeamRate,
            TeamInflight,
            PhysicalCapacity,
            Clock,
            StartIdExhausted,
        }

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        struct TeamUsage {
            starts: u32,
            inflight: u32,
        }

        struct Policy {
            catalog_instance: Vec<u8>,
            origin: Arc<()>,
            next_start_id: u64,
            active: Vec<(u64, WorkspaceId)>,
            teams: [(WorkspaceId, TeamUsage); 2],
            window: u64,
            physical: u32,
            synthetic_calls: Vec<RouteId>,
        }

        #[derive(Debug, PartialEq, Eq)]
        struct PolicySnapshot {
            teams: [(WorkspaceId, TeamUsage); 2],
            window: u64,
            physical: u32,
            next_start_id: u64,
            active: Vec<(u64, WorkspaceId)>,
            synthetic_calls: Vec<RouteId>,
        }

        // Non-cloneable completion handle, with no external effects.
        #[derive(Debug)]
        struct Started {
            origin: Arc<()>,
            start_id: u64,
            workspace: WorkspaceId,
        }

        impl Policy {
            fn new(catalog: &Catalog, a: WorkspaceId, b: WorkspaceId) -> Self {
                Self {
                    catalog_instance: catalog.instance.clone(),
                    // Process-local identity held by the policy and its
                    // receipts. It is not a durable/wire authorization token.
                    origin: Arc::new(()),
                    next_start_id: 1,
                    active: Vec::new(),
                    teams: [(a, TeamUsage::default()), (b, TeamUsage::default())],
                    window: 0,
                    physical: 0,
                    synthetic_calls: Vec::new(),
                }
            }

            fn start(
                &mut self,
                catalog: &mut Catalog,
                scope: &VerifiedScope,
                model: &Alias,
                requested_route: RouteId,
                configured_routes: &[RouteId],
                window: u64,
            ) -> std::result::Result<Started, Refusal> {
                // Numeric team/principal/route IDs may coincide in independent
                // catalog instances. Reject foreign inputs before even changing
                // the policy's window or usage.
                if self.catalog_instance != catalog.instance
                    || self.catalog_instance != scope.instance
                    || !self
                        .teams
                        .iter()
                        .any(|(workspace, _)| *workspace == scope.workspace)
                {
                    return Err(Refusal::Catalog);
                }
                // A new start always obtains current catalog evidence rather
                // than reusing a previously projected catalog or permit.
                catalog
                    .allow_route(scope, model, requested_route)
                    .map_err(|_| Refusal::Catalog)?;
                if !configured_routes.contains(&requested_route) {
                    return Err(Refusal::Selection);
                }
                if window < self.window {
                    return Err(Refusal::Clock);
                }
                if window > self.window {
                    for (_, usage) in &mut self.teams {
                        usage.starts = 0;
                    }
                    self.window = window;
                }
                let (_, usage) = self
                    .teams
                    .iter_mut()
                    .find(|(workspace, _)| *workspace == scope.workspace)
                    .ok_or(Refusal::Catalog)?;
                // Distinct synthetic limits: two starts per team/window,
                // two unfinished starts per team, three unfinished globally.
                if usage.inflight >= 2 {
                    return Err(Refusal::TeamInflight);
                }
                if usage.starts >= 2 {
                    return Err(Refusal::TeamRate);
                }
                if self.physical >= 3 {
                    return Err(Refusal::PhysicalCapacity);
                }
                let start_id = self.next_start_id;
                self.next_start_id = start_id.checked_add(1).ok_or(Refusal::StartIdExhausted)?;
                usage.starts += 1;
                usage.inflight += 1;
                self.physical += 1;
                self.active.push((start_id, scope.workspace));
                self.synthetic_calls.push(requested_route);
                Ok(Started {
                    origin: self.origin.clone(),
                    start_id,
                    workspace: scope.workspace,
                })
            }

            fn finish(&mut self, started: Started) -> std::result::Result<(), Started> {
                // Return an intact handle to the caller on any mismatch.
                // The genuine origin may still finish the accepted work.
                if !Arc::ptr_eq(&self.origin, &started.origin) {
                    return Err(started);
                }
                let Some(position) = self
                    .active
                    .iter()
                    .position(|entry| *entry == (started.start_id, started.workspace))
                else {
                    return Err(started);
                };
                let Some((_, usage)) = self
                    .teams
                    .iter_mut()
                    .find(|(workspace, _)| *workspace == started.workspace)
                else {
                    return Err(started);
                };
                if usage.inflight == 0 || self.physical == 0 {
                    return Err(started);
                }
                self.active.swap_remove(position);
                usage.inflight -= 1;
                self.physical -= 1;
                Ok(())
            }

            fn snapshot(&self) -> PolicySnapshot {
                PolicySnapshot {
                    teams: self.teams,
                    window: self.window,
                    physical: self.physical,
                    next_start_id: self.next_start_id,
                    active: self.active.clone(),
                    synthetic_calls: self.synthetic_calls.clone(),
                }
            }
        }

        #[test]
        fn exact_selection_has_no_default_or_alternate_route() {
            let mut f = setup();
            let scope = f.catalog.admit(f.a, f.pa).unwrap();
            let mut policy = Policy::new(&f.catalog, f.a, f.b);
            // A configured alternate alone cannot stand in for the requested
            // route, even if it exists in another team's catalog.
            assert_eq!(
                policy
                    .start(&mut f.catalog, &scope, &f.same, f.ra, &[f.rb], 0)
                    .unwrap_err(),
                Refusal::Selection
            );
            assert_eq!(
                policy
                    .start(&mut f.catalog, &scope, &f.same, f.rb, &[f.rb], 0)
                    .unwrap_err(),
                Refusal::Catalog
            );
            assert_eq!(
                policy
                    .start(&mut f.catalog, &scope, &f.online, f.cloud, &[f.cloud], 0)
                    .unwrap_err(),
                Refusal::Catalog
            );
            assert!(policy.synthetic_calls.is_empty());
            let started = policy
                .start(&mut f.catalog, &scope, &f.same, f.ra, &[f.rb, f.ra], 0)
                .unwrap();
            assert_eq!(policy.synthetic_calls, [f.ra]);
            policy.finish(started).unwrap();
        }

        #[test]
        fn team_rate_inflight_and_global_capacity_are_distinct() {
            let mut f = setup();
            let a = f.catalog.admit(f.a, f.pa).unwrap();
            let b = f.catalog.admit(f.b, f.pb).unwrap();
            let mut p = Policy::new(&f.catalog, f.a, f.b);
            let a1 = p
                .start(&mut f.catalog, &a, &f.same, f.ra, &[f.ra], 0)
                .unwrap();
            let a2 = p
                .start(&mut f.catalog, &a, &f.same, f.ra, &[f.ra], 0)
                .unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &a, &f.same, f.ra, &[f.ra], 0)
                    .unwrap_err(),
                Refusal::TeamInflight
            );
            let b1 = p
                .start(&mut f.catalog, &b, &f.same, f.rb, &[f.rb], 0)
                .unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &b, &f.same, f.rb, &[f.rb], 0)
                    .unwrap_err(),
                Refusal::PhysicalCapacity
            );
            p.finish(a1).unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &a, &f.same, f.ra, &[f.ra], 0)
                    .unwrap_err(),
                Refusal::TeamRate
            );
            let b2 = p
                .start(&mut f.catalog, &b, &f.same, f.rb, &[f.rb], 0)
                .unwrap();
            assert_eq!(p.synthetic_calls, [f.ra, f.ra, f.rb, f.rb]);
            // Starting a new window resets the rate, not outstanding work.
            assert_eq!(
                p.start(&mut f.catalog, &b, &f.same, f.rb, &[f.rb], 1)
                    .unwrap_err(),
                Refusal::TeamInflight
            );
            p.finish(b1).unwrap();
            let a3 = p
                .start(&mut f.catalog, &a, &f.same, f.ra, &[f.ra], 1)
                .unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &b, &f.same, f.rb, &[f.rb], 0)
                    .unwrap_err(),
                Refusal::Clock
            );
            p.finish(a2).unwrap();
            p.finish(a3).unwrap();
            p.finish(b2).unwrap();
            assert_eq!(p.physical, 0);
            assert_eq!(p.synthetic_calls.len(), 5);
        }

        #[test]
        fn revoked_then_regranted_scope_cannot_start_or_reset_team_usage() {
            let mut f = setup();
            let old = f.catalog.admit(f.a, f.pa).unwrap();
            let mut p = Policy::new(&f.catalog, f.a, f.b);
            let first = p
                .start(&mut f.catalog, &old, &f.same, f.ra, &[f.ra], 0)
                .unwrap();
            let mut writer = Catalog::open(&f.root).unwrap();
            let revoked = writer.set_active(f.a, f.pa, old.revision, false).unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &old, &f.same, f.ra, &[f.ra], 0)
                    .unwrap_err(),
                Refusal::Catalog
            );
            let enrolled = writer.set_active(f.a, f.pa, revoked, true).unwrap();
            let empty = f.catalog.admit(f.a, f.pa).unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &empty, &f.same, f.ra, &[f.ra], 0)
                    .unwrap_err(),
                Refusal::Catalog
            );
            writer
                .replace_entitlements(f.a, f.pa, enrolled, &[(&f.same, false)])
                .unwrap();
            let fresh = f.catalog.admit(f.a, f.pa).unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &old, &f.same, f.ra, &[f.ra], 0)
                    .unwrap_err(),
                Refusal::Catalog
            );
            assert_eq!(
                p.start(&mut f.catalog, &empty, &f.same, f.ra, &[f.ra], 0)
                    .unwrap_err(),
                Refusal::Catalog
            );
            let second = p
                .start(&mut f.catalog, &fresh, &f.same, f.ra, &[f.ra], 0)
                .unwrap();
            p.finish(first).unwrap();
            assert_eq!(
                p.start(&mut f.catalog, &fresh, &f.same, f.ra, &[f.ra], 0)
                    .unwrap_err(),
                Refusal::TeamRate
            );
            p.finish(second).unwrap();
            assert_eq!(p.synthetic_calls, [f.ra, f.ra]);
        }

        #[test]
        fn independent_catalog_with_same_numeric_ids_cannot_reset_other_policy() {
            let mut first = setup();
            let mut second = setup();
            assert_eq!(
                (first.a, first.pa, first.ra),
                (second.a, second.pa, second.ra)
            );
            assert_ne!(first.catalog.instance, second.catalog.instance);
            let a = first.catalog.admit(first.a, first.pa).unwrap();
            let foreign = second.catalog.admit(second.a, second.pa).unwrap();
            let mut p = Policy::new(&first.catalog, first.a, first.b);
            let mut q = Policy::new(&second.catalog, second.a, second.b);
            let own = p
                .start(
                    &mut first.catalog,
                    &a,
                    &first.same,
                    first.ra,
                    &[first.ra],
                    0,
                )
                .unwrap();
            let before = p.snapshot();
            assert_eq!(
                p.start(
                    &mut second.catalog,
                    &foreign,
                    &second.same,
                    second.ra,
                    &[second.ra],
                    7
                )
                .unwrap_err(),
                Refusal::Catalog
            );
            assert_eq!(p.snapshot(), before);
            assert_eq!(
                p.start(
                    &mut first.catalog,
                    &foreign,
                    &first.same,
                    first.ra,
                    &[first.ra],
                    7
                )
                .unwrap_err(),
                Refusal::Catalog
            );
            assert_eq!(p.snapshot(), before);
            // A positive control: identical numeric IDs have independent
            // authority and quota in their own catalog-bound policy.
            let other = q
                .start(
                    &mut second.catalog,
                    &foreign,
                    &second.same,
                    second.ra,
                    &[second.ra],
                    0,
                )
                .unwrap();
            let q_before = q.snapshot();
            let own = q.finish(own).unwrap_err();
            assert_eq!(q.snapshot(), q_before);
            q.finish(other).unwrap();
            p.finish(own).unwrap();
            assert_eq!(p.physical, 0);
            assert_eq!(q.physical, 0);
        }

        #[test]
        fn completion_receipt_returns_intact_from_foreign_or_wrong_start() {
            let mut f = setup();
            let a = f.catalog.admit(f.a, f.pa).unwrap();
            let mut p = Policy::new(&f.catalog, f.a, f.b);
            let mut q = Policy::new(&f.catalog, f.a, f.b);
            let mut empty = Policy::new(&f.catalog, f.a, f.b);
            let own = p
                .start(&mut f.catalog, &a, &f.same, f.ra, &[f.ra], 0)
                .unwrap();
            let other = q
                .start(&mut f.catalog, &a, &f.same, f.ra, &[f.ra], 0)
                .unwrap();
            assert_eq!(own.start_id, other.start_id);
            assert_eq!(own.workspace, other.workspace);
            let q_before = q.snapshot();
            let own = q.finish(own).unwrap_err();
            assert_eq!(q.snapshot(), q_before);
            let empty_before = empty.snapshot();
            let own = empty.finish(own).unwrap_err();
            assert_eq!(empty.snapshot(), empty_before);
            // Internal synthetic negative control: origin alone is not
            // sufficient to complete a nonexistent start ID.
            let unmatched = Started {
                origin: p.origin.clone(),
                start_id: own.start_id + 1,
                workspace: own.workspace,
            };
            let before = p.snapshot();
            assert_eq!(p.finish(unmatched).unwrap_err().start_id, own.start_id + 1);
            assert_eq!(p.snapshot(), before);
            p.finish(own).unwrap();
            q.finish(other).unwrap();
            assert_eq!(p.physical, 0);
            assert_eq!(q.physical, 0);
            assert!(p.active.is_empty() && q.active.is_empty());
        }
    }
}
