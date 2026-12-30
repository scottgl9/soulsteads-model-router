#!/bin/sh
# Exercise the installed CLI and its state in disposable, network-disabled containers.
set -eu
engine=${1:-docker}
image=${2:-localhost/soulsteads-model-router:smoke}
# Use an explicit name: Podman removes anonymous volumes with --rm.
suffix=$(od -An -N 8 -tx1 /dev/urandom | tr -d " \n")
volume=$("$engine" volume create "soulsteads-smoke-$suffix")
trap '"$engine" volume rm "$volume" >/dev/null' EXIT
run() {
  "$engine" run --rm --network none --mount "type=volume,source=$volume,target=/data" "$@"
}
run --entrypoint sh "$image" -ec 'test "$(id -u)" -eq 10001 && test -w /data'
{
  printf 'listener_mode: loopback\n'
  sed -e 's/^bind:.*/bind: 127.0.0.1/' \
    -e 's|/absolute/path/to/operator.key|/data/operator.key|' config/soulsteads-router.example.yaml
} | run --entrypoint sh -i "$image" -ec '
  umask 077; cat > /data/config.yaml
  head -c 32 /dev/urandom | od -An -tx1 | tr -d " \n" > /data/operator.key
'
run "$image" --check-config /data/config.yaml | grep -F 'soulsteads-router configuration valid'

# Router requires loopback; native Linux host networking is the documented
# container mode. Select unused ports and keep the backend fixture unreachable.
container="soulsteads-smoke-$suffix"
cleanup() {
  "$engine" rm -f "$container" >/dev/null 2>&1 || :
  "$engine" volume rm "$volume" >/dev/null
}
trap cleanup EXIT
SMOKE_PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()')
backend_port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()')
export SMOKE_PORT
sed -e "s/^port: 14811/port: $SMOKE_PORT/" \
    -e "s|127.0.0.1:14812|127.0.0.1:$backend_port|" \
    -e 's|/absolute/private/path/to/embedding-prototype.key|/data/operator.key|' \
    -e '/    class: interactive/a\    operator: true' config/embeddinggemma2.loopback.example.yaml |
  run --entrypoint sh -i "$image" -ec 'umask 077; cat > /data/live.yaml'
SMOKE_ROUTER_KEY=$(run --entrypoint cat "$image" /data/operator.key)
export SMOKE_ROUTER_KEY
start_router() {
  "$engine" run -d --name "$container" --network host \
    --mount "type=volume,source=$volume,target=/data" "$@" "$image" /data/live.yaml >/dev/null
}
check_router() {
  SMOKE_UI="$1" python3 - <<'PY'
import os, time, urllib.error, urllib.request
base = 'http://127.0.0.1:' + os.environ['SMOKE_PORT']
client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
def get(path, token=None):
    headers = {'Authorization': 'Bearer ' + token} if token else {}
    try:
        with client.open(urllib.request.Request(base + path, headers=headers), timeout=2) as response:
            return response.status
    except urllib.error.HTTPError as error:
        return error.code
for attempt in range(60):
    try:
        status = get('/dashboard')
        break
    except (OSError, urllib.error.URLError):
        time.sleep(.5)
else:
    raise SystemExit('Router listener did not become ready')
ui = os.environ['SMOKE_UI'] == 'true'
assert status == (200 if ui else 404), ('dashboard', status)
assert get('/assets/dashboard.js') == (200 if ui else 404)
assert get('/status') == 401
assert get('/status', os.environ['SMOKE_ROUTER_KEY']) == 200
PY
}
start_router -e SOULSTEADS_WEB_UI=false
check_router false
"$engine" stop -t 30 "$container" >/dev/null
"$engine" rm "$container" >/dev/null
start_router
check_router true
