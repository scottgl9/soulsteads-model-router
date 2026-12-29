//! Host-local dashboard onboarding commands.
use std::{
    fs::OpenOptions,
    io::{self, IsTerminal, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};

use crate::dashboard_accounts::{Accounts, PasswordChange, digest, random_token};

pub(super) const USAGE: &str = "Usage:
  soulsteads-router dashboard onboard PORT SETUP_CODE_FILE NEW_KEY_FILE
  soulsteads-router dashboard setup-owner-stdin STATE_DIR
  soulsteads-router dashboard change-owner-stdin STATE_DIR";

fn owner_command(state: &Path, change: bool) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Credentials {
        username: String,
        password: String,
    }

    if io::stdin().is_terminal() {
        return Err("use private non-terminal input".into());
    }
    let mut input = Vec::new();
    io::stdin().take(20481).read_to_end(&mut input)?;
    if input.len() > 20480 {
        return Err("invalid owner credentials".into());
    }
    if change && !state.is_dir() {
        return Err("dashboard account state does not exist".into());
    }
    let accounts = Accounts::open(state).map_err(
        |_| "dashboard state unavailable; stop the Router dashboard and check its private files",
    )?;
    if change {
        let replacement: PasswordChange =
            serde_json::from_slice(&input).map_err(|_| "invalid owner credentials")?;
        accounts
            .change_password(&replacement)
            .map_err(|_| "review the current password, new username, and new password")?;
        println!("Operator credentials updated.");
        return Ok(());
    }
    let credentials: Credentials =
        serde_json::from_slice(&input).map_err(|_| "invalid owner credentials")?;
    if accounts.needs_setup()? {
        accounts.setup_local(&credentials.username, &credentials.password)
            .map_err(|_| "could not create the operator account; review the credentials and dashboard state")?;
    } else {
        accounts
            .login(&credentials.username, &credentials.password)
            .map_err(|_| "saved operator credentials differ")?;
    }
    println!("Operator account ready.");
    Ok(())
}

pub(super) async fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    if let [command, state] = args
        && matches!(command.as_str(), "setup-owner-stdin" | "change-owner-stdin")
    {
        return owner_command(Path::new(state), command == "change-owner-stdin");
    }
    let [command, port, code_path, key_path] = args else {
        return Err(USAGE.into());
    };
    if command != "onboard" {
        return Err(USAGE.into());
    }
    let port = port.parse::<u16>().ok().filter(|p| *p != 0).ok_or(USAGE)?;
    let (authority, origin) = super::dashboard_auth::console_origin(port)?;
    let mut source = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(code_path)?;
    let info = source.metadata()?;
    if !info.is_file() || info.mode() & 0o077 != 0 || info.uid() != unsafe { libc::geteuid() } {
        return Err("setup code must be in a private regular file owned by this user".into());
    }
    let mut code = String::new();
    (&mut source).take(97).read_to_string(&mut code)?;
    let code = code.trim();
    if code.len() != 43
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err("invalid setup code file".into());
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()?;
    let base = format!("http://127.0.0.1:{port}");
    let opts = client
        .get(format!("{base}/dashboard/auth-options"))
        .header("Host", &authority)
        .send()
        .await?;
    if !opts.status().is_success()
        || opts
            .json::<serde_json::Value>()
            .await?
            .get("key")
            .and_then(|v| v.as_bool())
            != Some(true)
    {
        return Err("the console does not permit key onboarding".into());
    }
    let key = random_token()?;
    // Publish an exclusive, private copy before committing the verifier. Keep it even
    // on an uncertain HTTP outcome so a successful commit cannot strand the operator.
    let target = Path::new(key_path);
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    let parent = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(parent)?;
    let metadata = parent.metadata()?;
    if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o022 != 0 {
        return Err(
            "key output directory must be owned by this user and not group or world writable"
                .into(),
        );
    }
    let name = std::ffi::CString::new(
        target
            .file_name()
            .ok_or("invalid key file name")?
            .as_bytes(),
    )?;
    // The open directory controls both exclusive creation and the durability sync.
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            0o600 as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error().into());
    }
    let mut dest = unsafe { std::fs::File::from_raw_fd(fd) };
    // An operator's restrictive umask must not leave an unreadable recovery file.
    use std::os::unix::fs::PermissionsExt;
    dest.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    writeln!(dest, "{key}")?;
    dest.sync_all()?;
    parent.sync_all()?;
    let response = client
        .post(format!("{base}/dashboard/setup/key"))
        .header("Host", authority)
        .header("Origin", origin)
        .json(&serde_json::json!({"code": code, "verifier": digest(&key)}))
        .send()
        .await;
    match response {
        Ok(r) if r.status() == reqwest::StatusCode::CREATED => {
            println!("Operator onboarding complete. Key written to the requested private file.");
            Ok(())
        }
        Ok(r) => Err(io::Error::other(format!("onboarding returned HTTP {}; confirm the new file's key before using it", r.status())).into()),
        Err(_) => Err("onboarding outcome is unknown; keep the private output file and check its key before retrying".into()),
    }
}
