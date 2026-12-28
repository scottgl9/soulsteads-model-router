//! Resolve the local Router dashboard and its pending private launcher.
use std::{
    error::Error,
    path::{Path, PathBuf},
};

pub(crate) fn launch(port: Option<u16>, setup: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
    let root = match setup.as_deref().and_then(Path::parent) {
        Some(root) => root.to_path_buf(),
        None => crate::layout::user_policy()?
            .parent()
            .ok_or("Router policy has no parent")?
            .join("dashboard"),
    };
    let port = match crate::product_app::preferred_port("router", port)? {
        Some(port) => port,
        None => crate::service::installed_dashboard_port()?.unwrap_or(4012),
    };
    let candidate = setup
        .clone()
        .unwrap_or_else(|| root.join(crate::local_registration::FILE));
    let pending = candidate
        .file_name()
        .is_some_and(|n| n == crate::local_registration::FILE)
        && crate::local_registration::Registration::load(&root, port, "router")
            .ok()
            .flatten()
            .is_some_and(|r| r.pending())
        && account_is_pending(&root);
    if setup.is_some() && !pending {
        return Err(
            "The private setup launcher is unavailable, expired, or belongs to another port."
                .into(),
        );
    }
    crate::product_app::launch("router", Some(port), pending.then_some(candidate.as_path()))?;
    Ok(())
}

fn account_is_pending(root: &Path) -> bool {
    use rusqlite::{Connection, OpenFlags};
    let db = root.join("operator.sqlite3");
    Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .and_then(|connection| {
        connection.query_row(
            "SELECT code_hash IS NOT NULL FROM operator WHERE slot = 1",
            [],
            |row| row.get::<_, bool>(0),
        )
    })
    .unwrap_or(false)
}
