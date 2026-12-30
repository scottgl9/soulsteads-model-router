# Operator console

**[Model Router](../README.md)**  /  [All guides](README.md)

Use the console to inspect routes, draft configuration changes and sign in as an operator. Its credential and listener are separate from inference traffic. Do not use an inference API key to sign in.

**On this page:** [Choose the sign-in method](#choose-the-sign-in-method) · [Browser onboarding](#browser-onboarding) · [CLI onboarding without a browser](#cli-onboarding-without-a-browser) · [Customize the workspace](#customize-the-workspace) · [Configure and inspect Auto](#configure-and-inspect-auto) · [Find the backend behind a model alias](#find-the-backend-behind-a-model-alias) · [Visualize and draft routing policies](#visualize-and-draft-routing-policies) · [Review and activate staged routing changes](#review-and-activate-staged-routing-changes) · [Private HTTPS or SSH access](#private-https-or-ssh-access)

The operator console listens on loopback, separately from the inference API. Running it is optional. Set `SOULSTEADS_ROUTER_DASHBOARD_PORT` and `SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR` together. Choose a **nonexistent** state directory under a trusted, writable parent for first run. The service creates the private directory and a one-time `setup-code` file; it does not initialize an existing empty directory. If initialized state is damaged, restore it from backup rather than trying to reinitialize it. On a fresh eligible local first-endpoint setup, open the private `open-setup.html` file in that state directory on the Router host to create a username and password. The launcher is one-use and expires after 15 minutes. Use the private `setup-code` if it expires or if you prefer manual enrollment. For user-service installations, `service install --user --dashboard --require-setup-code` retains code-only enrollment; foreground deployments can set `SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE=1`. Existing dashboards, key-only, managed and remote paths remain unchanged.

For an empty managed first-endpoint configuration, a deployment may set
`SOULSTEADS_ROUTER_FIRST_ALIAS=local-chat` to suggest that alias when a local
model is selected. It is only a suggestion: the operator can edit it before
saving. Existing configurations, cloud models and manually edited aliases keep
their normal behavior. The optional value must be a lowercase alias of 1–58
letters, digits, hyphens or underscores, starting with a letter or digit;
`auto` is reserved. An invalid value is rejected when first-endpoint setup is
enabled for an empty configuration; it is not used for an existing one.

To open the optional Linux native desktop client, run `soulsteads-router app`. The app uses an explicit `--port PORT` first, then `~/.soulsteads/router/desktop.port`, then the installed dashboard configuration. It automatically opens a pending private launcher only when it matches that port; `--open-setup /absolute/path/open-setup.html` selects one explicitly. The desktop client must be installed separately.

For an installed user service, use `soulsteads-router service status` (or `status --json`), `start`, `stop`, `restart`, `enable`, or `disable`. `service uninstall --yes` removes the user service definition and retains Router configuration and data. These controls do not manage system-scope units.

## Choose the sign-in method

Set `SOULSTEADS_ROUTER_DASHBOARD_AUTH` to `key`, `password`, or `both` (default). Key onboarding is the default choice in the browser. In `both` mode the browser also lets you create a password, or both credentials at once. Password-only installations remain compatible. The setting controls which methods may be used; it doesn't create credentials for an existing account. Keep at least one of the account's configured methods enabled.

## Browser onboarding

1. Open `/dashboard` at the configured console origin and enter the **One-time enrollment code**.
2. Choose a sign-in method. If you choose **Username and password**, enter those credentials and select **Create account**. This completes password-only setup; there is no key confirmation.
3. If you choose **Operator key** or **Key and password**, select **Complete setup**. The browser generates the operator key locally. Save it in your password manager, then select **I saved my key**. Only then does the browser send a verifier to the router. The plaintext key never reaches the router during setup.
4. Sign in using your chosen key or username/password to receive a browser session. The enrollment code cannot sign in, and the operator key cannot authorize inference.

**If interrupted:** before key confirmation, start again with the same enrollment code. If the response is lost after password creation or key confirmation, reload to check whether setup completed. If it did, sign in with the credential you created. The key can also authenticate a read-only console `/dashboard/status` request using an `Authorization: Bearer` header.

## CLI onboarding without a browser

On the router host, run the command as the user that owns the console state, while the console is running:

```sh
soulsteads-router dashboard onboard PORT STATE_DIR/setup-code NEW_KEY_FILE
```

Replace `PORT`, `STATE_DIR`, and `NEW_KEY_FILE` with your values. The command requires `key` or `both` mode and uses the same one-time setup state as the browser. It creates a new mode-0600 key file in a directory you own that is not group- or world-writable. It does not overwrite a file or print the key. It makes the output durable before submitting the verifier, so retain the private file if the HTTP outcome is uncertain. Verify it against the operator console before retrying. Transfer the key to your approved password manager; never put it in Git or chat.

### Open from a local Agent Manager

Set `SOULSTEADS_ROUTER_DASHBOARD_MANAGER_ORIGIN=http://127.0.0.1:PORT` to the
exact Agent Manager origin on the same trusted machine. Keep the Router
console on its own canonical loopback origin and enable console key login.
Store the **Router console operator key**, not an inference key or the
legacy status key, in Manager's Vault and bind it to this dashboard.
The integration is off by default. Router issues tickets only on `launch.sock`
inside its dashboard state directory. Configure that absolute socket path in
Manager. Run both products as the same trusted OS user; the state directory
must be private, and its ancestors must be real directories protected from
replacement by other users. A root-owned sticky directory is allowed. Choose
a short state path within the platform's Unix socket path limit.
Only redemption uses the browser's loopback connection. Do not reverse-proxy
it. Upgrade both products before enabling the integration.

A launch uses the operator key server-side to mint a 20-second, single-use
ticket. Only the configured Manager origin can redeem it for the normal
Router session cookie. No key or ticket goes in a URL. Signing out of Router
ends its session; locking Manager's Vault prevents new launches and does not
sign out an existing Router session.


### Change the operator sign-in

Open **Account settings** and enter the current password, the username you
want to use, and the new password twice. Saving ends every browser session.
Existing operator keys and inference credentials remain usable.

For a stopped dashboard, use `dashboard change-owner-stdin STATE_DIR` with a
private pipe containing a JSON object with the string fields `current_password`,
`username`, `password` and `confirmation`. `STATE_DIR` is the configured dashboard
state directory. Restart Router and sign in with the updated credentials.


## Customize the workspace

Open **Overview** to check route availability. Select a count to filter
**Routes**. Switch **Route usage** between the last five minutes and the
lifetime of the current counters. A retried request can make multiple attempts.

- Use **Sections** on narrow screens. **All panels** keeps the entire reference
  on one page. Copy a section URL to return to that view after signing in.
- Press **Ctrl+K** or **⌘K** to find a section, route, alias or policy.
  Use the arrow keys and Enter to open a result. Press **/** to focus
  the visible search field or open the finder.
- Use **Console preferences** beside the search button to choose appearance,
  spacing, startup section, route layout, event count and refresh interval.
  Save to remember these choices in this browser. **Restore defaults** followed
  by **Save preferences** clears them. A private window with storage blocked
  applies changes for the current tab.
- Status refresh defaults to every five seconds in an account session and
  manual for bearer access. Polling pauses in hidden tabs. These settings
  affect how frequently the console reads status. **Settings storage**
  controls the separate backend health and affinity intervals.

The console only saves the preset display choices in browser storage. Search
terms, request IDs, endpoint addresses, credentials and drafts stay out of it.

Use **Recent probes** to filter for last failures or sort by latency.
In **Request telemetry**, narrow the time window, stage or route, then
select **Trace request** to see every retained stage for that request ID,
including stages outside the filters. Records can expire while the view is
open. Prompts and model responses stay out of the timeline.

## Configure and inspect Auto

Clients can send `auto` as a chat model ID to use the local pool. Open
**Auto mode** to check the running alias, context limit, available routes,
streaming, tools and optional Vela preferences. A read-only session can
inspect eligibility. A manually defined alias that uses the same name has
its own mappings and takes precedence.

![Auto mode shows one available route, one reserved for direct requests and a pending restart.](images/auto-mode.png)

This example uses two test endpoints. The router currently accepts 8,192
tokens. The saved limit of 4,096 takes effect after a restart.

1. Under **Which routes can serve a request?**, choose a client grant,
   enter the estimated total input and output tokens, and select any
   required features. Each row explains availability, including direct-only
   endpoints and busy routes. This check uses the current snapshot. It
   sends no prompt, makes no model call and reserves no slot. Affinity,
   rate limits, live load and policy rules can change the actual decision.
2. For a [managed local setup](FIRST-RUN.md#route-requests-automatically),
   choose **Configure Auto**. Select the endpoints to include and compare
   context limits. **Use suggested** keeps all selected local models in
   range up to 32,768 tokens. **Largest context** can leave smaller models
   out. Clearing a checkbox reserves that endpoint for direct requests.
   Compatible new local endpoints join by default. The setup client's
   shared concurrency limit counts each local endpoint once, so
   direct-only lanes remain available when the Auto pool is full (up to
   1,024 total local lanes).
3. Check the impact before choosing **Save auto settings**. At least one
   local text endpoint must fit. Change any saved Vela topic pointing to a
   departing endpoint first. Disabling Auto removes its Vela preference
   and preserves the direct-only choices. The same draft appears in
   **Model endpoints**. **Undo Auto edits** reverts to the saved pool.
4. Compare **Running now** with the saved status. **Refresh settings**
   rereads the file and asks before discarding edits. If another operator
   saved first, refresh and review the newer settings. Restart Router to
   activate saved changes, then check the pool again.
5. Send a request from the client and expand **Why this model?** under
   **Recent Auto decisions**. Each route retains its latest managed
   receipt for up to five minutes. A later direct request can replace an
   Auto receipt. Use **Trace request** when its events are still available.

For CLI equivalents, context limits and Vela privacy settings, see
[Route requests automatically](FIRST-RUN.md#route-requests-automatically).

## Find the backend behind a model alias

Open **Model aliases & endpoints** to see the configured local mappings: client-facing alias → router route → upstream model ID and physical API base URL. Search by alias, route, model ID, or address. Each route shows its priority and whether it is primary, fallback-only, or disabled for that alias. All routes for a matching alias remain visible so you can compare them. For a proxied route, the proxy endpoint is distinct from its configured physical route and endpoint. **Inspect route** shows the same mapping alongside the route's current health and probe results.

These addresses are operator-only configuration, not client grants or proof that a request used an endpoint. Redacted diagnostics still omit them. Native cloud provider targets are shown by provider in routing policies; they do not resolve through this local route catalog.

A previously serving route appears as **stale** when its latest health check or serving qualification expires. For a proxied route, its physical route must also have current serving evidence. The route table and preview use the same health snapshot. The route table shows available capacity separately from health, and **Inspect route** shows the age of the last check and the latest successful qualification.

In **Inspect route**, expand **Why this model?** to see the latest routed managed request that ended on that route in the past five minutes. The receipt shows the actual route decision, health at dispatch, terminal result, timings and reported tokens when available. The configured first hop describes the router's immediate connection. A relay can place the physical backend elsewhere. Use the request ID to correlate the receipt with the request audit. Refresh to read the current snapshot. Receipts are operator-only, held in memory for the active policy generation and omitted from redacted diagnostics.

## Visualize and draft routing policies

Open **Routing policies** to compare rules in order, with separate columns for each rule, its match conditions, and its target. Active policies show ordered rules, local judging (if enabled), and the default. Shadow policies serve the default and show rule matches only as advice. Local and cloud decision candidates appear in separate groups. These are configuration paths, not evidence that an individual credential can use a target or that a particular request ran there.

Use the routing diagram in this order:

1. Read the flow, then expand **Detailed selection order** for rules and candidates.
2. Expand **Preview a request** and change the sample credential class, endpoint, size and features. The preview highlights the configured path for that shape, or the serving baseline in shadow mode. It does not run a model or evaluate private text matches. If a private condition makes the active path indeterminate, no path is highlighted.
3. Expand **Access & policy details** to see the policy identity and credentials with the virtual-alias grant. These are not target grants.

To draft a policy in a signed-in operator session:

1. Choose **New routing policy draft**. The visual editor shows the request, ordered rules, model targets and decision/default branch as you work.
2. Choose a mode and a default target, then add or reorder rules. **Rule template** can start a rule for tools, image input, streaming, large requests or the Responses endpoint. Duplicate a rule to try another destination. Use **Edit conditions** to check every match before validation.
3. Optionally configure a managed local decision model, its candidate aliases, timeout and guidance. Switching to Shadow keeps the settings in the export but never calls the model. To remove them, clear **Configure local decision model**.

A draft does not create backend connections or credentials.

For an existing policy, **Edit visual draft** pre-fills the current configuration only when the displayed projection can be copied without losing any fields. When the policy uses private matchers, hidden judge guidance or conditions the form cannot represent, **Start replacement draft** instead starts with only the alias. Re-enter everything you want to retain. If a copied policy changes while the draft is open, discard it and open a fresh one before validating.

A new draft cannot replace an existing virtual alias. Use the draft action beside that alias instead. A configuration change invalidates earlier validation. If a selected alias changes provider, review the new provider and confirm it before validating again.

Use **Preview draft** to inspect the draft's rule order and test a request shape without sending it to the router. **Validate draft** checks the definition against the current router configuration. It does not run a judge or a provider, prove reachability or model quality, or change the router. After validation, copy the JSON fragment or select **Download YAML**. Merge the single entry into `routing_policies` in your YAML policy rather than adding a second key or replacing the whole mapping. Review the [routing and cloud grant rules](ROUTING.md), run `soulsteads-router --check-config CONFIG.yaml`, and use [local reload](OPERATIONS.md#reload-policy-or-restart-safely) for routing-only changes, or a controlled restart for changes outside reload limits. Drafts are kept only in the current page; save the fragment before closing or reloading it. Treat it as private if you entered private matchers or guidance.

## Review and activate staged routing changes

The service owner can enable `SOULSTEADS_ROUTER_DASHBOARD_ROUTING_RELOAD=1`
when starting the account console. Leave it unset or `0` for read-only operation.
This grants **every signed-in account session** the ability to activate already
staged routing changes. Use only on a trusted operator origin. Status bearer
requests and the legacy inference dashboard cannot do this.

1. Keep a private copy of the current file. Stage the validated change at the
   service's existing config path (regular file, not a symlink, up to 4 MiB).
   The disk file is also the next startup configuration, even if you never
   activate it. Avoid concurrent file edits. Do not stage unreviewed changes.
2. In **Routing policies**, select **Review staged changes**. Compare the active
   and staged maps. Review private text rules and decision guidance in the file;
   these stay redacted. This validates configuration, not backend readiness,
   per-request authorization or model quality. No inference request is sent.
3. Choose **Activate reviewed changes** within two minutes. Only the latest
   review is valid, in the same session, for the reviewed file bytes, live
   generation and authentication state. The page checks the new generation and
   policy hash against fresh status. On an uncertain result, refresh and check
   before retrying. No automatic retry or service restart occurs.
4. For rollback, stage the backup and repeat review and activation, subject to
   the [same reload limits](OPERATIONS.md#reload-policy-or-restart-safely).
   Dismissing a review or a failed reload does **not** restore the file.

## Private HTTPS or SSH access

For a private TLS reverse proxy, set `SOULSTEADS_ROUTER_DASHBOARD_ORIGIN` to its exact canonical HTTPS origin (for example `https://router.example.internal`, without a trailing slash). Use the same setting for the host-local onboarding CLI. The console stays on loopback, validates the actual `Host` and, for writes, `Origin` headers, and issues `Secure`, `HttpOnly`, `SameSite=Strict` cookies. Do not expose this listener directly or enable access from public networks.

Restrict access at the proxy to the intended private network. Preserve the configured `Host` and forward the **client's** `Origin` unchanged; do not synthesize it from the proxy configuration. Forward only the console routes (`/`, `/dashboard`, `/dashboard/auth-options`, `/dashboard/setup`, `/dashboard/setup/key`, `/dashboard/login`, `/dashboard/login/key`, `/dashboard/logout`, `/dashboard/status`, `/dashboard/routing/validate`) and its dashboard CSS, JavaScript, and favicon. Do not proxy inference routes to the console or leave alternate static versions of its login assets in front of it. Disable caching and do not log credential headers, bodies, or setup responses. The inference listener and the legacy inference registry are not changed by these settings.

**Optional routing reload:** Only if `SOULSTEADS_ROUTER_DASHBOARD_ROUTING_RELOAD=1` is enabled and remote activation is intended, also forward exactly `POST /dashboard/routing/reload` for both review and activation. Preserve the session cookie, `Host` and original `Origin` as above. Do not log request or response bodies, retry activation automatically, or allow a wildcard under `/dashboard/routing/`. Otherwise keep this endpoint blocked.

Without a private HTTPS proxy, leave the origin unset and use SSH local port forwarding instead:

```sh
ssh -o ExitOnForwardFailure=yes -N -L 4012:127.0.0.1:4012 router-host
```

Visit `http://127.0.0.1:4012/dashboard`. If the console uses a different port, use that port on both sides of the tunnel so the host check matches.
