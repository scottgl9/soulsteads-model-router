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

## Route requests automatically

With two or more local or Tailnet model servers running, point one setup
command at their addresses.

```bash
soulsteads-router setup auto http://127.0.0.1:8000 http://127.0.0.1:8001
```

Each URL must list a single chat candidate. Router verifies text chat on
every server before writing a new configuration and probes streaming.
Use `--stream` to require a verified stream on every server, or `--tools`
to enable tool requests on servers that pass a function call check. With
`--tools`, at least one eligible server must pass. The model ID for
clients is `auto`. Run the printed startup command, then open
[Auto mode](OPERATOR-CONSOLE.md#configure-and-inspect-auto) in the console.
The capacity counts update with Dashboard status and use the latest route
checks. The Dashboard's **Refresh** button reads status without probing servers.

The default auto context limit is the lower of 32,768 tokens and the
smallest configured local context. Set `--context` to use a different
limit. Routes that cannot fit the selected context stay available through
their own aliases. Auto sends text requests to compatible, authorized
local routes based on current health and available capacity. Streaming is
available when every participating route supports it. Tool requests use
only compatible tool-enabled routes. Cloud routes remain outside this pool.

With Auto enabled, the generated setup credential shares a concurrency limit
across all granted local lanes, up to 1,024. Each local endpoint counts once,
whether it is included in Auto or reserved for direct requests. Cloud routes
do not increase this limit. An older generated Auto config may count only
pool lanes; save Auto settings or run `setup auto DIR` again, then restart
Router to update it.

For additional endpoints, or a server with several models, connect the
first endpoint and append each explicit selection. The default config is
`$HOME/.soulsteads/router/config.yaml`. Pass `--directory` to each
`connect` when using a custom directory.

```bash
soulsteads-router setup connect http://127.0.0.1:8000 --model FIRST_MODEL --stream
soulsteads-router setup connect http://127.0.0.1:8001 --model SECOND_MODEL --stream --append --alias second
soulsteads-router setup auto
```

To change a saved local endpoint, use **Model endpoints → Edit** beside its
alias. Enter the endpoint details, check live models and save the changes.
Keep the same alias so existing clients continue to use it.

From the terminal, use `--replace` with the alias you want to keep. Supply the
desired context limit, capabilities and concurrency for the replacement.

```bash
soulsteads-router setup connect http://127.0.0.1:8001 --model NEW_MODEL \
  --context 8192 --stream --tools --lanes 1 --replace --alias local-chat
```

After either change, restart Router to serve the updated model. Router
verifies the proposed endpoint before replacing the saved route.

### Reserve an endpoint for direct requests

For the two-server setup above, check the saved choices, then keep
`local-2` available only through its own model ID.

```bash
state="$HOME/.soulsteads/router"
soulsteads-router setup auto "$state" --show
soulsteads-router setup auto "$state" --exclude local-2
soulsteads-router setup auto "$state" --show
```

The output lists the saved candidates and exclusions, endpoint features
and context limits. It omits addresses and credentials. The second report
should list `local-2` under `excluded` and `local-1` under `candidates`.
Restart Router and check **Auto mode**. A client using `auto` can now reach
only `local-1`. The setup key and both individual aliases still work.

- `--exclude local-2,local-3` replaces the list of reserved aliases.
  Use the exact local aliases printed by `--show`.
- `--include-all` clears the list. Context and capability checks still apply.
- `--context 4096` sets the shared token limit without changing exclusions.
- `--disable` withdraws the generated alias and clears Vela. Run
  `soulsteads-router setup auto "$state"` to enable it again. The reserved
  aliases stay excluded. Restart after each configuration change.

For a hand-written policy, set `auto_alias.exclude_routes` to a list of
distinct local or Headroom **route names**, as defined under `routes`.
For example, `exclude_routes: [gpu-large]` keeps that route out of the
generated pool. Explicit alias mappings and their grants still apply.
Run `soulsteads-router --check-config CONFIG.yaml` before restarting.
The managed setup commands use endpoint aliases and handle route names
for you.

An alias in `/v1/models` is configured for the client. **Automatic model
selection** distinguishes available, busy and unavailable backends. Router
skips unavailable backends and can retry an eligible alternative before
delivering a response. Once a stream has started, a later interruption is
reported to the client. Recovered servers rejoin after health and serving
checks pass.

### Use local Vela as a routing preference

If Vela is already running on the Router host, preview a classification with
sample text. The preview sends this text to Vela on `127.0.0.1:8080` without
changing the policy or making an inference request through Router.

```bash
printf '%s\n' 'Write a haiku about the ocean.' | soulsteads-router setup vela-preview
```

To let Vela influence `auto`, choose the aliases that should handle each
topic. Use the actual local aliases shown by your setup command. Topics
without a preferred alias use normal auto selection.

```bash
soulsteads-router setup vela "$state" --share-last-message \
  --code local-1 --write local-2 --general local-3
```

On the local console, open **Auto mode → Vela routing preference**
to preview and save the same settings. Choose a different Vela port only
if your host runs it there. Save, then restart Router to apply. To disable
the preference, run `soulsteads-router setup vela "$state" --disable` or
clear the permission in the console and restart.

Enabling this preference sends the most recent ordinary user message,
up to 8192 bytes, to the local Vela service. Router skips tool continuations,
attachments, requests with an existing affinity lease, and requests with
fewer than two compatible local choices. Router uses normal auto selection
when Vela is unavailable, abstains, or suggests an alias that lacks an
eligible route. The selected route still needs authorization, capacity, and
matching capabilities. The operator's routing receipt shows when a Vela
preference was used.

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

If the startup message offers a private setup launcher, open that file on
the Router host to create your username and password. For manual enrollment,
open [the local console](http://127.0.0.1:4012/dashboard). Read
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
Select **Verify and enable text streaming** or **Verify and enable tool calls**
for the capabilities you plan to use. The first local endpoint enables
automatic model selection when that box is selected. Use **Automatic model
selection** to change the auto context limit or disable the alias after setup.
For OpenAI, enter your API key before checking live models;
discovery reads `GET https://api.openai.com/v1/models` without sending a chat
request. To save, explicitly allow one potentially billed text chat check for
the selected model. Router requires that consent and a valid reply before
saving. Consent is unchecked by default and applies only to one save attempt.
The text check uses a fixed prompt and sends no tools. It has a deadline of
8 seconds and a 128-token budget for OpenAI, or 12 seconds and 256 tokens for
local servers. A slow or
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
The explicit local capability options allow Router to save a streaming or
tool-enabled alias after a successful check. The local streaming check has
a 12-second deadline and a 256-token budget. Router checks the opted-in
capabilities again during serving qualification. The form writes routes and scoped client grants to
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

You can also name the policy explicitly with
`soulsteads-router --config "$state/config.yaml" --check-config` or
`soulsteads-router --config "$state/config.yaml"`. To inspect a running
instance from a second terminal, use
`soulsteads-router status --config "$state/config.yaml"`.

If you stop a live endpoint check, rerun setup with the same destination.
Router publishes the final directory only after its policy and client key
are ready. If the destination exists, check and reuse its saved policy, or
choose a different directory.

If you exported the console settings above, **Model endpoints** shows whether
the saved configuration matches the running Router. Check **Routes** separately
to see whether a loaded endpoint is ready to serve. Once the config is active,
**Connect a local client** shows its inference address. Point your client at
that address and select the alias you configured. Use `client.key` from the
same directory as `config.yaml` for the inference request. The setup key
grants the saved aliases. Use [a separate credential per workload](KEYS.md#give-one-workload-access-to-one-model)
for regular use.

### Share portable Router settings

Use **Settings storage** in the signed-in operator console or the `storage`
command. Storage includes the route health poll interval
(`refresh_seconds`, 30–3600 seconds) and the route affinity lease interval
(`affinity_lease_seconds`, 1–3600 seconds). Router continues to load its native
policy file at startup. Routes, inference credentials, listener addresses and
Vela choices are managed in that file.

```bash
soulsteads-router storage --config "$state/config.yaml" status
soulsteads-router storage --config "$state/config.yaml" postgres
soulsteads-router storage --config "$state/config.yaml" sqlite
```

In a terminal, choose `postgres` to enter connection details once. The
password stays hidden. Check the policy, database, role and scope before
typing `yes`. Press Enter to cancel. Choose `sqlite` to keep the current
settings on this installation and remove its saved connection. The shared
copy stays available to other installations.

SQLite keeps a private copy beside the selected policy. To share the two values
across installations, use a dedicated Router settings database with verified
TLS and the `soulsteads_router_settings_owner` role. Choose the same scope on
each installation. In the console, each review belongs to the signed-in
session, lasts two minutes and can be used once.

For scripts, use a private mode-0600 connection profile. Request a preview
with `--json` or `--preview`.

```bash
soulsteads-router storage --config "$state/config.yaml" postgres \
  --profile /absolute/private/router-postgres.json --scope team --json
```

Review the plan, then repeat with `--confirm REVIEW`. `storage sync` reviews
a merge. Use `storage pull` or `storage publish` to review a chosen direction
when both copies changed. Preview and status leave the policy in place. If an
operation reports an unconfirmed save, inspect the local and stored copies
before retrying. Restart Router after a confirmed review changes policy values.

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
