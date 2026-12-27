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
from threading import Event, Lock, Thread
import time
from dashboard_http import MODEL, fixture_backend

ORIGIN = "http://127.0.0.1:4012"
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
        response = request(4012, path, "POST", payload, headers)
        if response[0] != 429:
            return response
        time.sleep(0.1)
    raise AssertionError("unexpected login rate limit")


@contextlib.contextmanager
def start(binary, directory, *, onboarding=True, termination=signal.SIGINT):
    env = dict(os.environ)
    env.pop("SOULSTEADS_ROUTER_DASHBOARD_AUTH", None)
    env.update(SOULSTEADS_ROUTER_DASHBOARD_PORT="4012",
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
                    if request(4012, "/dashboard")[0] == 200:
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


def catalog(key, port=4011):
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
                    assert request(4012, FORM, "DELETE", {"alias": alias}, owner)[0] == 204
                assert config.read_bytes() == before
        finally:
            server.shutdown()
            worker.join(timeout=5)

    listing = ["/health", "/v1/models"]

    proof = lambda model: ("/v1/chat/completions", {"model": model, "messages": [
        {"role": "user", "content": "Reply with OK"}], "max_tokens": 96, "stream": False}, None)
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
            first = pool.submit(request, 4012, discover, "POST", url, headers)
            second = pool.submit(request, 4012, FORM, "POST", save, headers)
            assert held.wait(3), "one discovery and one save should occupy both check slots"
            try:
                excess = [request(4012, path, "POST", body, headers)[0]
                          for path, body in [(discover, url), (FORM, save)]]
                with lock:
                    calls_while_held = sorted(calls)
            finally:
                release.set()
            assert (excess, calls_while_held) == ([429, 429], ["/health"] * 2 + ["/v1/models"] * 2), (
                excess, calls_while_held,
            )
            assert (first.result(timeout=5)[0], second.result(timeout=5)[0]) == (200, 400)
            assert request(4012, discover, "POST", url, headers)[0] == 200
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
    subprocess.run([binary, "setup", "init"], env=status_env, check=True, capture_output=True, timeout=10)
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
        assert request(4011, "/v1/models")[0] == 401
        assert request(4011, FORM, "POST", endpoint)[0] == 404
        assert manage(FORM, endpoint)[0] == 401
        code = (state / "dashboard" / "setup-code").read_text().strip()
        status, headers, _ = manage("/dashboard/setup", account | {"code": code})
        assert status == 204
        cookie = headers["Set-Cookie"].split(";", 1)[0]
        discovery_readiness(cookie)
        h = {"Cookie": cookie}
        assert b"data-first-endpoint" in request(4012, "/dashboard", headers=h)[2]
        assert json.loads(request(4012, FORM, headers=h)[2]) == {
            "can_save": True, "endpoints": [], "pending_restart": False,
            "client_base_url": "http://127.0.0.1:4011/v1",
        }
        assert request(4012, FORM, "POST", endpoint, h | {"Origin": "https://other.invalid"})[0] == 403
        assert request(4012, FORM, "POST", endpoint, {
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
        assert json.loads(request(4012, FORM, headers={"Cookie": cookie})[2])["pending_restart"] is True
        assert manage(FORM, endpoint, cookie)[0] == 409, "duplicate alias"
        assert config.read_bytes() == saved
        longest_alias = "x" * 58
        assert manage(FORM, endpoint | {"alias": longest_alias}, cookie)[0] == 201
        assert check("--check-config").returncode == 0
        owner = {"Cookie": cookie, "Origin": ORIGIN}
        assert request(4012, FORM, "DELETE", {"alias": longest_alias}, owner)[0] == 204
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
            status, _, body = request(4011, "/v1/chat/completions", "POST",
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
        assert b"data-first-endpoint" in request(4012, "/dashboard", headers={"Cookie": cookie})[2]
        setup = json.loads(request(4012, FORM, headers={"Cookie": cookie})[2])
        assert setup["pending_restart"] is False
        assert [item["alias"] for item in setup["endpoints"]] == [endpoint["alias"]]
        assert manage(FORM, endpoint, cookie)[0] == 409
        assert request(4012, FORM, "DELETE", {"alias": endpoint["alias"]}, {"Cookie": cookie, "Origin": ORIGIN})[0] == 204
        setup = json.loads(request(4012, FORM, headers={"Cookie": cookie})[2])
        assert setup["pending_restart"] is True and setup["endpoints"] == []
        assert catalog(key) == [endpoint["alias"]], "removal is not active until restart"
    with start(binary, state):
        assert catalog(key) == []

    state = parent / "soulsteads-router"
    cli("init", state)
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
        data = json.loads(request(4012, FORM, headers={"Cookie": cookie})[2])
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
    account = {"username": "fixture-owner", "password": "fixture-only-browser-passphrase"}

    def browser(phase, payload):
        subprocess.run(["node", str(driver), ORIGIN, phase], input=json.dumps(payload),
                       text=True, env=env, cwd=parent, check=True, timeout=40)

    key = (state / "client.key").read_text().strip()
    with start(binary, state):
        code = (state / "dashboard" / "setup-code").read_text().strip()
        browser("save", account | {"code": code, "endpoint": endpoint})
        assert catalog(key, inference_port) == []
    with start(binary, state):
        assert catalog(key, inference_port) == [endpoint["alias"]]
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
        browser("active", account | {"endpoint": endpoint, "request_id": headers["x-request-id"],
                                      "client_base_url": f"http://127.0.0.1:{inference_port}/v1"})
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
        if args.browser:
            run_browser(binary, parent, first)
