#!/usr/bin/env python3
"""Exercise service installation without loading a service or contacting a provider."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import pwd
import shutil
import subprocess
import sys
import tempfile


def invoke(binary: Path, env: dict[str, str], *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(binary), "service", "install", *args],
        env=env,
        text=True,
        capture_output=True,
        timeout=15,
        check=False,
    )


def check_install(binary: Path, env: dict[str, str], unit: Path, victim: Path) -> bytes:
    first = invoke(binary, env, "--user")
    if first.returncode:
        raise SystemExit(f"user install failed: {first.stderr}")
    initial = unit.read_bytes()
    second = invoke(binary, env, "--user")
    if second.returncode == 0 or not unit.is_file() or unit.read_bytes() != initial:
        raise SystemExit("second user install did not preserve the existing unit")

    unit.unlink()
    victim.write_text("unchanged", encoding="utf-8")
    unit.symlink_to(victim)
    symlinked = invoke(binary, env, "--user")
    if symlinked.returncode == 0 or not unit.is_symlink() or unit.readlink() != victim:
        raise SystemExit("user install did not preserve the symlinked unit")
    if victim.read_text(encoding="utf-8") != "unchanged":
        raise SystemExit("user install changed the symlink target")
    return initial


def check_launch_agent(binary: Path, root: Path) -> None:
    home = root / "home"
    xdg = root / "xdg config & < >"
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(xdg))
    env.pop("SOULSTEADS_ROUTER_CONFIG", None)
    label = "org.soulsteads.router"
    unit = home / "Library" / "LaunchAgents" / f"{label}.plist"

    preview = invoke(binary, env, "--user", "--dry-run")
    if preview.returncode:
        raise SystemExit(f"user preview failed: {preview.stderr}")
    if preview.stdout.splitlines()[0:1] != [f"Would install {unit}"]:
        raise SystemExit("user preview did not target the LaunchAgents directory")
    if any(root.iterdir()):
        raise SystemExit("user --dry-run unexpectedly wrote to the fixture")

    dashboard = invoke(binary, env, "--user", "--dashboard", "--dry-run")
    preview_plist = plistlib.loads(dashboard.stdout.split("\n\n", 1)[1].encode())
    console = preview_plist["EnvironmentVariables"]
    assert console["SOULSTEADS_ROUTER_DASHBOARD_PORT"] == "4012"
    assert console["SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR"] == str(home / ".soulsteads/router/dashboard")
    assert not unit.exists()
    plist = plistlib.loads(check_install(binary, env, unit, root / "victim"))
    if plist["Label"] != label or plist["RunAtLoad"] is not True:
        raise SystemExit("unexpected LaunchAgent label or login behavior")
    if plist["ProgramArguments"] != [str(binary), str(home / ".soulsteads" / "router" / "config.yaml")]:
        raise SystemExit("LaunchAgent did not preserve the executable and new product policy paths")
    if plist["EnvironmentVariables"]["XDG_CONFIG_HOME"] != str(xdg):
        raise SystemExit("LaunchAgent did not preserve XDG_CONFIG_HOME")


def check_private_service(binary: Path, root: Path) -> None:
    home = root / "private"
    home.mkdir(mode=0o700)
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME="")
    env.pop("SOULSTEADS_ROUTER_CONFIG", None)
    option = "--private-executable"
    account = pwd.getpwuid(os.getuid()).pw_name
    for flags in [("--system", "--run-as", account, option), (option, option)]:
        assert invoke(binary, env, *flags, "--dry-run").returncode != 0
        assert invoke(binary, env, *flags).returncode != 0
    flags = ["--user", option, "--dashboard-port", "4412", "--require-setup-code"]
    if sys.platform != "linux":
        assert invoke(binary, env, *flags, "--dry-run").returncode != 0
        assert not any(home.iterdir())
        return

    # Exercise both build-tree and installed permissions under any shell umask.
    installed = root / "soulsteads-router"
    shutil.copyfile(binary, installed)
    installed.chmod(0o775)
    assert invoke(installed, env, *flags, "--dry-run").returncode != 0
    installed.chmod(0o755)
    preview = invoke(installed, env, *flags, "--dry-run")
    assert preview.returncode == 0, preview.stderr
    assert not any(home.iterdir())
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    executable = home / ".soulsteads/services/soulsteads-router" / digest / "soulsteads-router"
    unit = home / ".config/systemd/user/soulsteads-router.service"
    assert preview.stdout.startswith(f"Would install {unit}\n\n")
    expected = preview.stdout.split("\n\n", 1)[1].removesuffix("\n")
    assert f'ExecStartPre="{executable}" --check-config ' in expected
    assert f'ExecStart="{executable}" ' in expected
    assert 'SOULSTEADS_ROUTER_DASHBOARD_PORT=4412' in expected
    assert 'SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE=1' in expected

    policy = home / ".soulsteads/router"
    subprocess.run([installed, "setup", "init", "--port", "4411"], env=env,
                   capture_output=True, check=True, timeout=15)
    result = invoke(installed, env, *flags)
    assert result.returncode == 0, result.stderr
    assert unit.read_text() == expected
    assert executable.read_bytes() == binary.read_bytes()
    assert executable.stat().st_mode & 0o777 == 0o700
    receipt = executable.parent / (hashlib.sha256(unit.read_bytes()).hexdigest() + ".service")
    assert receipt.read_bytes() == unit.read_bytes()
    assert receipt.stat().st_mode & 0o777 == 0o600
    assert (policy / "client.key").read_text().strip() not in result.stdout
    assert not (policy / "dashboard").exists()
    assert invoke(installed, env, *flags).returncode != 0
    assert unit.read_text() == expected
    assert invoke(installed, env, "--user").returncode != 0
    assert unit.read_text() == expected


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True, type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    if not binary.is_file():
        raise SystemExit(f"binary is not a regular file: {binary}")
    if os.getuid() == 0:
        raise SystemExit("fixture requires a non-root invoking account")

    with tempfile.TemporaryDirectory() as temporary:
        check_private_service(binary, Path(temporary).resolve())

    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary).resolve()
        if sys.platform == "darwin":
            check_launch_agent(binary, root)
            return

        account = pwd.getpwuid(os.getuid()).pw_name
        xdg = root / "xdg config $percent%"
        env = dict(os.environ, HOME=str(root / "home"), XDG_CONFIG_HOME=str(xdg))
        env.pop("SOULSTEADS_ROUTER_CONFIG", None)
        expected_config = root / "home" / ".soulsteads" / "router" / "config.yaml"

        empty = dict(env, XDG_CONFIG_HOME="")
        default_unit = root / "home" / ".config/systemd/user/soulsteads-router.service"
        preview = invoke(binary, empty, "--user", "--dry-run")
        if preview.returncode or preview.stdout.splitlines()[:1] != [f"Would install {default_unit}"]:
            raise SystemExit(f"empty XDG_CONFIG_HOME did not select the default unit: {preview.stderr}")
        status = subprocess.run(
            [str(binary), "service", "status", "--json"], env=empty,
            capture_output=True, text=True, timeout=15, check=True,
        )
        if json.loads(status.stdout)["installed"] is not False or any(root.iterdir()):
            raise SystemExit("unexpected service state or side effects in the empty home")
        if invoke(binary, dict(env, XDG_CONFIG_HOME="relative"), "--user", "--dry-run").returncode == 0:
            raise SystemExit("relative XDG_CONFIG_HOME must still be rejected")

        user_preview = invoke(binary, env, "--user", "--dry-run")
        if user_preview.returncode:
            raise SystemExit(f"user preview failed: {user_preview.stderr}")
        serialized_config = str(expected_config).replace("$", "$$").replace("%", "%%")
        if serialized_config not in user_preview.stdout:
            raise SystemExit("user preview did not use the absolute Soulsteads policy path")
        if "Environment=\"XDG_CONFIG_HOME=" not in user_preview.stdout:
            raise SystemExit("user preview did not quote the environment assignment")
        explicit = root / "policy $percent%" / "config.yaml"
        explicit_env = dict(env, SOULSTEADS_ROUTER_CONFIG=str(explicit))
        explicit_preview = invoke(binary, explicit_env, "--user", "--dry-run")
        if explicit_preview.returncode or str(explicit).replace("$", "$$").replace("%", "%%") not in explicit_preview.stdout:
            raise SystemExit("user preview did not safely serialize literal ExecStart arguments")
        for directive in ("ProtectSystem=", "ProtectHome=", "ReadWritePaths=", "PrivateTmp="):
            if directive in user_preview.stdout:
                raise SystemExit(f"user preview contains namespace-dependent sandboxing: {directive}")
        if "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX" not in user_preview.stdout:
            raise SystemExit("user preview did not retain supported IPv4, IPv6, and Unix sockets")
        if "WantedBy=default.target" not in user_preview.stdout:
            raise SystemExit("user preview did not target the user default target")
        if (xdg / "systemd").exists():
            raise SystemExit("user --dry-run unexpectedly wrote a unit")

        dashboard = invoke(binary, explicit_env, "--dashboard-port", "4412", "--dry-run")
        assert dashboard.returncode == 0
        assert 'Environment="SOULSTEADS_ROUTER_DASHBOARD_PORT=4412"' in dashboard.stdout
        assert str(explicit.parent / "dashboard").replace("%", "%%") in dashboard.stdout
        assert "SOULSTEADS_ROUTER_FIRST_ENDPOINT=1" in dashboard.stdout
        assert "SOULSTEADS_ROUTER_DASHBOARD_PORT" not in user_preview.stdout
        assert invoke(binary, env, "--user", "--dashboard").returncode != 0
        assert not (xdg / "systemd").exists()
        init = subprocess.run([str(binary), "setup", "init", str(root / "router"), "--port", "4412"],
                              env=env, check=True, capture_output=True, text=True, timeout=10)
        assert init.returncode == 0
        managed = dict(env, SOULSTEADS_ROUTER_CONFIG=str(root / "router/config.yaml"))
        conflict = invoke(binary, managed, "--dashboard-port", "4412")
        assert conflict.returncode != 0 and "different ports" in conflict.stderr
        assert not (xdg / "systemd").exists()
        other = root / "dashboard-service"
        installed = invoke(binary, dict(managed, XDG_CONFIG_HOME=str(other)), "--dashboard")
        assert installed.returncode == 0, installed.stderr
        assert "http://127.0.0.1:4012/dashboard" in installed.stdout
        assert not (root / "router/dashboard").exists()
        assert (root / "router/client.key").read_text().strip() not in installed.stdout
        system_preview = invoke(binary, env, "--system", "--run-as", account, "--dry-run")
        if system_preview.returncode:
            raise SystemExit(f"system preview failed: {system_preview.stderr}")
        if "/etc/systemd/system/soulsteads-router.service" not in system_preview.stdout:
            raise SystemExit("system preview did not use the fixed unit directory")
        if f"User={account}" not in system_preview.stdout:
            raise SystemExit("system preview did not set the requested non-root account")
        for directive in ("ProtectSystem=strict", "ProtectHome=read-only", "ReadWritePaths=", "PrivateTmp=yes",
                          "/etc/soulsteads/router/config.yaml", "RuntimeDirectory=soulsteads-router",
                          "RuntimeDirectoryMode=0700", "StateDirectory=soulsteads/router", "StateDirectoryMode=0700"):
            if directive not in system_preview.stdout:
                raise SystemExit(f"system preview omitted system sandboxing: {directive}")
        if "WantedBy=multi-user.target" not in system_preview.stdout:
            raise SystemExit("system preview did not target multi-user.target")

        unit = xdg / "systemd" / "user" / "soulsteads-router.service"
        check_install(binary, env, unit, root / "victim")


if __name__ == "__main__":
    main()
