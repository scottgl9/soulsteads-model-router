"""Exercise CLI parsing without contacting the user's desktop or service manager."""
import os
from pathlib import Path
import plistlib
import socket
import subprocess
import sys
import tempfile

binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/soulsteads-router").resolve())

# The default macOS temporary path can exceed the Unix socket limit after
# setup appends the policy filename. Resolve /tmp before Router checks parents.
with tempfile.TemporaryDirectory(prefix="router-cli-", dir="/tmp") as temporary:
    home = Path(temporary).resolve()
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"))
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "SOULSTEADS_ROUTER_CONFIG"):
        env.pop(name, None)

    def run(*args, umask=-1):
        return subprocess.run(
            [binary, *args], env=env, capture_output=True, text=True, timeout=10, umask=umask
        )

    assert run("app", "--help").returncode == 0
    for args in [
        ("app", "--port", "0"),
        ("app", "--port", "1234", "--port", "2345"),
        ("app", "--open-setup", "relative/open-setup.html"),
        ("app", "--unknown"),
        ("service", "uninstall"),
        ("service", "status", "--bogus"),
    ]:
        assert run(*args).returncode != 0, args

    (home / ".soulsteads").mkdir(mode=0o700)
    with socket.socket() as listener, socket.socket() as console:
        listener.bind(("127.0.0.1", 0))
        console.bind(("127.0.0.1", 0))
        inference = str(listener.getsockname()[1])
        dashboard = str(console.getsockname()[1])

    setup = run("setup", "init", str(home / ".soulsteads/router"), "--port", inference, umask=0o002)
    assert setup.returncode == 0, setup.stderr
    install = run("service", "install", "--user", "--dashboard-port", dashboard, umask=0o002)
    assert install.returncode == 0, install.stderr

    if sys.platform == "darwin":
        unit = home / "Library/LaunchAgents/org.soulsteads.router.plist"
    else:
        unit = home / ".config/systemd/user/soulsteads-router.service"
    path = unit
    while path != home:
        assert not path.is_symlink() and path.stat().st_mode & 0o022 == 0, path
        path = path.parent
    assert unit.is_file(), unit
    if sys.platform == "darwin":
        plist = plistlib.loads(unit.read_bytes())
        assert plist["Label"] == "org.soulsteads.router"
        assert plist["EnvironmentVariables"]["SOULSTEADS_ROUTER_DASHBOARD_PORT"] == dashboard
    else:
        assert f'SOULSTEADS_ROUTER_DASHBOARD_PORT={dashboard}"' in unit.read_text()
    print("PASS Router CLI parsing and safe fresh service files with umask 0002")
