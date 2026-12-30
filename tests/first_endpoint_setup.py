"""Exercise durable setup, owner registration, and unchanged inference auth."""

import argparse
import contextlib
from concurrent.futures import ThreadPoolExecutor
from copy import deepcopy
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
from threading import Barrier, Event, Lock, Thread
import time
from dashboard_http import MODEL, fixture_backend

def unused_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


INFERENCE_PORT = unused_port()
DASHBOARD_PORT = unused_port()
ORIGIN = f"http://127.0.0.1:{DASHBOARD_PORT}"
FORM = "/dashboard/setup/endpoints"


def request(port, path, method="GET", data=None, headers=None):
    headers = dict(headers or {})
    body = json.dumps(data) if data is not None else None
    if body is not None:
        headers["Content-Type"] = "application/json"
    with contextlib.closing(http.client.HTTPConnection("127.0.0.1", port, timeout=5)) as conn:
        conn.request(method, path, body, headers)
        result = conn.getresponse()
        return result.status, result.headers, result.read()


def manage(path, payload, cookie=None):
    headers = {"Origin": ORIGIN}
    if cookie:
        headers["Cookie"] = cookie
    for _ in range(25):
        response = request(DASHBOARD_PORT, path, "POST", payload, headers)
        if response[0] != 429:
            return response
        time.sleep(0.1)
    raise AssertionError("unexpected login rate limit")


@contextlib.contextmanager
def start(binary, directory, *, onboarding=True, termination=signal.SIGINT):
    env = dict(os.environ)
    env.pop("SOULSTEADS_ROUTER_DASHBOARD_AUTH", None)
    env.update(SOULSTEADS_ROUTER_DASHBOARD_PORT=str(DASHBOARD_PORT),
               SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR=str(directory / "dashboard"),
               SOULSTEADS_ROUTER_FIRST_ENDPOINT="1" if onboarding else "0")
    with subprocess.Popen(
        [binary, "./config.yaml"], cwd=directory, env=env, stderr=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
    ) as child:
        try:
            for _ in range(100):
                if child.poll() is not None:
                    raise AssertionError(child.stderr.read().decode())
                try:
                    if request(DASHBOARD_PORT, "/dashboard")[0] == 200:
                        break
                except (ConnectionRefusedError, ConnectionResetError):
                    pass
                time.sleep(0.05)
            else:
                raise AssertionError("Router did not start")
            yield
        finally:
            if child.poll() is None:
                child.send_signal(termination)
                try:
                    child.wait(timeout=6)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait(timeout=5)
        assert child.returncode == 0, "Router must shut down cleanly"
        assert not (directory / "config.yaml.policy.sock").exists(), "policy control socket must be cleaned up"


def catalog(key, port=INFERENCE_PORT):
    status, _, data = request(port, "/v1/models", headers={"Authorization": f"Bearer {key}"})
    assert status == 200
    return [item["id"] for item in json.loads(data)["data"]]


def discovery_readiness(cookie):
    attempted = []
    with fixture_backend(health_status=503, on_post=attempted.append) as unready:
        code, _, body = manage(FORM + "/discover", {
            "base_url": f"http://127.0.0.1:{unready}/v1", "model": MODEL, "probe": True,
        }, cookie)
        assert code == 200
        result = json.loads(body)
        assert (result, attempted) == ({"healthy": False, "live": False, "models": [],
                                        "capabilities": None}, [])
    with fixture_backend(advertise=False) as empty:
        code, _, body = manage(FORM + "/discover", {
            "base_url": f"http://127.0.0.1:{empty}/v1",
        }, cookie)
        assert code == 200
        assert json.loads(body) == {"healthy": True, "live": False, "models": [],
                                    "capabilities": None}


def local_save_rechecks_live_model(cookie, config, endpoint):
    health, model = 200, MODEL
    calls = []

    class Backend(BaseHTTPRequestHandler):
        def log_message(self, format, *args):
            pass

        def do_GET(self):
            calls.append(self.path)
            if self.path == "/health":
                self.send_response(health)
                self.end_headers()
            elif self.path == "/v1/models":
                self.send_response(200)
                self.end_headers()
                self.wfile.write(json.dumps({"data": [{"id": model}]}).encode())
            else:
                self.send_error(404)

        def do_POST(self):
            calls.append(self.path)
            self.send_error(500)

    outcomes = {}
    with ThreadingHTTPServer(("127.0.0.1", 0), Backend) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/v1"
            for drift, status, advertised in [
                ("unready", 503, MODEL), ("stale-model", 200, MODEL + "-replacement"),
            ]:
                health, model = 200, MODEL
                code, _, body = manage(FORM + "/discover", {"base_url": url}, cookie)
                assert code == 200 and json.loads(body) == {
                    "healthy": True, "live": True, "capabilities": None,
                    "models": [{"id": MODEL, "context_limit": None}],
                }
                health, model = status, advertised
                calls.clear()
                before = config.read_bytes()
                code, _, _ = manage(FORM, endpoint | {"alias": drift, "base_url": url}, cookie)
                outcomes[drift] = (code, config.read_bytes() == before, calls[:])
        finally:
            server.shutdown()
            worker.join(timeout=5)
    assert outcomes == {
        "unready": (400, True, ["/health"]),
        "stale-model": (400, True, ["/health", "/v1/models"]),
    }, outcomes


def local_chat_compatibility(cookie, config, endpoint):
    entries = [
        {"id": MODEL, "context_length": 8192},
        {"id": "embedding-fixture"},
        {"id": "owner/embed-v1"},
        {"id": "BAAI/bge-small-en-v1.5"},
        {"id": "opaque-encoder", "model_info": {"mode": "embedding"}},
        {"id": "opaque-rank", "task": "rerank"},
        {"id": "opaque-feature", "capabilities": ["embedding"]},
        {"id": "opaque-metadata", "metadata": {"capabilities": {"chat": False}}},
        {"id": "opaque-endpoint", "supported_endpoints": ["/v1/embeddings"]},
        {"id": "opaque-multiple", "supported_endpoints": ["/v1/embeddings", "/v1/chat/completions"],
         "capabilities": ["chat", "embedding"]},
        {"id": "opaque-bare"},
        {"id": "opaque-empty"},
        {"id": "opaque-oversize"},
        {"id": "opaque-wrong-model"},
        {"id": "opaque-not-completion"},
        {"id": "support-image-chat", "model_info": {"mode": "chat"}},
        {"id": "opaque-duplicate"},
        {"id": "opaque-duplicate", "model_info": {"mode": "embedding"}},
    ]
    calls = []

    class Backend(BaseHTTPRequestHandler):
        def log_message(self, format, *args):
            pass

        def reply(self, body, status=200):
            encoded = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(encoded)))
            self.end_headers()
            self.wfile.write(encoded)

        def do_GET(self):
            calls.append(self.path)
            if self.path == "/health":
                self.reply({})
            elif self.path == "/v1/models":
                self.reply({"data": entries})
            else:
                self.reply({}, 404)

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            calls.append((self.path, body, self.headers.get("Authorization")))
            model = body["model"]
            if model == "opaque-bare":
                return self.reply({"error": "synthetic private backend diagnostic"}, 400)
            reply = {"model": model, "object": "chat.completion", "choices": [{"index": 0,
                     "finish_reason": "stop", "message": {"role": "assistant", "content": "OK"}}]}
            if model == "opaque-wrong-model":
                reply["model"] = MODEL
            if model == "opaque-not-completion":
                reply["choices"][0]["finish_reason"] = "tool_calls"
            if model == "opaque-empty":
                reply["choices"][0]["message"]["content"] = " \n"
            if model == "opaque-oversize":
                reply["unused"] = "x" * (256 * 1024)
            self.reply(reply)

    hidden = ["embedding-fixture", "owner/embed-v1", "BAAI/bge-small-en-v1.5", "opaque-encoder", "opaque-rank",
              "opaque-feature", "opaque-metadata", "opaque-endpoint", "opaque-duplicate"]
    failed = ["opaque-bare", "opaque-empty", "opaque-oversize", "opaque-wrong-model", "opaque-not-completion"]
    admitted = ["opaque-multiple", "support-image-chat"]
    outcomes = {}
    with ThreadingHTTPServer(("127.0.0.1", 0), Backend) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/v1"
            status, _, body = manage(FORM + "/discover", {"base_url": url}, cookie)
            assert status == 200, (status, body)
            outcomes["discovery"] = ([item["id"] for item in json.loads(body)["models"]], calls[:])
            owner = {"Cookie": cookie, "Origin": ORIGIN}
            for index, model in enumerate(hidden + failed + admitted):
                alias = f"compat-{index}"
                before = config.read_bytes()
                calls.clear()
                status, _, data = manage(FORM, endpoint | {"model": model, "alias": alias, "base_url": url,
                                                          "api_key": "-".join(("sk", "synthetic-never-send-to-local"))}, cookie)
                outcomes[model] = (status, config.read_bytes() == before, deepcopy(calls))
                assert b"synthetic private backend diagnostic" not in data
                if status == 201:
                    assert request(DASHBOARD_PORT, FORM, "DELETE", {"alias": alias}, owner)[0] == 204
                assert config.read_bytes() == before
        finally:
            server.shutdown()
            worker.join(timeout=5)

    listing = ["/health", "/v1/models"]

    proof = lambda model: ("/v1/chat/completions", {"model": model, "messages": [
        {"role": "user", "content": "Reply with OK"}], "max_tokens": 256, "stream": False}, None)
    assert outcomes == {
        "discovery": (sorted([MODEL, *failed, *admitted]), listing),
        **{model: (400, True, listing) for model in hidden},
        **{model: (400, True, [*listing, proof(model)]) for model in failed},
        **{model: (201, False, [*listing, proof(model)]) for model in admitted},
    }, outcomes


def cloud_save_requires_consent(cookie, config):
    cloud = {"alias": "cloud-consent", "base_url": "https://api.openai.com/v1", "provider": "openai",
             "model": "gpt-4.1-mini", "context_limit": 8192}
    before = config.read_bytes()
    for body in (cloud, cloud | {"allow_billed_chat_check": False}):
        status, _, result = manage(FORM, body, cookie)
        assert (status, json.loads(result)) == (
            400, {"error": "Allow one potentially billed OpenAI text chat check before saving."},
        ), (status, result)
        assert config.read_bytes() == before
        assert not config.with_name("openai-cloud-consent.key").exists()


def discovery_and_save_share_check_budget(cookie, config, endpoint):
    calls = []
    lock, held, release = Lock(), Event(), Event()

    class Backend(BaseHTTPRequestHandler):
        def log_message(self, format, *args):
            pass

        def do_GET(self):
            with lock:
                calls.append(self.path)
                count = calls.count("/v1/models")
            if self.path == "/v1/models" and count <= 2:
                if count == 2:
                    held.set()
                if not release.wait(timeout=4):
                    return self.send_error(503)
            self.send_response(200)
            self.end_headers()
            if self.path == "/v1/models":
                self.wfile.write(json.dumps({"data": [{"id": MODEL}]}).encode())

        def do_POST(self):
            with lock:
                calls.append(self.path)
            self.send_error(400)

    with ThreadingHTTPServer(("127.0.0.1", 0), Backend) as server, ThreadPoolExecutor(2) as pool:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        discover = FORM + "/discover"
        url = {"base_url": f"http://127.0.0.1:{server.server_port}/v1"}
        save = endpoint | url | {"alias": "check-budget"}
        headers = {"Origin": ORIGIN, "Cookie": cookie}
        before = config.read_bytes()
        try:
            first = pool.submit(request, DASHBOARD_PORT, discover, "POST", url, headers)
            second = pool.submit(request, DASHBOARD_PORT, FORM, "POST", save, headers)
            assert held.wait(3), "one discovery and one save should occupy both check slots"
            try:
                excess = [request(DASHBOARD_PORT, path, "POST", body, headers)[0]
                          for path, body in [(discover, url), (FORM, save)]]
                with lock:
                    calls_while_held = sorted(calls)
            finally:
                release.set()
            assert (excess, calls_while_held) == ([429, 429], ["/health"] * 2 + ["/v1/models"] * 2), (
                excess, calls_while_held,
            )
            assert (first.result(timeout=5)[0], second.result(timeout=5)[0]) == (200, 400)
            assert request(DASHBOARD_PORT, discover, "POST", url, headers)[0] == 200
            assert config.read_bytes() == before
        finally:
            release.set()
            server.shutdown()
            worker.join(timeout=5)


def run(binary, parent, port):
    home = parent / "user"
    state = home / ".soulsteads" / "router"
    home.mkdir(mode=0o700)
    status_env = dict(os.environ, HOME=str(home))
    status_env.pop("SOULSTEADS_ROUTER_CONFIG", None)
    endpoint = {"alias": "local-chat", "base_url": f"http://127.0.0.1:{port}/v1",
                "model": MODEL, "context_limit": 8192}
    account = {"username": "router-owner", "password": "test-only router owner password"}
    cli = lambda *args: subprocess.run([binary, "setup", *map(str, args)], check=True,
                                       capture_output=True, timeout=10)
    long_state = parent / ("nested-" + "x" * 110)
    refusal = subprocess.run([binary, "setup", "init", str(long_state)],
                             capture_output=True, text=True, timeout=10)
    assert refusal.returncode != 0 and "control socket path is too long" in refusal.stderr
    assert not long_state.exists(), "setup must reject a long path before creating credentials"
    victim = parent / "unrelated"
    victim.mkdir(mode=0o700)
    state.parent.symlink_to(victim)
    refused = subprocess.run([binary, "setup", "init"], env=status_env,
                             capture_output=True, timeout=10)
    assert refused.returncode != 0 and not list(victim.iterdir())
    state.parent.unlink()
    subprocess.run([binary, "setup", "init", "--port", str(INFERENCE_PORT)], env=status_env, check=True, capture_output=True, timeout=10)
    assert (home / ".soulsteads").stat().st_mode & 0o777 == 0o700
    config = state / "config.yaml"
    assert config.is_file(), "setup init must generate the normal config.yaml"
    initial_policy = config.read_bytes()
    key_file = state / "client.key"
    key = key_file.read_text().strip()
    assert key_file.stat().st_mode & 0o777 == 0o600
    assert state.stat().st_mode & 0o777 == 0o700
    def check(command):
        return subprocess.run([binary, command, "./config.yaml"], cwd=state,
                              capture_output=True, timeout=10)

    assert check("--check-config").returncode == 0
    # A manually prepared policy must get the same diagnostic before startup.
    long_config = state / ("policy-" + "x" * 110 + ".yaml")
    long_config.write_bytes(initial_policy)
    for command in (["--check-config"], []):
        refusal = subprocess.run([binary, *command, str(long_config)],
                                 capture_output=True, text=True, timeout=10)
        assert refusal.returncode != 0 and "control socket path is too long" in refusal.stderr
        assert "policy activated" not in refusal.stdout
    assert long_config.read_bytes() == initial_policy
    with start(binary, state, onboarding=False, termination=signal.SIGTERM):
        assert manage(FORM, endpoint)[0] == 404
        status = subprocess.run([binary, "status", "--json"], env=status_env,
                                capture_output=True, text=True, timeout=10)
        assert status.returncode == 0, status.stderr
        assert json.loads(status.stdout)
    with start(binary, state):
        assert catalog(key) == []
        assert request(INFERENCE_PORT, "/v1/models")[0] == 401
        assert request(INFERENCE_PORT, FORM, "POST", endpoint)[0] == 404
        assert manage(FORM, endpoint)[0] == 401
        code = (state / "dashboard" / "setup-code").read_text().strip()
        status, headers, _ = manage("/dashboard/setup", account | {"code": code})
        assert status == 204
        cookie = headers["Set-Cookie"].split(";", 1)[0]
        discovery_readiness(cookie)
        h = {"Cookie": cookie}
        assert b"data-first-endpoint" in request(DASHBOARD_PORT, "/dashboard", headers=h)[2]
        first_status = json.loads(request(DASHBOARD_PORT, FORM, headers=h)[2])
        assert first_status["can_save"] and not first_status["endpoints"] and not first_status["pending_restart"]
        assert first_status["client_base_url"] == f"http://127.0.0.1:{INFERENCE_PORT}/v1"
        assert first_status["auto"]["context_limit"] is None and first_status["active_auto"] is None
        assert request(DASHBOARD_PORT, FORM, "POST", endpoint, h | {"Origin": "https://other.invalid"})[0] == 403
        assert request(DASHBOARD_PORT, FORM, "POST", endpoint, {
            "Origin": ORIGIN, "Authorization": f"Bearer {key}",
        })[0] == 401
        assert manage(FORM, endpoint | {"base_url": "http://outside.example:8080/v1"}, cookie)[0] == 400
        assert config.read_bytes() == initial_policy
        edited = initial_policy + b"\n# operator edit\n"
        config.write_bytes(edited)
        assert manage(FORM, endpoint, cookie)[0] == 409
        assert config.read_bytes() == edited
        config.write_bytes(initial_policy)
        assert manage(FORM, endpoint | {"alias": "x" * 59}, cookie)[0] == 400
        assert config.read_bytes() == initial_policy
        assert manage(FORM, endpoint, cookie)[0] == 201
        saved = config.read_bytes()
        assert saved != initial_policy and config.stat().st_mode & 0o777 == 0o600
        assert check("--check-config").returncode == 0
        assert check("reload").returncode != 0, "route and credential changes still require restart"
        assert json.loads(request(DASHBOARD_PORT, FORM, headers={"Cookie": cookie})[2])["pending_restart"] is True
        assert manage(FORM, endpoint, cookie)[0] == 409, "duplicate alias"
        assert config.read_bytes() == saved
        longest_alias = "x" * 58
        assert manage(FORM, endpoint | {"alias": longest_alias}, cookie)[0] == 201
        assert check("--check-config").returncode == 0
        owner = {"Cookie": cookie, "Origin": ORIGIN}
        assert request(DASHBOARD_PORT, FORM, "DELETE", {"alias": longest_alias}, owner)[0] == 204
        assert config.read_bytes() == saved, "removal restores the previous managed config"
        local_save_rechecks_live_model(cookie, config, endpoint)
        local_chat_compatibility(cookie, config, endpoint)
        cloud_save_requires_consent(cookie, config)
        discovery_and_save_share_check_budget(cookie, config, endpoint)
        assert catalog(key) == []
    assert not (state / "endpoints.json").exists()
    with start(binary, state):
        assert not (state / "dashboard" / "setup-code").exists()
        assert key_file.read_text().strip() == key
        assert catalog(key) == [endpoint["alias"]]
        for _ in range(50):
            status, _, body = request(INFERENCE_PORT, "/v1/chat/completions", "POST",
                {"model": endpoint["alias"], "max_tokens": 16, "messages":[{"role":"user","content":"Hi"}]},
                {"Authorization": f"Bearer {key}"})
            if status == 200:
                break
            assert status in (429, 503), (status, body)
            time.sleep(0.1)
        else:
            raise AssertionError("registered route never became ready")
        assert json.loads(body)["choices"][0]["message"]["content"] == "ok"
        status, headers, _ = manage("/dashboard/login", account)
        assert status == 204
        cookie = headers["Set-Cookie"].split(";", 1)[0]
        assert b"data-first-endpoint" in request(DASHBOARD_PORT, "/dashboard", headers={"Cookie": cookie})[2]
        setup = json.loads(request(DASHBOARD_PORT, FORM, headers={"Cookie": cookie})[2])
        assert setup["pending_restart"] is False
        assert [item["alias"] for item in setup["endpoints"]] == [endpoint["alias"]]
        assert manage(FORM, endpoint, cookie)[0] == 409
        assert request(DASHBOARD_PORT, FORM, "DELETE", {"alias": endpoint["alias"]}, {"Cookie": cookie, "Origin": ORIGIN})[0] == 204
        setup = json.loads(request(DASHBOARD_PORT, FORM, headers={"Cookie": cookie})[2])
        assert setup["pending_restart"] is True and setup["endpoints"] == []
        assert catalog(key) == [endpoint["alias"]], "removal is not active until restart"
    with start(binary, state):
        assert catalog(key) == []

    state = parent / "soulsteads-router"
    cli("init", state, "--port", INFERENCE_PORT)
    config = state / "config.yaml"
    before = config.read_bytes()
    with contextlib.ExitStack() as stack:
        # Reserve a loopback port without listening: the CLI must work offline.
        offline = stack.enter_context(socket.socket())
        offline.bind(("127.0.0.1", 0))
        args = [binary, "setup", "add-endpoint", str(state), "cli-chat",
                f"http://127.0.0.1:{offline.getsockname()[1]}/v1", endpoint["model"], "8192"]
        original = parent / "original.yaml"
        config.rename(original)
        for link in (config.symlink_to, lambda p: os.link(p, config)):
            link(original)
            assert subprocess.run(args, capture_output=True, timeout=10).returncode != 0
            assert original.read_bytes() == before
            config.unlink()
        original.rename(config)
        writers = [stack.enter_context(subprocess.Popen(args, stdout=subprocess.DEVNULL,
                                                        stderr=subprocess.DEVNULL)) for _ in range(2)]
        try:
            assert sorted(p.wait(timeout=10) == 0 for p in writers) == [False, True]
        finally:
            for writer in writers:
                if writer.poll() is None:
                    writer.kill()
                    writer.wait(timeout=5)
    # An explicit setup directory is not the default service policy. Select
    # that exact initialized config while keeping the unit location independent.
    preview = subprocess.run([binary, "service", "install", "--user", "--dry-run"],
                             env=dict(status_env, XDG_CONFIG_HOME=str(parent),
                                      SOULSTEADS_ROUTER_CONFIG=str(config)),
                             capture_output=True, text=True, timeout=10, check=True).stdout
    assert str(state / "config.yaml") in preview and "setup start" not in preview
    with start(binary, state):
        assert catalog((state / "client.key").read_text().strip()) == ["cli-chat"]
    print("PASS: owner-only save, chat model filtering and proof, cloud consent, restart, and offline CLI")


def run_interrupted_setup(binary, parent):
    started, release = Event(), Event()

    class SlowDiscovery(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            started.set()
            release.wait(timeout=10)
            self.send_response(503)
            try:
                self.end_headers()
            except BrokenPipeError:
                pass

    destination = parent / "interrupted"
    # A released ephemeral port can be immediately reused by either backend.
    # Bind both before choosing the Router port so the retry can keep it.
    with (
        ThreadingHTTPServer(("127.0.0.1", 0), SlowDiscovery) as slow,
        auto_backend("retry-fixture") as backend,
    ):
        port = unused_port()
        command = [binary, "setup", "auto", f"http://127.0.0.1:{slow.server_port}",
                   "--directory", str(destination), "--port", str(port)]
        worker = Thread(target=slow.serve_forever, daemon=True)
        worker.start()
        try:
            # A collision must fail preflight, before sending a discovery request.
            busy = subprocess.run([*command[:-1], str(slow.server_port)],
                                  capture_output=True, text=True, timeout=10)
            assert busy.returncode != 0 and "Choose --port" in busy.stderr, busy.stderr
            assert not started.is_set() and not destination.exists()
            with subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                                  text=True) as process:
                if not started.wait(timeout=5):
                    if process.poll() is None:
                        process.kill()
                    _, error = process.communicate(timeout=5)
                    raise AssertionError(f"discovery did not start (exit {process.returncode}): {error}")
                process.send_signal(signal.SIGINT)
                assert process.wait(timeout=5) != 0
        finally:
            release.set()
            slow.shutdown()
            worker.join(timeout=5)
        assert not destination.exists()
        command[3] = f"http://127.0.0.1:{backend.server_port}"
        repeated = subprocess.run(command, check=True, capture_output=True, text=True, timeout=20)
        assert "Start Router:" in repeated.stdout
    assert {file.name for file in destination.iterdir()} == {"config.yaml", "client.key"}
    assert not list(parent.glob(".router-setup-*"))
    original = {file.name: file.read_bytes() for file in destination.iterdir()}
    conflict = subprocess.run([binary, "setup", "init", destination, "--port", str(port)],
                              capture_output=True, text=True, timeout=10)
    assert conflict.returncode != 0 and "already exists" in conflict.stderr
    assert {file.name: file.read_bytes() for file in destination.iterdir()} == original
    assert not list(parent.glob(".router-setup-*"))
    empty = parent / "already-created"
    empty.mkdir(mode=0o700)
    original_directory = empty.stat().st_ino
    conflict = subprocess.run([binary, "setup", "init", empty, "--port", str(port)],
                              capture_output=True, text=True, timeout=10)
    assert conflict.returncode != 0 and "already exists" in conflict.stderr
    assert not list(empty.iterdir()) and empty.stat().st_ino == original_directory
    assert not list(parent.glob(".router-setup-*"))
    print("PASS: interrupted discovery leaves no destination; retry publishes both files without replacing a saved policy")


def run_online_cli(binary, parent, upstream_port):
    home = parent / "cli-home"
    home.mkdir(mode=0o700)
    shared = home / ".soulsteads"
    shared.mkdir(mode=0o755)
    shared.chmod(0o755)
    state = shared / "router"
    env = dict(os.environ, HOME=str(home))
    origin = f"http://127.0.0.1:{upstream_port}"

    def invoke(*args):
        return subprocess.run([binary, "setup", *args], env=env, text=True, capture_output=True, timeout=20)

    listing = invoke("discover", origin)
    assert listing.returncode == 0, listing.stderr
    assert json.loads(listing.stdout) == {
        "base_url": origin + "/v1", "models": [{"id": MODEL, "context_limit": None}],
    }
    assert not state.exists()

    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        inference_port = listener.getsockname()[1]
        base = ["connect", origin + "/v1/", "--port", str(inference_port)]
        refused = invoke(*base, "--context", "8192")
        assert refused.returncode != 0 and "Choose --port" in refused.stderr and not state.exists()

    unknown = invoke(*base, "--model", "unknown", "--context", "8192")
    assert unknown.returncode != 0 and "not a selectable chat candidate" in unknown.stderr and not state.exists()
    missing_limit = invoke(*base)
    assert missing_limit.returncode != 0 and "--context" in missing_limit.stderr and not state.exists()

    completed = invoke(*base, "--context", "8192", "--alias", "cli-live", "--lanes", "2")
    assert completed.returncode == 0, completed.stderr
    assert "Verified text chat" in completed.stdout and "Client model alias: cli-live" in completed.stdout
    assert f"http://127.0.0.1:{inference_port}/v1" in completed.stdout
    assert shared.stat().st_mode & 0o777 == 0o755 and state.stat().st_mode & 0o777 == 0o700
    config = state / "config.yaml"
    previous = config.read_bytes()
    policy = json.loads(previous)
    assert policy["port"] == inference_port
    assert policy["routes"][0]["base_url"] == origin + "/v1"
    assert policy["routes"][0]["safe_concurrency"] == 2
    assert policy["routes"][0]["adapter_version"] == "setup-verified-local-text"
    key_file = state / "client.key"
    key = key_file.read_text().strip()
    assert key not in completed.stdout + completed.stderr
    refused = invoke(*base, "--context", "8192")
    assert refused.returncode != 0 and "already exists" in refused.stderr
    assert config.read_bytes() == previous and key_file.read_text().strip() == key

    client_origin = f"http://127.0.0.1:{inference_port}/v1"
    with start(binary, state):
        assert catalog(key, inference_port) == ["cli-live"]
        code = (state / "dashboard" / "setup-code").read_text().strip()
        status, headers, _ = manage("/dashboard/setup", {
            "code": code, "username": "cli-owner", "password": "fixture-only router password",
        })
        assert status == 204
        cookie = headers["Set-Cookie"].split(";", 1)[0]
        status, _, body = manage(FORM + "/discover", {"base_url": client_origin}, cookie)
        assert status == 400 and b"separate from Router" in body
        data = json.loads(request(DASHBOARD_PORT, FORM, headers={"Cookie": cookie})[2])
        assert data["client_base_url"] == client_origin and data["pending_restart"] is False
        for _ in range(50):
            status, _, body = request(inference_port, "/v1/chat/completions", "POST", {
                "model": "cli-live", "max_tokens": 16, "messages": [{"role": "user", "content": "Hi"}],
            }, {"Authorization": f"Bearer {key}"})
            if status == 200:
                assert json.loads(body)["choices"][0]["message"]["content"] == "ok"
                break
            assert status in (429, 503), status
            time.sleep(0.1)
        else:
            raise AssertionError("online CLI endpoint never served chat")
    print("PASS: live CLI discovery and one-step setup, private defaults, custom listener and first reply")


@contextlib.contextmanager
def auto_backend(model):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def reply(self, data, status=200, content_type="application/json"):
            body = data if isinstance(data, bytes) else json.dumps(data).encode()
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == "/health":
                return self.reply({}, 200 if self.server.ready else 503)
            if self.path == "/v1/models":
                return self.reply({"data": [{"id": model, "max_model_len": 8192}]})
            self.reply({}, 404)

        def do_POST(self):
            data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert self.path == "/v1/chat/completions" and data["model"] == model
            prompt = data["messages"][-1]["content"]
            if prompt.startswith("fixture-client-"):
                self.server.attempts.append(prompt)
            if prompt == "fixture-client-overlap" and self.server.overlap is not None:
                self.server.overlap.wait(timeout=5)
            if prompt.startswith("fixture-client-held-") and self.server.hold is not None:
                reached, release = self.server.hold
                reached.wait(timeout=3)
                assert release.wait(timeout=4), "held fixture request was not released"
            if not self.server.ready:
                return self.reply({}, 503)
            if data.get("stream"):
                frames = [
                    {"model": model, "object": "chat.completion.chunk",
                     "choices": [{"index": 0, "delta": {"content": model}, "finish_reason": None}]},
                    {"model": model, "object": "chat.completion.chunk",
                     "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]},
                ]
                sse = "".join(f"data: {json.dumps(frame)}\n\n" for frame in frames) + "data: [DONE]\n\n"
                return self.reply(sse.encode(), content_type="text/event-stream")
            message = {"role": "assistant", "content": model}
            finish = "stop"
            if "tools" in data:
                message = {"role": "assistant", "content": None, "tool_calls": [
                    {"id": "fixture-ping", "type": "function",
                     "function": {"name": "ping", "arguments": "{}"}},
                ]}
                finish = "tool_calls"
            self.reply({"id": "fixture-chat", "model": model, "object": "chat.completion", "created": 1,
                        "choices": [{"index": 0, "finish_reason": finish, "message": message}],
                        "usage": {"prompt_tokens": 4, "completion_tokens": 1, "total_tokens": 5}})

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        server.ready = True
        server.attempts = []
        server.overlap = None
        server.hold = None
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join(timeout=5)


def run_auto_pool(binary, parent):
    state = parent / "auto"
    with auto_backend("fixture-one") as first, auto_backend("fixture-two") as second:
        port = unused_port()
        urls = [f"http://127.0.0.1:{s.server_port}" for s in (first, second)]
        options = ["--directory", state, "--port", str(port), "--stream", "--tools"]
        second.ready = False
        failed = subprocess.run([binary, "setup", "auto", *urls, *options],
                                capture_output=True, text=True, timeout=25)
        assert failed.returncode != 0 and not state.exists(), failed.stderr
        second.ready = True
        subprocess.run([binary, "setup", "auto", *urls, *options],
                       check=True, capture_output=True, timeout=25)
        config = state / "config.yaml"
        key = (state / "client.key").read_text().strip()
        policy = json.loads(config.read_bytes())
        assert policy["auto_alias"] == {"enabled": True, "context_limit": 8192, "tools": True}
        assert set(policy["credentials"][0]["aliases"]) == {"local-1", "local-2", "auto"}
        # The normal policy's shortest refresh interval bounds this failure and recovery check.
        policy["refresh_seconds"] = 30
        config.write_text(json.dumps(policy))
        headers = {"Authorization": f"Bearer {key}", "x-soulsteads-router-session": "auto-fixture-affinity"}

        def chat(prompt, **settings):
            return request(port, "/v1/chat/completions", "POST", {
                "model": "auto", "max_tokens": 16, "messages": [{"role": "user", "content": prompt}],
            } | settings, headers)

        def wait_serving(routes):
            deadline = time.monotonic() + 38
            states = {}
            while time.monotonic() < deadline:
                result = subprocess.run([binary, "status", config, "--json"],
                                        capture_output=True, text=True, timeout=5)
                if result.returncode == 0:
                    states = {name: item["state"] for name, item in json.loads(result.stdout)["routes"].items()}
                    if {name for name, value in states.items() if value == "serving"} == routes:
                        return
                time.sleep(0.2)
            raise AssertionError(f"Expected {routes} serving, saw {states}")

        with start(binary, state):
            wait_serving({"setup-local-1", "setup-local-2"})
            assert sorted(catalog(key, port)) == ["auto", "local-1", "local-2"]
            prompt = "fixture-client-first"
            status, _, body = chat(prompt)
            assert status == 200, body
            preferred = first if prompt in first.attempts else second
            remaining = second if preferred is first else first
            remaining_route = "setup-local-2" if preferred is first else "setup-local-1"
            preferred.ready = False
            prompt = "fixture-client-failover"
            status, headers_out, body = chat(prompt, stream=True)
            assert status == 200 and headers_out.get_content_type() == "text/event-stream", body
            assert b"[DONE]" in body and prompt in remaining.attempts, body
            wait_serving({remaining_route})
            tool = {"type": "function", "function": {"name": "ping", "parameters": {"type": "object"}}}
            status, _, body = chat("fixture-client-tool", tools=[tool], tool_choice="required")
            assert status == 200 and json.loads(body)["choices"][0]["message"]["tool_calls"][0]["function"]["name"] == "ping"
            preferred.ready = True
            wait_serving({"setup-local-1", "setup-local-2"})
        print("PASS: auto pools verified streaming/tool routes and fails over and recovers without a restart")


def run_pool_choices(binary, parent, browser=False):
    """Round-trip saved pool membership without changing direct model grants."""
    state = parent / "pool-choices"
    port = unused_port()
    config = state / "config.yaml"
    account = {"username": "pool-owner", "password": "fixture-only-pool-passphrase"}
    auto_path = "/dashboard/setup/auto"

    def auto(*args, valid=True):
        result = subprocess.run([binary, "setup", "auto", state, *args],
                                capture_output=True, timeout=10)
        assert (result.returncode == 0) == valid, (args, result.stderr)
        return result.stdout

    def inspect():
        before = config.read_bytes()
        raw = auto("--show")
        assert config.read_bytes() == before
        assert key.encode() not in raw and b"127.0.0.1" not in raw and b"key_file" not in raw
        result = json.loads(raw)
        assert [e["alias"] for e in result["endpoints"]] == ["local-1", "local-2"]
        return result["auto"]

    def ui(phase):
        driver = Path(__file__).resolve().with_name("dashboard_workspace_layout.mjs")
        env = os.environ | {"HOME": str(parent), "SOULSTEADS_LAYOUT_MODE": "focused"}
        subprocess.run(["node", driver, ORIGIN, phase], cwd=parent, env=env,
                       input=json.dumps(account), text=True, check=True, timeout=60)

    with auto_backend("pool-one") as first, auto_backend("pool-two") as second:
        urls = [f"http://127.0.0.1:{s.server_port}" for s in (first, second)]
        subprocess.run([binary, "setup", "auto", *urls, "--directory", state, "--port", str(port),
                        "--stream", "--tools", "--lanes", "3"],
                       check=True, capture_output=True, timeout=25)
        key = (state / "client.key").read_text().strip()
        initial = inspect()
        assert initial["candidates"] == ["local-1", "local-2"] and not initial["excluded"]
        before = config.read_bytes()
        for args in (("--exclude", "local-3"), ("--exclude", "local-1,local-2"),
                     ("--exclude", "local-1,local-1"), ("--exclude", "local-1", "--include-all"),
                     ("--exclude", "local-1", "--disable"), ("--show", "--include-all")):
            auto(*args, valid=False)
            assert config.read_bytes() == before
        auto("--exclude", "local-1")
        auto("--context", "4096")
        assert inspect()["excluded"] == ["local-1"]
        auto("--disable")
        assert inspect()["context_limit"] is None and inspect()["excluded"] == ["local-1"]
        auto()
        assert inspect()["candidates"] == ["local-2"]
        auto("--include-all")
        assert not inspect()["excluded"]
        auto("--exclude", "local-1")
        saved = inspect()
        assert saved["excluded"] == ["local-1"] and saved["candidates"] == ["local-2"]
        assert json.loads(config.read_bytes())["credentials"][0]["max_in_flight"] == 6

        def chat(model, target):
            prompt = f"fixture-client-{model}-{target.server_port}"
            for _ in range(50):
                status, _, body = request(port, "/v1/chat/completions", "POST", {
                    "model": model, "max_tokens": 16, "messages": [{"role": "user", "content": prompt}],
                }, {"Authorization": f"Bearer {key}"})
                if status == 200:
                    break
                assert status in (429, 503), body
                time.sleep(0.1)
            assert status == 200 and prompt in target.attempts, body
            assert prompt not in (second if target is first else first).attempts

        with start(binary, state):
            code = (state / "dashboard" / "setup-code").read_text().strip()
            status, headers, _ = manage("/dashboard/setup", account | {"code": code})
            assert status == 204
            cookie = headers["Set-Cookie"].split(";", 1)[0]
            settings = {"enabled": True, "context_limit": 4096, "excluded": ["local-2"],
                        "revision": saved["revision"]}
            for names in (["absent"], ["local-1", "local-2"], ["local-2", "local-2"]):
                assert manage(auto_path, settings | {"excluded": names}, cookie)[0] == 400
            assert saved == inspect()
            chat("auto", second)
            chat("local-1", first)
            if browser:
                ui("pool-edit")
            else:
                assert manage(auto_path, settings, cookie)[0] == 204
            changed = inspect()
            assert changed["context_limit"] == 4096
            assert changed["excluded"] == ["local-2"] and changed["candidates"] == ["local-1"]
            assert manage(auto_path, settings | {"excluded": []}, cookie)[0] == 409
            assert changed == inspect()
            assert sorted(catalog(key, port)) == ["auto", "local-1", "local-2"]
        with start(binary, state):
            chat("auto", first)
            chat("local-2", second)
            if browser:
                ui("pool-active")
        auto("--include-all")
        assert inspect()["candidates"] == ["local-1", "local-2"]
    print("PASS: Auto pool choices survive CLI and dashboard edits, reject stale saves and retain direct aliases")


def run_reserved_capacity(binary, parent):
    """Auto and direct-only aliases share actual local lanes without double-counting."""
    state = parent / "reserved-capacity"
    with auto_backend("pool-model") as pool, auto_backend("reserved-model") as reserved:
        port = unused_port()
        urls = [f"http://127.0.0.1:{backend.server_port}" for backend in (pool, reserved)]
        command = [binary, "setup", "auto"]
        subprocess.run([*command, *urls, "--directory", state, "--port", str(port), "--lanes", "3"],
                       check=True, capture_output=True, timeout=25)
        config = state / "config.yaml"
        key = (state / "client.key").read_text().strip()
        subprocess.run([*command, state, "--exclude", "local-2"], check=True, capture_output=True, timeout=10)

        # A previously generated policy used only the Auto pool's lanes for the
        # shared credential. It remains inspectable and is upgraded on save.
        previous = json.loads(config.read_bytes())
        previous["credentials"][0]["max_in_flight"] = 3
        config.write_text(json.dumps(previous, indent=2, ensure_ascii=False) + "\n")
        before = config.read_bytes()
        result = subprocess.run([*command, state, "--show"], check=True, capture_output=True, timeout=10)
        assert config.read_bytes() == before
        assert json.loads(result.stdout)["auto"]["excluded"] == ["local-2"]
        subprocess.run([*command, state], check=True, capture_output=True, timeout=10)
        assert (state / "client.key").read_text().strip() == key

        def chat(alias, prompt):
            return request(port, "/v1/chat/completions", "POST", {
                "model": alias, "max_tokens": 16,
                "messages": [{"role": "user", "content": prompt}],
            }, {"Authorization": f"Bearer {key}"})

        with start(binary, state):
            for _ in range(50):
                status = subprocess.run([binary, "status", config, "--json"],
                                        capture_output=True, text=True, timeout=5)
                if status.returncode == 0 and all(route["state"] == "serving"
                        for route in json.loads(status.stdout)["routes"].values()):
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("Both fixture backends must qualify")
            released = Event()
            pool_reached, reserved_reached = Barrier(4), Barrier(4)
            pool.hold = (pool_reached, released)
            reserved.hold = (reserved_reached, released)
            with ThreadPoolExecutor(6) as workers:
                try:
                    automatic = [workers.submit(chat, "auto", f"fixture-client-held-auto-{i}") for i in range(3)]
                    pool_reached.wait(timeout=3)
                    # First show a direct request can complete while all Auto
                    # lanes are held. On the old policy this returns 429.
                    status, _, body = chat("local-2", "fixture-client-direct-while-auto-full")
                    assert status == 200, (status, body)
                    # Now hold all reserved lanes too; no extra physical lane
                    # or shared client capacity may be fabricated.
                    direct = [workers.submit(chat, "local-2", f"fixture-client-held-direct-{i}") for i in range(3)]
                    reserved_reached.wait(timeout=3)
                    for alias in ("auto", "local-2"):
                        status, _, body = chat(alias, "fixture-client-over-total-capacity")
                        assert status == 429 and json.loads(body)["error"]["code"] == "class_capacity", (status, body)
                finally:
                    released.set()
                assert [future.result(timeout=5)[0] for future in automatic + direct] == [200] * 6
            assert sorted(pool.attempts) == [f"fixture-client-held-auto-{i}" for i in range(3)]
            assert sorted(reserved.attempts) == ["fixture-client-direct-while-auto-full",
                                                 *[f"fixture-client-held-direct-{i}" for i in range(3)]]
        assert json.loads(config.read_bytes())["credentials"][0]["max_in_flight"] == 6
    print("PASS: reserved direct lanes remain usable with a full Auto pool and total capacity is bounded")


def run_auto_concurrency(binary, parent):
    state = parent / "auto-concurrent"
    with contextlib.ExitStack() as stack:
        backends = [stack.enter_context(auto_backend(f"concurrent-{i}")) for i in range(3)]
        port = unused_port()
        urls = [f"http://127.0.0.1:{backend.server_port}" for backend in backends]
        command = [binary, "setup", "auto"]
        subprocess.run([*command, *urls, "--directory", state, "--port", str(port)],
                       check=True, capture_output=True, timeout=25)
        config = state / "config.yaml"
        key = (state / "client.key").read_text().strip()
        policy = json.loads(config.read_bytes())
        setup_credential = policy["credentials"][0]
        assert setup_credential["name"] == "setup-client"
        assert setup_credential.pop("max_in_flight") == 3
        # Emulate the canonical policy from before the setup-client lane field.
        config.write_text(json.dumps(policy, indent=2, ensure_ascii=False) + "\n")
        subprocess.run([*command, state], check=True, capture_output=True, timeout=15)
        assert json.loads(config.read_bytes())["credentials"][0]["max_in_flight"] == 3
        assert (state / "client.key").read_text().strip() == key

        with start(binary, state):
            for _ in range(50):
                status = subprocess.run([binary, "status", config, "--json"],
                                        capture_output=True, text=True, timeout=5)
                if status.returncode == 0 and all(route["state"] == "serving"
                        for route in json.loads(status.stdout)["routes"].values()):
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("Three concurrent fixture backends did not qualify")
            barrier = Barrier(len(backends))
            for backend in backends:
                backend.overlap = barrier
            def chat():
                return request(port, "/v1/chat/completions", "POST", {
                    "model": "auto", "max_tokens": 16,
                    "messages": [{"role": "user", "content": "fixture-client-overlap"}],
                }, {"Authorization": f"Bearer {key}"})
            with ThreadPoolExecutor(len(backends)) as workers:
                futures = [workers.submit(chat) for _ in backends]
                replies = [future.result(timeout=10) for future in futures]
            assert [status for status, _, _ in replies] == [200] * len(backends)
            assert all(backend.attempts.count("fixture-client-overlap") == 1 for backend in backends)
    print("PASS: older auto policy upgrades its setup-client limit and serves three simultaneous requests")


@contextlib.contextmanager
def vela_backend(topic):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def reply(self, payload):
            body = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            assert self.path == "/api/v1/diagnostics/models/systemone"
            self.reply({"deployments": [{"id": "primary", "model": "primary", "family": "vela2",
                        "ready": self.server.ready, "artifact": "/models/vela-0.3b",
                        "question_types": ["choice"]}]})

        def do_POST(self):
            assert self.path == "/api/v1/diagnostics/models/systemone"
            data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert self.headers.get("Authorization") is None and self.headers.get("Cookie") is None
            assert data["deployment"] == "primary" and data["expected_artifact"] == "/models/vela-0.3b"
            request = data["request"]
            assert set(request) == {"model", "questions", "state"} and request["model"] == "primary"
            assert set(request["questions"]["task"]["criteria"]) == {"code", "write", "general"}
            self.server.sent.append(request["state"])
            probability = {label: 0.9 if label == topic else 0.05 for label in ("code", "write", "general")}
            self.reply({"model": "primary", "answers": {"task": {
                "type": "choice", "choice": topic, "probabilities": probability,
                "confidence": self.server.confidence, "abstain_probability": 0.01,
            }}})

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        server.ready = True
        server.confidence = 0.90
        server.sent = []
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join(timeout=5)


def run_vela_routing(binary, parent):
    state = parent / "vela-routing"
    with auto_backend("safe-text-first") as first, auto_backend("safe-text-second") as second, vela_backend("code") as vela:
        port = unused_port()
        urls = [f"http://127.0.0.1:{backend.server_port}" for backend in (first, second)]
        subprocess.run([binary, "setup", "auto", *urls, "--directory", state, "--port", str(port)],
                       check=True, capture_output=True, timeout=30)
        config = state / "config.yaml"
        auto = config.read_bytes()
        settings = [binary, "setup", "vela", state, "--code", "local-2", "--port", str(vela.server_port)]
        refusal = subprocess.run(settings, capture_output=True, timeout=10)
        assert refusal.returncode != 0 and config.read_bytes() == auto and not vela.sent
        subprocess.run([*settings, "--share-last-message"], check=True, capture_output=True, timeout=10)
        assert not vela.sent, "saving Vela settings must not send any messages"
        preview = subprocess.run([binary, "setup", "vela-preview", "--port", str(vela.server_port)],
                                 input="Fixture text for a preview", text=True, check=True,
                                 capture_output=True, timeout=10)
        assert json.loads(preview.stdout)["topic"] == "code"
        assert vela.sent == ["Fixture text for a preview"]
        vela.sent.clear()

        restricted_key = "router-fixture-restricted-unused-operator-grants"
        file = state / "restricted.key"
        file.touch(mode=0o600)
        file.write_text(restricted_key + "\n")
        value = json.loads(config.read_bytes())
        value["credentials"].append({"name": "limited", "key_file": str(file), "aliases": ["auto"],
                                     "class": "limited", "allowed_routes": ["setup-local-1"]})
        config.write_text(json.dumps(value))
        key = (state / "client.key").read_text().strip()

        def chat(token, prompt):
            status, _, body = request(port, "/v1/chat/completions", "POST", {
                "model": "auto", "max_tokens": 16,
                "messages": [{"role": "system", "content": "private system instruction"},
                             {"role": "user", "content": "Earlier private test question"},
                             {"role": "assistant", "content": "Earlier private test answer"},
                             {"role": "user", "content": prompt}],
            }, {"Authorization": f"Bearer {token}"})
            assert status == 200, body
            return json.loads(body)["choices"][0]["message"]["content"]

        with start(binary, state):
            for _ in range(50):
                status = subprocess.run([binary, "status", config, "--json"],
                                        capture_output=True, text=True, timeout=5)
                if status.returncode == 0 and all(route["state"] == "serving"
                        for route in json.loads(status.stdout)["routes"].values()):
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("Vela fixture backends did not qualify")
            text = "fixture-client-vela-preferred"
            assert chat(key, text) == "safe-text-second"
            assert vela.sent == [text], "only the newest plain user message goes to Vela"
            assert chat(restricted_key, "fixture-client-vela-restricted") == "safe-text-first"
            assert vela.sent == [text], "a caller with one authorized route needs no classification"
            vela.confidence = 0.20
            assert chat(key, "fixture-client-vela-abstain") in ("safe-text-first", "safe-text-second")
            assert vela.sent[-1] == "fixture-client-vela-abstain"
            vela.ready = False
            assert chat(key, "fixture-client-vela-unavailable") in ("safe-text-first", "safe-text-second")
            assert "fixture-client-vela-unavailable" not in vela.sent
    print("PASS: Vela preference selects a healthy route, preserves grants and text privacy, and falls back")


def run_browser(binary, parent, port):
    state = parent / "chromium-router"
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        inference_port = listener.getsockname()[1]
    subprocess.run([binary, "setup", "init", str(state), "--port", str(inference_port)],
                   check=True, capture_output=True, timeout=10)
    browser_tmp = parent / "t"
    browser_tmp.mkdir(mode=0o700)
    env = dict(os.environ, TMPDIR="/proc/self/cwd/t" if sys.platform == "linux" else str(browser_tmp))
    if module := env.get("SOULSTEADS_PLAYWRIGHT_MODULE"):
        env["SOULSTEADS_PLAYWRIGHT_MODULE"] = str(Path(module).resolve())
    driver = Path(__file__).resolve().with_name("first_endpoint_browser.mjs")
    endpoint = {"alias": "browser-chat", "base_url": f"http://127.0.0.1:{port}",
                "model": MODEL, "context_limit": 8192}
    account = {"username": "fixture-owner", "password": "fixture-only-browser-passphrase",
               "preferred_alias": os.environ.get("SOULSTEADS_ROUTER_FIRST_ALIAS")}

    def browser(phase, payload):
        subprocess.run(["node", str(driver), ORIGIN, phase], input=json.dumps(payload),
                       text=True, env=env, cwd=parent, check=True, timeout=75)

    key = (state / "client.key").read_text().strip()
    with start(binary, state):
        code = (state / "dashboard" / "setup-code").read_text().strip()
        browser("save", account | {"code": code, "endpoint": endpoint})
        assert catalog(key, inference_port) == []
    with start(binary, state):
        assert sorted(catalog(key, inference_port)) == sorted([endpoint["alias"], "auto"])
        for _ in range(50):
            status, headers, _ = request(inference_port, "/v1/chat/completions", "POST",
                {"model": endpoint["alias"], "max_tokens": 16, "messages": [{"role": "user", "content": "Hi"}]},
                {"Authorization": f"Bearer {key}"})
            if status == 200:
                break
            assert status in (429, 503), status
            time.sleep(0.1)
        else:
            raise AssertionError("browser fixture never served a chat request")
        with vela_backend("write") as vela:
            browser("active", account | {"endpoint": endpoint, "request_id": headers["x-request-id"],
                                         "client_base_url": f"http://127.0.0.1:{inference_port}/v1",
                                         "vela_port": vela.server_port})
            assert vela.sent == ["Write a fixture haiku about the ocean."]
    # A malformed preference cannot break an already configured Router: it is
    # intentionally relevant only to an empty first-endpoint configuration.
    preference = os.environ.get("SOULSTEADS_ROUTER_FIRST_ALIAS")
    if preference is not None:
        try:
            os.environ["SOULSTEADS_ROUTER_FIRST_ALIAS"] = "INVALID ALIAS"
            with start(binary, state):
                assert endpoint["alias"] in catalog(key, inference_port)
        finally:
            os.environ["SOULSTEADS_ROUTER_FIRST_ALIAS"] = preference
    print("PASS: Chromium saved an endpoint, showed restart required, and showed it active after restart")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", default="target/debug/soulsteads-router")
    parser.add_argument("--browser", action="store_true", help="also run the first-run Chromium form")
    args = parser.parse_args()
    binary = str(Path(args.binary).resolve())
    with (
        # Router setup needs a short canonical path for its Unix sockets.
        tempfile.TemporaryDirectory(prefix="rfe-", dir="/tmp") as directory,
        # The backend rejects one-token requests. Saving must still produce an
        # alias whose restart health check uses the same text-chat contract.
        fixture_backend(complete_chat=True, client_tokens=16) as first,
    ):
        parent = Path(directory).resolve()
        run(binary, parent, first)
        run_online_cli(binary, parent, first)
        run_interrupted_setup(binary, parent)
        run_auto_pool(binary, parent)
        run_pool_choices(binary, parent, browser=args.browser)
        run_auto_concurrency(binary, parent)
        run_reserved_capacity(binary, parent)
        run_vela_routing(binary, parent)
        if args.browser:
            run_browser(binary, parent, first)
