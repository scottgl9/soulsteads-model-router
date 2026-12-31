# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

![Model Router — One endpoint for your models.](assets/masthead.svg)

**[Setup](docs/SETUP.md) · [Routing](docs/ROUTING.md) · [All guides](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**One address for all your compatible models.**

Model Router gives OpenAI-compatible clients a stable endpoint and model names your team can share. Move a model to a new server without reconfiguring every app; route requests to configured backends based on their capabilities and available capacity. Operators can manage access and check where requests go. Router forwards requests; it does not run models.

**[Install Model Router](#install-model-router) · [See the routing editor](#see-your-routing-policy-before-applying-it)**

## See your routing policy before applying it

The visual editor in current source (not the published v0.4.0 package) lets you see which requests go to which models, reorder rules, change targets, and preview the selection order. Validate a draft before exporting it; validating does not change the running router.

![Animated demo of the Router’s visual editor moving the tool-request rule ahead of the image rule](docs/images/routing-editor-demo.gif)

*Recorded from source (`82cd7c2`) with synthetic aliases and endpoints. Moving the rule changes only the draft, not the running policy.*

<details>
<summary>Static routing editor screenshot</summary>

![Visual routing editor showing ordered rules, their target models, and a local decision model](docs/images/routing-editor.png)

*Dashboard screenshot from source build `3924f68`, using disposable example aliases.*

</details>

[See the routing flow preview](docs/images/routing-flow.png) · [Routing guide](docs/ROUTING.md)

## What you can do

- **Keep client setup simple.** Give OpenAI-compatible apps one endpoint and limit each client key to the model names it needs.
- **Make better use of your servers.** In managed mode, route requests to eligible backends using declared capabilities and available capacity.
- **See where requests go.** Check backend health, capacity, and request timing in the operator console.

<a name="model-router-and-gateway-have-different-jobs"></a>

Router forwards requests to model servers you already run. It does not download or run models, and compatibility depends on your backend and request. [Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) has a different job: controlling access to outside service actions.

## Where it helps

- **Move a model without chasing down every app.** Your chat app and coding assistant both use `team-chat`. When you move that model to a bigger machine, update the route instead of changing settings in each app.
- **Share two machines without treating them as identical.** Say one server handles text and the other can also read images. With compatible backends configured, a screenshot request can go to a server that accepts images instead of failing on the text-only server. If more than one server qualifies, Router can account for available capacity.
- **Find out why the team’s chat feels slow.** Open the operator console to check whether a backend is unhealthy or its request slots are full. That gives you a place to start before changing clients or guessing at model settings.

## One address doesn’t mean one policy

A shared endpoint can still give different apps different access. For example, give a general chat client only your everyday model, and give a coding client access to a separate coding model. If you want to test a routing rule before using it, [shadow mode](docs/ROUTING.md#shadow-mode) records what the rule would have chosen without sending the request to that alternative.

## Supported routes

- **Multimodal LLMs:** route text and image inputs to compatible vision models through Chat Completions (`/v1/chat/completions`).
- **Embeddings:** route embedding requests to dedicated model aliases through `/v1/embeddings`.
- **Speech-to-text (STT):** transcribe audio through `/v1/audio/transcriptions`.
- **Text-to-speech (TTS):** generate spoken audio through `/v1/audio/speech`.
- **Decision models:** use a configured model to choose among authorized routing targets when no rule matches.

See the [compatibility guide](docs/COMPATIBILITY.md), [audio API guide](docs/AUDIO-API.md), and [routing guide](docs/ROUTING.md) for setup and limits.

*Part of [Soulsteads team agent infrastructure](https://github.com/soulsteads/soulsteads). Use it on its own with compatible applications.*

## Before you start

The published package requires an existing model server to configure a route.
Current source builds can start an empty Router and connect a model server
later. Use a trusted network or loopback; do not expose Router directly to the internet.

<a name="try-it"></a>

## Install Model Router

**Linux compatibility** (x86_64)

- **Tested:** Debian 13, Arch Linux and Fedora 45. The Bash installer installed v0.4.0; the v0.5.0 archive was separately verified and its CLI version checked on all three.
- **Requirements:** v0.5.0 needs glibc 2.39 or newer. Use Bash, curl, trusted CA certificates, tar/gzip and standard utilities (diffutils for repeat installs). Model endpoints and optional services are configured separately.
- **Omarchy:** Expected to work because it's Arch-based; not directly tested.

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

This installs the **latest stable published CLI** (currently v0.4.0), without a checkout or Rust; it
does not start a service. If you already have a model server, follow the
[release quickstart](docs/SETUP.md#quickstart-with-a-release-binary) to
configure your first real route.
[Homebrew and other packages](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md) are also available.

[Choose a version or build from source](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

With a current source build, `soulsteads-router setup connect http://127.0.0.1:8000`
can discover, verify and configure a running model server in one step.
Use its printed address, model alias and key file in a local client. To
pool multiple servers, run `soulsteads-router setup auto URL1 URL2` and
select the `auto` model in the client. To start with an empty console, use
`soulsteads-router setup init`.
[Connect your first model server and try a reply](docs/FIRST-RUN.md).
Use the [operator console](docs/OPERATOR-CONSOLE.md#configure-and-inspect-auto)
to choose which local models join Auto, check a client’s options and
trace a recent routing decision.

## Guides

[Use Agent Manager for managed sign-in](docs/manager-sign-in.md)

- [Architecture](docs/ARCHITECTURE.md): public component boundaries and request paths.
- [Setup](docs/SETUP.md): build, configuration, first request, and service installer.
- [Compatibility](docs/COMPATIBILITY.md): endpoints, supported request shapes, limits.
- [Operations](docs/OPERATIONS.md): status, health, deadlines, reload, safe updates.
- [Keys](docs/KEYS.md): verifier store, credential lifecycle, backup, and restore.
- [Development](docs/DEVELOPMENT.md): tests, known fixture limitations, release checks.
- [Migration](docs/MIGRATION.md): move an existing client safely, with rollback.
- [Debian package](docs/DEBIAN.md): build and install the `.deb`.
- [All documentation](docs/README.md): observability, advanced modes, and integrations.

## License and release status

Licensed under the [Apache License 2.0](LICENSE).

This is an early release. Review the [compatibility limits](docs/COMPATIBILITY.md)
and verify your client, model, and route before migrating existing workloads.

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->

### Running without the web UI

Pass `--no-web-ui` with the Router configuration, or set
`SOULSTEADS_WEB_UI=false` (or `0`), to suppress both the loopback dashboard and
the separately configured operator console. The inference API remains available
on its configured listener. `true` or `1` retains the default behavior; invalid
values are rejected. The flag takes precedence over the environment.
