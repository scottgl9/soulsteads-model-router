# Changelog

## 0.5.1

Changes since [`v0.5.0`](https://github.com/soulsteads/soulsteads-model-router/releases/tag/v0.5.0).

### Packaging and installation

- Fix native macOS release packaging for Intel and Apple silicon. Include the
  complete upstream license notices for two already-pinned `objc2` dependencies,
  with source and checksum verification; the dependency versions and Router's
  routing behavior are unchanged.
- Allow explicitly selected published prereleases to install a verified archive
  for the current platform before all platform builds are available. Incomplete
  prereleases require `jq`; the default install still selects the latest stable
  release and requires its complete checksum manifest.
- Clarify Linux compatibility and installation requirements. Native desktop GUI
  qualification remains separate from the CLI release archives.

## 0.5.0 (prerelease)

Changes since [`v0.4.0`](https://github.com/soulsteads/soulsteads-model-router/releases/tag/v0.4.0).

This GitHub prerelease is for testing native binaries before a stable rollout.
The root installer selects the latest stable release; the package catalog remains pinned to v0.4.0.

### Set up and manage the router

- Start with an empty endpoint catalog. Use guided browser onboarding or the
  local setup CLI to initialize a private configuration and connect a model
  server. Discover available models, select the model, supply its context
  limit when needed, and validate the endpoint before activation. See
  [Connect your first model server](docs/FIRST-RUN.md).
- Configure endpoints, aliases, advanced runtime settings, and routing rules
  from the operator dashboard. Inspect the effective routing flow, validate
  a staged draft and review changes before applying them. Manually edited
  routing YAML remains supported.
- Improve account enrollment, key and password sign-in guidance, and the
  optional Agent Manager one-time dashboard launch over its private local
  socket. Existing access grants remain explicit; an operator screen does
  not grant workloads access to an upstream.
- Add the local CLI setup and service commands, an optional desktop launcher
  with explicit port preferences, and a private first-owner registration
  flow. Native desktop support is optional and separate from the released
  CLI archives; this release does not attest a native GUI build.
- Review and recover portable Router settings using SQLite by default or an
  explicitly configured PostgreSQL settings store. Synchronization is limited
  to the health-poll and affinity-lease intervals; routes, listener settings,
  credentials and Vela choices remain in native policy files. Inspection,
  reviewed changes and recovery remain operator-controlled.

### Routing, capacity, and visibility

- Add a configurable generated `auto` alias for registered local endpoints,
  lane-aware selection and bounded fallback. Cloud endpoints are excluded
  from generated auto routing. OpenAI cloud endpoint registration is an
  explicit operator action; each client still needs its own cloud and
  concrete route grants. No automatic escalation to a paid provider.
- For direct requests to the generated `auto` alias, prefer a compatible,
  serving endpoint already associated with the session or agent when its
  physical permit is free. If unavailable, immediately consider other
  eligible routes. Explicit aliases, model policies, strict pins and grants
  keep their existing behavior. Separate capacity exhaustion from the absence
  of a compatible serving route; requests refused at admission do not create
  or refresh an affinity lease.
- Keep non-chat routes out of the generated text `auto` pool, preserve
  streaming and verified tool capabilities, and size the generated client
  concurrency allowance to eligible local lanes. Improve the dashboard's
  distinction between available, busy and unavailable routes.
- Optionally use a host-local Vela routing preference with explicit consent
  to share the most recent ordinary user message. This remains a preference,
  not authorization: eligible route, capability and capacity checks still
  apply, and ordinary auto selection remains the fallback.
- Queue briefly when capacity is unavailable, with fairness jitter, bounded
  deadlines, and strict expiry. Improve readiness and capability checks,
  loop detection, streaming tool-call handling, and fallback-storm protection.
- Show live request and endpoint status in the dashboard, including native
  backend telemetry and sampling limits. Add optional OpenTelemetry export
  and graceful shutdown behavior. Observed status is not evidence of model
  quality, completed work, or a reserved slot.

### Upgrade and testing

- Adopt the common Soulsteads layout for new user-service installations:
  `~/.soulsteads/router/config.yaml` and executables under
  `~/.soulsteads/bin/`. Linux system-service configuration defaults to
  `/etc/soulsteads/router/config.yaml`. Explicit policy paths remain supported.
  The new default does not automatically migrate an existing configuration.
  Stop the old service before replacement, back up its private configuration,
  credentials and state, and keep existing files and ownership intact. The
  Debian package does not provision a policy or start a service.
- Resolve an empty XDG config override correctly. Preserve a user-service
  installation across package cleanup, report missing unit files clearly,
  and keep setup, endpoint verification, policy-panel refreshes and
  unsaved routing drafts consistent.
- Install through the single root Bash installer (latest stable by default,
  an explicit numeric release tag or `--source` by choice). Current source
  includes a cached, locked `build.sh` with explicit local installation,
  independently verified shared Platform snapshots, and a separate
  quickstart demo. Neither installation path starts a service.
- Use the exact prerelease archives for Linux x86-64 and ARM64, macOS Intel
  and Apple Silicon, or Debian packages for amd64 and arm64. Verify the
  release's `SHA256SUMS` before unpacking. The release workflow qualifies the
  unpacked executable, first endpoint setup and native package contents;
  platform results are separate from source-level tests. The publication
  verifier requires the exact expected GitHub release channel, tag and six
  payload digests plus checksum manifest, for stable and prerelease alike.
- This is not qualification of every real upstream, provider account,
  deployment topology, or model's behavior. Validate a controlled local
  inference request and your required client workflow before switching
  production traffic. No new production multiuser storage contract is included.

## 0.4.0

Changes since [`v0.3.0`](https://github.com/soulsteads/soulsteads-model-router/releases/tag/v0.3.0).

### Highlights

- Finish the rename to `soulsteads-router` across the package, configuration
  paths, environment variables, affinity and routing headers, and metrics.
  See [the upgrade checklist](docs/MIGRATION.md#upgrade-the-router-name) before
  switching an existing installation.

- Preserve upstream request capacity until disconnected clients' forwarded work
  has finished. Use recent readiness checks and route capacity when admitting
  new requests.
- Reload routing policy without restarting the listener. Inspect the current
  state and reload outcome from the operator dashboard.
- Publish native Linux and macOS archives for x86-64 and ARM64, with Debian
  packages for both Linux architectures. Each asset is covered by one
  `SHA256SUMS` manifest.

## 0.3.0

Changes since [`v0.1.0`](https://github.com/soulsteads/soulsteads-model-router/releases/tag/v0.1.0).
The proposed `v0.2.0` was a draft, not a published release; this release range
supersedes that draft.

### Highlights

- Ship the production executable under the new name `soulsteads-router`.
  This release did not rename the crate, configuration directory or
  environment-variable namespace.
- Add a no-clobber `service install` command for user and system units. It
  renders literal-safe absolute executable and configuration paths, requires an
  explicit non-root `--run-as` account for system scope, and never enables or
  starts a service.
- Package and smoke-test the renamed release artifact, container entrypoint,
  documentation examples and fixture defaults.
- Add offline policy inspection and routing plans, explicit session continuation
  placement, bounded tool compatibility on managed Responses routes, updated
  routing/status guidance, Docker/Podman deployment, and hardened release asset
  and dependency-notice checks.

### Included commits

All commits on the public default branch from peeled `v0.1.0` through the
release base, plus the release-tree changes above. Unmerged branches are not
included.

- [`f6dd334`](https://github.com/soulsteads/soulsteads-model-router/commit/f6dd33458b06ceedf61d32341d34e9b94eafed4b) test(codex): reuse the CLI access token in the loopback check
- [`7351041`](https://github.com/soulsteads/soulsteads-model-router/commit/73510418935b42f42317c20f214a4d827f1a5ff0) fix(ci): verify package inputs and dependency notices
- [`8ca4a54`](https://github.com/soulsteads/soulsteads-model-router/commit/8ca4a54909477e3a03ebae621f5ed28d830c407c) fix(ci): validate the exact release asset set
- [`ce96b25`](https://github.com/soulsteads/soulsteads-model-router/commit/ce96b259b92903549c004b197027407054587bee) ci: build Model Router release assets
- [`6eb5003`](https://github.com/soulsteads/soulsteads-model-router/commit/6eb50030d67077b0372eb2dd056712e25790e093) feat: add Docker and Podman deployment
- [`9f27d84`](https://github.com/soulsteads/soulsteads-model-router/commit/9f27d848cce4407b27ea8a45fdfc0efd31d0fbb8) test(codex): make storage permission fixture independent of umask
- [`17113e2`](https://github.com/soulsteads/soulsteads-model-router/commit/17113e2d5c772ab554b9670af7a18d235802be81) chore(release): prepare v0.2.0
- [`8b2fc65`](https://github.com/soulsteads/soulsteads-model-router/commit/8b2fc65da586673bdcc6a3a639f60ba2d7738c03) docs: check session-pin loss before migrating traffic
- [`8621acd`](https://github.com/soulsteads/soulsteads-model-router/commit/8621acd55ad293c4140b1e58664f0fc4f5fa650d) Update Model Router policy planning and client compatibility
