# Connect your first model server

[Back to all guides](README.md)

Connect one already-running model server to a private Router, then send a
first request through it. The CLI and web console use the same route and
model checks.

This guide requires a build with `soulsteads-router setup`. The published
Bash installer currently pins v0.4.0, which does not have this command.
For v0.4.0, use the [release quickstart](SETUP.md#quickstart-with-a-release-binary).

[Build Router from its current source checkout](SETUP.md#1-build) and put the
compiled binary on your PATH.

```bash
export PATH="$PWD/target/release:$PATH"
soulsteads-router setup --help
```

## Connect from the terminal

Use your running model server's HTTP address. A numeric loopback or Tailnet
IPv4 address with an explicit port works with or without the `/v1` suffix.

```bash
state="$HOME/.soulsteads/router"
soulsteads-router setup connect http://127.0.0.1:8000
```

This checks the server's health and chat model catalog, sends the selected
model one short text request, and creates the private Router configuration
after a valid reply. Run the printed command to start Router. The default
client address is `http://127.0.0.1:4011/v1` and the model alias is
`local-chat`. To select a different listener or alias, pass `--port` or
`--alias`. For a custom state directory, set `state` to your path and pass
`--directory "$state"`. `--lanes`
sets the concurrency limit. The default is one lane. To add another endpoint
to a saved setup, use the web console or the offline command below.

If the server lists more than one candidate, inspect the catalog and pass
`--model` with the exact ID. The reported context limit is a server hint.
Use `--context` to set a tested limit or to provide one when the catalog
omits it.

```bash
soulsteads-router setup discover http://127.0.0.1:8000
soulsteads-router setup connect http://127.0.0.1:8000 --model YOUR_MODEL_ID --context 8192
```

## Use the web console

You can start the console with an empty model catalog and add a backend
when it is ready. With the source build on PATH, run the following.

```bash
state="$HOME/.soulsteads/router"
soulsteads-router setup init
```

This creates a new private directory with an ordinary `config.yaml` and
`client.key`. Pass a new directory to `setup init DIR` for a separate
configuration, or `--port PORT` to select a different inference
port. On restart, use the existing config file.

Start the Router with its ordinary config command and opt into first-endpoint
onboarding on the local console:

```bash
export SOULSTEADS_ROUTER_DASHBOARD_PORT=4012
export SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR="$state/dashboard"
SOULSTEADS_ROUTER_FIRST_ENDPOINT=1 soulsteads-router "$state/config.yaml"
```

Open [the local console](http://127.0.0.1:4012/dashboard). Read
`$state/dashboard/setup-code` from a second terminal and enter it as the **One-time enrollment code** to create your
operator account. On later sign-ins use your operator credential, not that
code or the inference key.

In **Model endpoints**, choose **Local / Tailnet server** or **OpenAI cloud**,
then use **Check live models**. For a local server, enter its numeric HTTP
address and port. Router adds `/v1` when needed. Local discovery requires a healthy
`GET /health` and a model advertised by `GET /v1/models`. Router filters out
known non-chat models, but the listing is only a list of candidates: it does
not verify that a model can reply. Choose a model,
confirm the discovered context limit (or enter a limit you have tested if the
server does not advertise one), and set its public alias and concurrent lanes.
Use up to 58 lowercase letters, digits, hyphens or underscores for the alias;
start it with a letter or digit. If you change
the server URL, provider, or API key, check live models again before saving.
Before saving a local endpoint, Router rechecks `/health` and `/v1/models`,
then sends the exact selected model one short non-streaming chat request. If
the check cannot get a valid text reply, Router does not save the endpoint.
For OpenAI, enter your API key before checking live models;
discovery reads `GET https://api.openai.com/v1/models` without sending a chat
request. To save, explicitly allow one potentially billed text chat check for
the selected model. Router requires that consent and a valid reply before
saving. Consent is unchecked by default and applies only to one save attempt.
The check uses a fixed prompt, sends no tools, and is limited to 8 seconds and up
to 128 completion tokens for OpenAI (96 tokens for local servers). A slow or
reasoning-only reply can be inconclusive: a failed check is not proof that the
model never supports chat. OpenAI may bill the check even if the save fails.
The key is stored in a private `openai-<alias>.key` file beside
`config.yaml`, never in the config, status, or telemetry. The managed client
grant gains `cloud_allowed: true` only when an OpenAI endpoint is present, and
a credential reaches a cloud route only when it has `cloud_allowed` and lists
that route in `allowed_routes`; an empty `allowed_routes` never includes one.
The optional `auto` alias leaves cloud routes out. OpenAI use is billed by
OpenAI. Background cloud health checks use the authenticated model listing
only. Separately, **Probe capabilities** sends four test requests that OpenAI bills.
Probes describe the upstream model; they do not configure the alias. Local
aliases created here support non-streaming text chat only. Router uses the same
bounded local text check to qualify the alias after restart. The form writes routes and scoped client grants to
`config.yaml` only if that file still matches a generated managed config. It
does not restart Router. The form is only available on the local console for
initial setup, not behind an HTTPS proxy, with Manager launch, or with browser
routing reload enabled.

## Register a local endpoint offline

```bash
soulsteads-router setup add-endpoint "$state" local-chat http://127.0.0.1:8000/v1 YOUR_MODEL_ID 8192
```

The offline command adds a text-chat route at a numeric loopback or Tailnet IPv4
HTTP URL with an explicit port and `/v1`, without upstream credentials.
OpenAI cloud registration is currently through the web console.
Router sends inference only after the server passes its health check. The
default is `GET /health` on the same server, outside `/v1`. If your server uses
a different readiness path (for example, `/ready`), save the endpoint first,
then set `health_path` on its entry under `routes` in `config.yaml` before
starting Router. The offline command also works before the backend has started.

To add more routes or configure credentials or tools, edit a
[normal Router config](SETUP.md#prerequisites).

## Apply and check

Stop any foreground Router with **Ctrl+C**. Validate and start the same file:

```bash
soulsteads-router --check-config "$state/config.yaml"
SOULSTEADS_ROUTER_FIRST_ENDPOINT=1 soulsteads-router "$state/config.yaml"
```

If you exported the console settings above, **Model endpoints** shows whether
the saved configuration matches the running Router. Check **Routes** separately
to see whether a loaded endpoint is ready to serve. Once the config is active,
**Connect a local client** shows its inference address. Point your client at
that address and select the alias you configured. Use `client.key` from the
same directory as `config.yaml` for the inference request. The setup key
grants the saved aliases. Use [a separate credential per workload](KEYS.md#give-one-workload-access-to-one-model)
for regular use.

### Connect Agent Harness or Messaging

For a text-only trial on the same host, set the approved provider address and
load the key into the process environment. Use the actual port and state
directory from setup.

```bash
export HARNESS_BASE_URL=http://127.0.0.1:4011/v1
IFS= read -r HARNESS_API_KEY < "$state/client.key"
export HARNESS_API_KEY
```

In an [Agent Harness profile](https://github.com/soulsteads/soulsteads-agent-harness/blob/v0.3.0/docs/START-HERE.md#run-a-read-only-task),
use provider kind `openai-compat`, set `base_url_env = "HARNESS_BASE_URL"`,
and set `api_key_env = "HARNESS_API_KEY"`. Set `model` to the Router alias
and `stream = false`. Start with a profile that grants no tools.

For [Messaging's native Harness setup](https://github.com/soulsteads/soulsteads-agent-messaging/blob/main/docs/PRIVATE-WORKSPACE.md#start-a-new-ordinary-chat-harness-profile-from-the-web),
provide the same two variables in the Messaging host's launch environment.
In the Workspace, choose **Soulsteads Agent Harness** and OpenAI-compatible
Chat Completions. Enter the Router alias and choose the host key. Save,
restart Messaging with that environment, and send a new ordinary chat message
to verify the reply.

To run in the background, stop the foreground process and follow the existing
[Linux or macOS user service instructions](SETUP.md#5-optional-background-service).
For a current-source service, follow the policy-path selection documented in that guide. Back up the private directory, including the console state if you initialized it. Do not reinitialize it on restart.
