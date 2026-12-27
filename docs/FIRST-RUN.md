# Connect your first model server

[Back to all guides](README.md)

**Goal:** create a private empty router, register one already-running model server, then prove that an authorized client can get a reply. Choose the web console or the local CLI; both save the same kind of ordinary config.

This guide requires a build with `soulsteads-router setup`. The published
Bash installer currently pins v0.4.0, which does not have this command.
If you already run a model server, use the
[release quickstart](SETUP.md#quickstart-with-a-release-binary) instead.

To start with an empty model catalog today, [build Router from its current
source checkout](SETUP.md#1-build), then use the compiled binary:

```bash
export PATH="$PWD/target/release:$PATH"
soulsteads-router setup --help
```

Router does not download or run models. You can open its console now, but
inference only works after you register and start a compatible model server.

## Create a normal Router config

The [published installer](../README.md#install-model-router) installs the
binary only, and the current pinned release cannot initialize an empty Router.
With the source build on PATH as described above, run:

```bash
state="$HOME/.soulsteads/router"
soulsteads-router setup init
```

This creates a new private directory with an ordinary `config.yaml` and a
private `client.key`. Pass an explicit new directory to `setup init DIR` to select another location. It refuses to replace an existing directory. Don't run
`setup init` again on restart. The initial model catalog is empty.

## Use the web console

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
then use **Check live models**. Local chat discovery requires a healthy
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

## Or use the local CLI

```bash
soulsteads-router setup add-endpoint "$state" local-chat http://127.0.0.1:8000/v1 YOUR_MODEL_ID 8192
```

The CLI path supports a text-chat route at a numeric loopback or Tailnet IPv4
HTTP URL with an explicit port and `/v1`, without upstream credentials.
OpenAI cloud registration is currently through the web console.
Router sends inference only after the server passes its health check. The
default is `GET /health` on the same server, outside `/v1`. If your server uses
a different readiness path (for example, `/ready`), save the endpoint first,
then set `health_path` on its entry under `routes` in `config.yaml` before
starting Router. The CLI does not probe the server; use it to register a
local chat server whose health check is not `/health`.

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
to see whether a loaded endpoint is ready to serve. Point your client at `http://127.0.0.1:4011/v1`,
select the alias you configured, and use `$state/client.key`. The key grants
only that route and cannot sign into the operator console.

To run in the background, stop the foreground process and follow the existing
[Linux or macOS user service instructions](SETUP.md#5-optional-background-service).
For a current-source service, follow the policy-path selection documented in that guide. Back up the private directory, including the console state if you initialized it. Do not reinitialize it on restart.
