use std::{
    env,
    ffi::{CString, OsStr},
    fs::{self, File},
    io::Write,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path, PathBuf},
};

const SYSTEM_UNIT_DIRECTORY: &str = "/etc/systemd/system";
#[cfg(target_os = "linux")]
const PRODUCT: &str = "soulsteads-router";
const UNIT_NAME: &str = "soulsteads-router.service";
const LAUNCHD_UNIT_NAME: &str = "org.soulsteads.router.plist";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    User,
    System,
}

struct Account {
    name: String,
    home: PathBuf,
}

const USAGE: &str = "usage: soulsteads-router service install [--user [--private-executable] [--dashboard | --dashboard-port PORT] | --system --run-as USER] [--dry-run] [--require-setup-code]";

struct Dashboard {
    port: u16,
    state: PathBuf,
    require_setup_code: bool,
}

impl Dashboard {
    fn for_policy(config: &Path, port: u16) -> Result<Self, String> {
        let directory = config
            .parent()
            .ok_or("configuration needs a parent directory")?;
        Ok(Self {
            port,
            state: directory.join("dashboard"),
            require_setup_code: false,
        })
    }

    fn environment(&self) -> Result<Vec<(&'static str, String)>, String> {
        let state = self
            .state
            .to_str()
            .ok_or("dashboard paths must be valid UTF-8")?;
        let mut result = vec![
            ("SOULSTEADS_ROUTER_DASHBOARD_PORT", self.port.to_string()),
            ("SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR", state.to_owned()),
            // Existing first-endpoint checks still require a managed file and
            // a local operator without proxy, Manager or routing-reload mode.
            ("SOULSTEADS_ROUTER_FIRST_ENDPOINT", "1".to_owned()),
        ];
        if self.require_setup_code {
            result.push(("SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE", "1".to_owned()));
        }
        Ok(result)
    }
}

struct Install {
    scope: Scope,
    run_as: Option<String>,
    dry_run: bool,
    #[cfg(target_os = "linux")]
    private_executable: bool,
    dashboard_port: Option<u16>,
    require_setup_code: bool,
}

impl Install {
    fn executable(&self) -> Result<PathBuf, Box<dyn std::error::Error>> {
        #[cfg(target_os = "linux")]
        if self.private_executable {
            return Ok(crate::private_service::destination(PRODUCT)?);
        }
        Ok(current_executable()?)
    }

    fn publish(
        &self,
        directory: &Path,
        name: &str,
        unit: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        #[cfg(target_os = "linux")]
        if self.private_executable {
            return Ok(crate::private_service::install(
                PRODUCT,
                &directory.join(name),
                unit,
            )?);
        }
        let directory = secure_directory(directory, self.scope == Scope::User)?;
        Ok(write_new(&directory, name, unit.as_bytes())?)
    }
}

pub(crate) fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h")
        || matches!(args, [action, flag] if action == "install" && (flag == "--help" || flag == "-h"))
    {
        println!(
            "{USAGE}\n\nInstall a service definition without starting it. The default is a user service.\n  --dashboard             Include the local operator console on port 4012.\n  --dashboard-port PORT   Include the console on a different port.\n                          Managed setups allow endpoint editing after sign-in.\n  --require-setup-code    Require the host setup code for first enrollment.\n  --private-executable    Keep a verified executable copy for a Linux user service.\n  --dry-run               Preview the unit without creating files.\nUser controls: service start|stop|restart|status [--json]|enable|disable|uninstall --yes."
        );
        return Ok(());
    }
    if args.first().is_some_and(|action| action != "install") {
        return control_user(args);
    }
    let install = parse(args)?;
    let (account, config_home) = match install.scope {
        Scope::User => {
            if unsafe { libc::geteuid() } == 0 {
                return Err("refusing to install a user service as root".into());
            }
            (None, user_config_home()?)
        }
        Scope::System => {
            let account = account(install.run_as.as_deref().ok_or(
                "system service installation requires --run-as USER (and USER must not be root)",
            )?)?;
            let config_home = account.home.join(".config");
            (Some(account), config_home)
        }
    };
    let executable = install.executable()?;
    let config = match install.scope {
        Scope::User => absolute_clean(&crate::layout::user_policy()?)?,
        Scope::System => PathBuf::from(crate::layout::SYSTEM_CONFIG),
    };
    let mut dashboard = install
        .dashboard_port
        .map(|port| Dashboard::for_policy(&config, port))
        .transpose()?;
    if let Some(dashboard) = &mut dashboard {
        dashboard.require_setup_code = install.require_setup_code;
    }
    let (directory, name, unit) = if cfg!(target_os = "macos") {
        if install.scope == Scope::System {
            return Err("macOS service install supports a per-user LaunchAgent; use --user".into());
        }
        let home = env::var_os("HOME").ok_or("HOME is required for a LaunchAgent")?;
        let directory = absolute_clean(Path::new(&home))?.join("Library/LaunchAgents");
        (
            directory,
            LAUNCHD_UNIT_NAME,
            launchd_plist(&executable, &config, &config_home, dashboard.as_ref())?,
        )
    } else {
        let directory = match install.scope {
            Scope::User => config_home.join("systemd/user"),
            Scope::System => PathBuf::from(SYSTEM_UNIT_DIRECTORY),
        };
        (
            directory,
            UNIT_NAME,
            unit_text(
                &executable,
                &config,
                install.scope,
                account.as_ref(),
                &config_home,
                dashboard.as_ref(),
            )?,
        )
    };
    let destination = directory.join(name);

    if install.dry_run {
        println!("Would install {}\n\n{unit}", destination.display());
        return Ok(());
    }
    if install.scope == Scope::System && unsafe { libc::geteuid() } != 0 {
        return Err("system service installation must be run with administrator privileges".into());
    }
    if let Some(console) = &dashboard {
        let policy = crate::config::load(&config).map_err(
            |_| "Check the Router configuration with --check-config before installing the console.",
        )?;
        if policy.config.port == console.port {
            return Err("The dashboard and inference listener need different ports. Use --dashboard-port PORT.".into());
        }
    }
    install.publish(&directory, name, &unit)?;
    println!(
        "Installed {}. No service was enabled or started.",
        destination.display()
    );
    if let Some(console) = dashboard {
        println!(
            "After starting Router, open http://127.0.0.1:{}/dashboard",
            console.port
        );
        if console.require_setup_code {
            println!(
                "For a new operator account, read the one-time code privately from {}.",
                console.state.join("setup-code").display()
            );
        } else {
            println!(
                "For a new local operator account, open {} on this computer after starting Router. If it expires, use the private code in {}.",
                console.state.join("open-setup.html").display(),
                console.state.join("setup-code").display()
            );
        }
    }
    if install.scope == Scope::User && cfg!(target_os = "linux") {
        println!(
            "Start now with systemctl --user daemon-reload && systemctl --user start {UNIT_NAME}"
        );
        println!("To start at future logins, run systemctl --user enable {UNIT_NAME}");
    }
    Ok(())
}

/// Read only the fixed installed dashboard port; do not infer a remote URL.
pub(crate) fn installed_dashboard_port() -> Result<Option<u16>, Box<dyn std::error::Error>> {
    if let Some(value) = env::var_os("SOULSTEADS_ROUTER_DASHBOARD_PORT") {
        let port = value
            .to_str()
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|p| *p > 0)
            .ok_or("Invalid dashboard port; use app --port PORT.")?;
        return Ok(Some(port));
    }
    let Some(text) = installed_definition()? else {
        return Ok(None);
    };
    let mut ports = Vec::new();
    for line in text.lines().map(str::trim) {
        let value = line
            .strip_prefix("Environment=\"SOULSTEADS_ROUTER_DASHBOARD_PORT=")
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| line.strip_prefix("Environment=SOULSTEADS_ROUTER_DASHBOARD_PORT="))
            .or_else(|| {
                line.strip_prefix("<key>SOULSTEADS_ROUTER_DASHBOARD_PORT</key><string>")
                    .and_then(|s| s.strip_suffix("</string>"))
            });
        if let Some(value) = value {
            ports.push(value.parse::<u16>().ok().filter(|p| *p > 0));
        }
    }
    match ports.as_slice() {
        [] => Ok(None),
        [Some(port)] => Ok(Some(*port)),
        _ => Err("Ambiguous Router dashboard port; use app --port PORT.".into()),
    }
}

fn user_definition() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let home = env::var_os("HOME").ok_or("HOME is required")?;
    let home = absolute_clean(Path::new(&home))?;
    Ok(if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents").join(LAUNCHD_UNIT_NAME)
    } else {
        user_config_home()?.join("systemd/user").join(UNIT_NAME)
    })
}

#[cfg(target_os = "linux")]
fn installed_definition() -> Result<Option<String>, Box<dyn std::error::Error>> {
    Ok(crate::private_service::installed_definition(
        PRODUCT,
        &user_definition()?,
    )?)
}

#[cfg(not(target_os = "linux"))]
fn installed_definition() -> Result<Option<String>, Box<dyn std::error::Error>> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(user_definition()?)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o022 != 0
        || metadata.nlink() != 1
        || metadata.len() > 65536
    {
        return Err("Unsafe Router service definition; use app --port PORT.".into());
    }
    let mut text = String::new();
    file.take(65537).read_to_string(&mut text)?;
    Ok(Some(text))
}

fn control_user(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (action, json) = match args {
        [action] if matches!(action.as_str(), "start" | "stop" | "restart" | "status" | "enable" | "disable") => (action.as_str(), false),
        [action, flag] if action == "status" && flag == "--json" => ("status", true),
        [action, flag] if action == "uninstall" && flag == "--yes" => ("uninstall", false),
        [action] if action == "uninstall" => return Err("Use service uninstall --yes to remove the user service definition.".into()),
        _ => return Err("Usage: soulsteads-router service start|stop|restart|status [--json]|enable|disable|uninstall --yes".into()),
    };
    if unsafe { libc::geteuid() } == 0 {
        return Err("refusing to control a user service as root".into());
    }
    let definition = user_definition()?;
    #[cfg(target_os = "linux")]
    let output = {
        // Preserve the direct installer's physical caller check. Platform also
        // verifies an installed private copy under the service definition lock.
        current_executable()?;
        crate::private_service::control(PRODUCT, &definition, action, json)?
    };
    #[cfg(not(target_os = "linux"))]
    let output = crate::user_service::control(
        UNIT_NAME,
        Some("org.soulsteads.router"),
        &definition,
        &current_executable()?,
        action,
        json,
    )?;
    println!("{output}");
    Ok(())
}

fn parse(args: &[String]) -> Result<Install, String> {
    if args.first().map(String::as_str) != Some("install") {
        return Err(USAGE.into());
    }
    let mut scope = Scope::User;
    let mut run_as = None;
    let mut dry_run = false;
    let mut private_executable = false;
    let mut dashboard_port = None;
    let mut scope_set = false;
    let mut require_setup_code = false;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--user" => {
                if scope_set {
                    return Err("choose exactly one of --user or --system".into());
                }
                scope = Scope::User;
                scope_set = true;
            }
            "--system" => {
                if scope_set {
                    return Err("choose exactly one of --user or --system".into());
                }
                scope = Scope::System;
                scope_set = true;
            }
            "--run-as" => {
                index += 1;
                let user = args
                    .get(index)
                    .filter(|value| !value.is_empty())
                    .ok_or("--run-as requires a user name")?;
                if run_as.replace(user.clone()).is_some() {
                    return Err("--run-as may be supplied only once".into());
                }
            }
            "--dashboard" | "--dashboard-port" => {
                if dashboard_port.is_some() {
                    return Err("Choose --dashboard or --dashboard-port once.".into());
                }
                dashboard_port = Some(if args[index] == "--dashboard" {
                    4012
                } else {
                    index += 1;
                    args.get(index)
                        .and_then(|value| value.parse::<u16>().ok())
                        .filter(|port| *port >= 1024)
                        .ok_or("Choose a dashboard port from 1024 to 65535.")?
                });
            }
            "--private-executable" if !private_executable => private_executable = true,
            "--dry-run" if !dry_run => dry_run = true,
            "--require-setup-code" if !require_setup_code => require_setup_code = true,
            _ => return Err(USAGE.into()),
        }
        index += 1;
    }
    if private_executable && (scope != Scope::User || !cfg!(target_os = "linux")) {
        return Err("--private-executable requires a Linux user service".into());
    }
    if scope == Scope::User && run_as.is_some() {
        return Err("--run-as is only valid with --system".into());
    }
    if require_setup_code && dashboard_port.is_none() {
        return Err("--require-setup-code requires --dashboard or --dashboard-port.".into());
    }
    if dashboard_port.is_some() && scope != Scope::User {
        return Err("The local dashboard option requires a user service.".into());
    }
    Ok(Install {
        scope,
        run_as,
        dry_run,
        #[cfg(target_os = "linux")]
        private_executable,
        dashboard_port,
        require_setup_code,
    })
}

fn current_executable() -> Result<PathBuf, String> {
    let executable = absolute_clean(&env::current_exe().map_err(|error| error.to_string())?)?;
    let metadata = fs::symlink_metadata(&executable).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("current executable is not a regular non-symlink file".into());
    }
    Ok(executable)
}

fn user_config_home() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("XDG_CONFIG_HOME").filter(|path| !path.is_empty()) {
        return absolute_clean(Path::new(&path));
    }
    let home = env::var_os("HOME").ok_or("HOME is required when XDG_CONFIG_HOME is unset")?;
    Ok(absolute_clean(Path::new(&home))?.join(".config"))
}

fn account(name: &str) -> Result<Account, String> {
    if !valid_user_name(name) {
        return Err("--run-as must name a local non-root account".into());
    }
    let name_c = CString::new(name).map_err(|_| "invalid --run-as user name")?;
    let entry = unsafe { libc::getpwnam(name_c.as_ptr()) };
    if entry.is_null() {
        return Err("--run-as must name an existing local account".into());
    }
    let entry = unsafe { &*entry };
    if entry.pw_uid == 0 {
        return Err("refusing a root system service".into());
    }
    let home = unsafe { std::ffi::CStr::from_ptr(entry.pw_dir) }
        .to_str()
        .map_err(|_| "run-as account home is not UTF-8")?;
    Ok(Account {
        name: name.to_owned(),
        home: absolute_clean(Path::new(home))?,
    })
}

fn valid_user_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_lowercase() || bytes[0] == b'_')
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(*byte, b'_' | b'-' | b'$')
        })
}

fn absolute_clean(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("service paths must be absolute".into());
    }
    for component in path.components() {
        if !matches!(component, Component::RootDir | Component::Normal(_)) {
            return Err("service paths must be normalized absolute paths".into());
        }
    }
    Ok(path.to_owned())
}

fn systemd_exec_quote(value: &Path) -> Result<String, String> {
    systemd_quote_text(
        value.to_str().ok_or("service paths must be valid UTF-8")?,
        true,
    )
}

fn systemd_setting_quote(value: &Path) -> Result<String, String> {
    systemd_quote_text(
        value.to_str().ok_or("service paths must be valid UTF-8")?,
        false,
    )
}

fn systemd_quote_text(value: &str, escape_dollar: bool) -> Result<String, String> {
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err("service paths may not contain control characters".into());
    }
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('"');
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            // Only ExecStart-style directives expand `$`; a literal dollar in
            // Environment= or path-list directives must remain a single dollar.
            '$' if escape_dollar => escaped.push_str("$$"),
            '%' => escaped.push_str("%%"),
            _ => escaped.push(character),
        }
    }
    escaped.push('"');
    Ok(escaped)
}

fn unit_text(
    executable: &Path,
    config: &Path,
    scope: Scope,
    account: Option<&Account>,
    config_home: &Path,
    dashboard: Option<&Dashboard>,
) -> Result<String, String> {
    let config_state = config
        .parent()
        .ok_or("service configuration path has no parent")?;
    let executable = systemd_exec_quote(executable)?;
    let config = systemd_exec_quote(config)?;
    let config_state = systemd_setting_quote(config_state)?;
    let config_home = config_home
        .to_str()
        .ok_or("service paths must be valid UTF-8")?;
    let config_home_environment =
        systemd_quote_text(&format!("XDG_CONFIG_HOME={config_home}"), false)?;
    let mut text = String::from(
        "[Unit]\nDescription=Soulsteads Model Router\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=simple\n",
    );
    if let Some(account) = account {
        text.push_str(&format!("User={}\n", account.name));
        let home = account
            .home
            .to_str()
            .ok_or("service paths must be valid UTF-8")?;
        text.push_str(&format!(
            "Environment={}\n",
            systemd_quote_text(&format!("HOME={home}"), false)?
        ));
    }
    text.push_str(&format!("Environment={config_home_environment}\n"));
    if let Some(dashboard) = dashboard {
        for (name, value) in dashboard.environment()? {
            let quoted = systemd_quote_text(&format!("{name}={value}"), false)?;
            text.push_str(&format!("Environment={quoted}\n"));
        }
        text.push_str("UMask=0077\n");
    }
    text.push_str(&format!(
        "ExecStartPre={executable} --check-config {config}\n"
    ));
    text.push_str(&format!("ExecStart={executable} {config}\n"));
    if scope == Scope::System {
        text.push_str(&format!("ReadWritePaths={config_state}\n"));
        text.push_str("RuntimeDirectory=soulsteads-router\nRuntimeDirectoryMode=0700\nStateDirectory=soulsteads/router\nStateDirectoryMode=0700\n");
        // Config may contain private provider/key references. Runtime files
        // must use the service's private runtime/state directories.
        text.push_str("UMask=0077\n");
    }
    text.push_str("Restart=on-failure\nRestartSec=3\nNoNewPrivileges=yes\n");
    if scope == Scope::System {
        text.push_str("ProtectSystem=strict\nProtectHome=read-only\nPrivateTmp=yes\n");
    }
    text.push_str("RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\n\n[Install]\n");
    text.push_str(match scope {
        Scope::User => "WantedBy=default.target\n",
        Scope::System => "WantedBy=multi-user.target\n",
    });
    if scope == Scope::User {
        text.push_str("\n# User service; manage with systemctl --user.\n");
    }
    Ok(text)
}

fn launchd_plist(
    executable: &Path,
    config: &Path,
    config_home: &Path,
    dashboard: Option<&Dashboard>,
) -> Result<String, String> {
    fn xml_path(path: &Path) -> Result<String, String> {
        let path = path.to_str().ok_or("service paths must be valid UTF-8")?;
        if path
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{fffe}' | '\u{ffff}'))
        {
            return Err("service paths must be representable in a launchd plist".into());
        }
        Ok(path
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;"))
    }

    let executable = xml_path(executable)?;
    let config = xml_path(config)?;
    let config_home = xml_path(config_home)?;
    let mut console = String::new();
    if let Some(dashboard) = dashboard {
        for (key, value) in dashboard.environment()? {
            let value = xml_path(Path::new(&value))?;
            console.push_str(&format!("<key>{key}</key><string>{value}</string>"));
        }
    }
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>org.soulsteads.router</string>
  <key>ProgramArguments</key>
  <array><string>{executable}</string><string>{config}</string></array>
  <key>EnvironmentVariables</key>
  <dict><key>XDG_CONFIG_HOME</key><string>{config_home}</string>{console}</dict>
  <key>Umask</key><integer>63</integer>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
</dict>
</plist>
"#
    ))
}

fn secure_directory(path: &Path, create: bool) -> Result<File, String> {
    let path = absolute_clean(path)?;
    let root = CString::new("/").unwrap();
    let fd = unsafe {
        libc::open(
            root.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if fd < 0 {
        return Err(format!("open /: {}", std::io::Error::last_os_error()));
    }
    let mut directory = unsafe { File::from_raw_fd(fd) };
    for component in path.components() {
        let Component::Normal(name) = component else {
            continue;
        };
        let name = component_name(name)?;
        let mut child = open_directory_at(&directory, &name);
        if child.is_err()
            && create
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::NotFound
        {
            let created = unsafe { libc::mkdirat(directory.as_raw_fd(), name.as_ptr(), 0o700) };
            if created < 0
                && std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(format!(
                    "create {}: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            child = open_directory_at(&directory, &name);
        }
        directory = child.map_err(|error| format!("open {}: {error}", path.display()))?;
    }
    Ok(directory)
}

fn component_name(name: &OsStr) -> Result<CString, String> {
    CString::new(name.as_bytes()).map_err(|_| "service path contains a NUL byte".into())
}

fn open_directory_at(directory: &File, name: &CString) -> Result<File, std::io::Error> {
    let fd = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if fd < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

fn write_new(directory: &File, name: &str, contents: &[u8]) -> Result<(), String> {
    let name = CString::new(name).unwrap();
    let fd = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            0o644,
        )
    };
    if fd < 0 {
        return Err(format!(
            "refusing to replace service unit: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut output = unsafe { File::from_raw_fd(fd) };
    let result = write_and_sync(&mut output, contents);
    if let Err(error) = result {
        // Do not unlink the final name after a late write error. Another actor
        // may have replaced it after our exclusive open; removing by pathname
        // would violate the no-clobber/no-follow installation contract.
        return Err(format!("write service unit: {error}"));
    }
    Ok(())
}

fn write_and_sync(output: &mut File, contents: &[u8]) -> Result<(), std::io::Error> {
    #[cfg(test)]
    if FORCE_NEXT_UNIT_WRITE_FAILURE.swap(false, std::sync::atomic::Ordering::SeqCst) {
        return Err(std::io::Error::other("forced unit write failure"));
    }
    output.write_all(contents).and_then(|()| output.sync_all())
}

#[cfg(test)]
static FORCE_NEXT_UNIT_WRITE_FAILURE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_units_keep_environment_and_exec_quoting_context_specific() {
        let executable = Path::new("/opt/router $cash%/soulsteads-router");
        let config_home = Path::new("/var/lib/router $cash%");
        let config = PathBuf::from("/var/lib/router-fixture $cash%/.soulsteads/router/config.yaml");
        let account = Account {
            name: "router".into(),
            home: PathBuf::from("/var/lib/router-home $cash%"),
        };

        let user = unit_text(executable, &config, Scope::User, None, config_home, None).unwrap();
        assert!(user.contains("Environment=\"XDG_CONFIG_HOME=/var/lib/router $cash%%\""));
        assert!(user.contains("ExecStart=\"/opt/router $$cash%%/soulsteads-router\" \"/var/lib/router-fixture $$cash%%/.soulsteads/router/config.yaml\""));
        assert!(user.contains("RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX"));
        assert!(user.contains("WantedBy=default.target"));
        assert!(!user.contains("ProtectSystem="));
        assert!(!user.contains("ProtectHome="));
        assert!(!user.contains("ReadWritePaths="));
        assert!(!user.contains("PrivateTmp="));

        let system = unit_text(
            executable,
            Path::new(crate::layout::SYSTEM_CONFIG),
            Scope::System,
            Some(&account),
            config_home,
            None,
        )
        .unwrap();
        assert!(system.contains("User=router"));
        assert!(system.contains("Environment=\"HOME=/var/lib/router-home $cash%%\""));
        assert!(system.contains("ReadWritePaths=\"/etc/soulsteads/router\""));
        assert!(system.contains("RuntimeDirectory=soulsteads-router"));
        assert!(system.contains("RuntimeDirectoryMode=0700"));
        assert!(system.contains("StateDirectory=soulsteads/router"));
        assert!(system.contains("StateDirectoryMode=0700"));
        assert!(system.contains("ExecStartPre=") && system.contains(crate::layout::SYSTEM_CONFIG));
        assert!(system.contains("ProtectSystem=strict"));
        assert!(system.contains("ProtectHome=read-only"));
        assert!(system.contains("PrivateTmp=yes"));
        assert!(system.contains("WantedBy=multi-user.target"));
    }

    #[test]
    fn dashboard_is_optional_user_only_and_preserves_special_paths() {
        let parse_args =
            |args: &[&str]| parse(&args.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(parse_args(&["install"]).unwrap().dashboard_port.is_none());
        assert!(parse_args(&["install", "--require-setup-code"]).is_err());
        assert!(
            parse_args(&["install", "--dashboard", "--require-setup-code"])
                .unwrap()
                .require_setup_code
        );
        assert_eq!(
            parse_args(&["install", "--dashboard"])
                .unwrap()
                .dashboard_port,
            Some(4012)
        );
        for args in [
            &["install", "--dashboard-port", "65536"][..],
            &["install", "--dashboard-port", "0"],
            &["install", "--dashboard-port"],
            &["install", "--dashboard", "--dashboard-port", "4444"],
            &["install", "--system", "--dashboard"],
        ] {
            assert!(parse_args(args).is_err());
        }
        let binary = Path::new("/bin/router");
        let config = Path::new("/home/a & $50%/router/config.yaml");
        let mut console = Dashboard::for_policy(config, 4408).unwrap();
        console.require_setup_code = true;
        let home = Path::new("/home/a");
        let unit = unit_text(binary, config, Scope::User, None, home, Some(&console)).unwrap();
        assert!(
            unit.contains("SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR=/home/a & $50%%/router/dashboard")
        );
        assert!(unit.contains("SOULSTEADS_ROUTER_DASHBOARD_PORT=4408"));
        assert!(unit.contains("SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE=1"));
        assert!(unit.contains("UMask=0077"));
        let plist = launchd_plist(binary, config, home, Some(&console)).unwrap();
        assert!(plist.contains("/home/a &amp; $50%/router/dashboard"));
        assert!(plist.contains("SOULSTEADS_ROUTER_DASHBOARD_PORT</key><string>4408"));
        assert!(plist.contains("SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE</key><string>1"));
        assert!(!unit.contains("setup-code"));
        assert!(!plist.contains("client.key"));
    }

    #[test]
    fn write_failure_does_not_remove_the_created_final_name() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = File::open(temporary.path()).unwrap();
        let name = "soulsteads-router.service";

        // The test-only forced write failure represents a late I/O fault. The
        // final name must remain untouched after that fault: unlinking it could
        // remove a replacement created after the exclusive open.
        FORCE_NEXT_UNIT_WRITE_FAILURE.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(write_new(&directory, name, b"unit").is_err());
        assert!(temporary.path().join(name).exists());
    }
}
