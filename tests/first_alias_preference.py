"""Qualify first-endpoint alias suggestions in a disposable real browser."""
import os
from pathlib import Path
import sys
import tempfile
import subprocess

from first_endpoint_setup import fixture_backend, run_browser, unused_port

binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/soulsteads-router").resolve())
previous = os.environ.pop("SOULSTEADS_ROUTER_FIRST_ALIAS", None)
try:
    with fixture_backend(complete_chat=True, client_tokens=16) as port:
        for label, preference in [("default", None), ("configured", "local-chat")]:
            with tempfile.TemporaryDirectory(prefix="rfa-", dir="/tmp") as directory:
                if preference is None:
                    os.environ.pop("SOULSTEADS_ROUTER_FIRST_ALIAS", None)
                else:
                    os.environ["SOULSTEADS_ROUTER_FIRST_ALIAS"] = preference
                run_browser(binary, Path(directory).resolve(), port)
                print(f"PASS: {label} first alias behavior")
    with tempfile.TemporaryDirectory(prefix="rfa-invalid-", dir="/tmp") as directory:
        state = Path(directory).resolve() / "router"
        subprocess.run([binary, "setup", "init", str(state), "--port", str(unused_port())],
                       check=True, capture_output=True, timeout=10)
        env = dict(os.environ, SOULSTEADS_ROUTER_FIRST_ENDPOINT="1",
                   SOULSTEADS_ROUTER_FIRST_ALIAS="INVALID ALIAS",
                   SOULSTEADS_ROUTER_DASHBOARD_PORT=str(unused_port()),
                   SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR=str(state / "dashboard"))
        result = subprocess.run([binary, str(state / "config.yaml")], env=env,
                                capture_output=True, text=True, timeout=15)
        assert result.returncode != 0 and "SOULSTEADS_ROUTER_FIRST_ALIAS" in result.stderr, result.stderr
        assert not (state / "dashboard").exists()
        print("PASS: invalid first alias is refused before dashboard state is created")
finally:
    if previous is None:
        os.environ.pop("SOULSTEADS_ROUTER_FIRST_ALIAS", None)
    else:
        os.environ["SOULSTEADS_ROUTER_FIRST_ALIAS"] = previous
