"""Actual local Router first-run UI, responsive views and staged endpoint lifecycle.

Screenshots contain disposable fixture metadata only. No live provider accounts.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from dashboard_http import MODEL, fixture_backend
from first_endpoint_setup import INFERENCE_PORT, ORIGIN, catalog, request, start

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("--screenshots", type=Path)
    parser.add_argument("--baseline", action="store_true", help="Capture the pre-refresh UI without new view assertions.")
    args = parser.parse_args()
    binary = str(Path(args.binary).resolve())
    driver = Path(__file__).resolve().with_name("dashboard_workspace_layout.mjs")
    output = args.screenshots.resolve() if args.screenshots else None
    if output:
        output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="rui-", dir="/tmp") as directory, fixture_backend(complete_chat=True, client_tokens=16) as backend:
        root = Path(directory)
        state = root / "router"
        subprocess.run([binary, "setup", "init", str(state), "--port", str(INFERENCE_PORT)],
                       check=True, capture_output=True, timeout=10)
        account = {"username": "layout-fixture", "password": "layout synthetic password only"}
        endpoint = {"alias": "layout-chat", "base_url": f"http://127.0.0.1:{backend}/v1", "model": MODEL, "context_limit": 8192}
        browser_env = os.environ | {"HOME": str(root), "SOULSTEADS_LAYOUT_MODE": "baseline" if args.baseline else "focused"}
        if output:
            browser_env["SOULSTEADS_LAYOUT_SCREENSHOTS"] = str(output)
        def browser(phase, fixture):
            subprocess.run(["node", str(driver), ORIGIN, phase], cwd=root, env=browser_env, input=json.dumps(fixture), text=True, check=True, timeout=80)
        client_key = (state / "client.key").read_text().strip()
        with start(binary, state):
            code = (state / "dashboard" / "setup-code").read_text().strip()
            browser("save", account | {"code": code, "endpoint": endpoint})
            assert catalog(client_key) == [], "a saved endpoint is not yet an active route"
        with start(binary, state):
            assert sorted(catalog(client_key)) == ["auto", "layout-chat"]
            for _ in range(50):
                status, headers, _ = request(INFERENCE_PORT, "/v1/chat/completions", "POST",
                    {"model": "auto", "max_tokens": 16, "messages": [{"role":"user","content":"Hi fixture"}]},
                    {"Authorization": f"Bearer {client_key}"})
                if status == 200:
                    break
                assert status in (429,503), status
                time.sleep(0.1)
            else:
                raise AssertionError("controlled local model never replied")
            browser("active", account | {"endpoint": endpoint, "request_id": headers["x-request-id"]})
            assert sorted(catalog(client_key)) == ["auto", "layout-chat"], "removal remains staged until restart"
        with start(binary, state):
            assert catalog(client_key) == [], "staged endpoint removal takes effect at explicit restart"
    print("Router actual UI lifecycle: enrolled, discovered, saved, restarted, controlled reply, staged removal, restarted empty.")

if __name__ == "__main__":
    main()
