# Multiuser Router: team catalog and credential admission (R1)

**Status: proposed production design, with isolated R1/R2 synthetic test fixtures only.** The current Router is a private operator-managed service with workload credentials. This draft adds no runtime team access, authentication mode, provider credentials, route, endpoint or quota behavior. The table below retains the historical source inventory from the original design. Baseline: `cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41` (Router package 0.4.0).

## What teams should eventually be able to do

An operator defines the routes and providers a host is prepared to use. Team A can use its approved local models; Team B can use a different local model or an explicitly approved cloud account. Each sees its own available catalog and consumption, and neither can select a disallowed provider, exceed its granted budget or inspect the other's traffic.

R1 is intentionally narrower: an isolated SQLite identity/membership and catalog-entitlement model that produces a validated, effective credential policy for synthetic requests. Do not add live team accounts, routes, API behavior, provider accounts, or a new operator console until the later integration gate is complete.

## Historical implementation inventory and gaps

| Boundary | Current source evidence | Required change |
| --- | --- | --- |
| Catalog and credential policies | [src/config.rs:17–45](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/config.rs#L17-L45), [src/config.rs:511–538](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/config.rs#L511-L538), [src/config.rs:758–843](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/config.rs#L758-L843) | Globally named routes, aliases and routing policies; workload credentials already have explicit aliases, route allowlists, cloud flag, class/rate/burst/capacity and operator flag. None is a team membership. |
| Persistent API keys | [src/key_manager.rs:24–49](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/key_manager.rs#L24-L49), [src/key_manager.rs:156–240](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/key_manager.rs#L156-L240), [src/key_manager.rs:443–533](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/key_manager.rs#L443-L533) | SQLite v1 credential+key verifier store, time-limited Argon2 verification and revocation. It lacks a tenant identity, membership or team catalog. Keep raw keys out of storage and logs. |
| Console and enrollment | [src/dashboard_accounts.rs:67–139](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/dashboard_accounts.rs#L67-L139), [src/dashboard_accounts.rs:167–234](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/dashboard_accounts.rs#L167-L234), [src/dashboard_auth.rs:39–90](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/dashboard_auth.rs#L39-L90), [src/dashboard_auth.rs:284–306](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/dashboard_auth.rs#L284-L306) | One-time operator setup in slot 1 and revocable cookie sessions without a principal ID; global authoring/status view. A human console account is not a workload credential or global operator by default. |
| Capacity and reload | [src/auth_control.rs:3–103](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/auth_control.rs#L3-L103), [src/state.rs:59–121](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/state.rs#L59-L121), [src/status.rs:931–985](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/status.rs#L931-L985) | Per-credential rate state, shared class and physical-route capacities, invalid key-store reload closes authentication. Tenant aggregate limits and immutable admitted scope are needed, without resetting counters at reload. |
| Request admission, models and routing | [src/main.rs:523–620](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/main.rs#L523-L620), [src/handlers.rs:15–81](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/handlers.rs#L15-L81), [src/routing_plan.rs:123–163](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/routing_plan.rs#L123-L163), [src/routing_plan.rs:260–283](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/routing_plan.rs#L260-L283), [src/model_routing.rs:52–101](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/model_routing.rs#L52-L101) | Authentication and requested alias checks before planner; route, cloud and endpoint eligibility and bounded decision candidates. Empty legacy allowed-routes means unrestricted list, so multiuser must not accidentally inherit that meaning. |
| Sessions and observability | [src/session_pin.rs:125–141](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/session_pin.rs#L125-L141), [src/status.rs:511–565](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/status.rs#L511-L565), [src/audit_identity.rs:10–39](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/src/audit_identity.rs#L10-L39) | Pins use credential name, requested alias and explicit session; status exposes global route URLs/models/receipts to authorized operator. Namespace stable IDs, scope results and preserve nonsecret policy provenance. |

## Reconciliation with current Router

This consolidated draft is based on current main `641a967`. The historical
references above remain useful as evidence of the original design, not current
line-number claims. Today's [credential policy](../src/config.rs) still defines
host-controlled aliases/routes, explicit cloud permission, classes and
workload limits. [Managed key verification](../src/key_manager.rs) and
[single-operator account enrollment](../src/dashboard_accounts.rs) remain
separate from the proposed team principal. [Session affinity](../src/session_pin.rs)
and [request planning](../src/routing_plan.rs) still use the existing runtime
identity and route controls; this test fixture does not replace either.

Current Router also has reviewed settings storage using SQLite by default or
an explicitly selected PostgreSQL settings scope, as described in the
[first-run storage guide](FIRST-RUN.md). A configured storage scope (even one
named `team`) is not a workload identity, human membership, tenant policy,
route entitlement or quota. A future team catalog requires independent
transactional authorization and storage semantics. Likewise, the new Auto
pool, reservation of direct-only endpoint capacity, managed endpoint
selection, and staged routing activation remain host policies. A future team
admission layer must preserve these policies and intersect them with team
entitlements; neither storage sharing nor Auto activation confers team access.

## R1: isolated foundation

The consolidated draft contains a private module (`src/team_catalog.rs`) compiled only via `#[cfg(test)]` in the existing Router binary crate, using its existing bundled SQLite dependency ([Cargo.toml:29–35](https://github.com/soulsteads/soulsteads-model-router/blob/cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41/Cargo.toml#L29-L35)). Keep it disconnected from serving code, existing key-store and dashboard data, live upstream clients, configuration reload and provider accounts. No new listener, login path, runtime endpoint, API token format, source of routing truth or operator permission is part of this slice.

Define distinct product-local principals:

- Host operator controls the admitted catalog, allowed destinations, capability/health qualification and physical limits. A team administrator is not automatically a host operator.
- Human user/team membership may administer explicitly assigned team metadata in a later phase, but cannot make API requests or assume another identity by setting a header.
- Workload credential has stable opaque credential ID, owning team, explicit approved capabilities, authorization revision and expiry. It belongs to an explicitly selected team; no inferred membership from alias, credential name, request payload, domain or user-agent.

Proposed entities: teams, users, memberships, catalog grants, team workload bindings, and bounded audit metadata. A team grant points to host-admitted opaque catalog IDs; alias labels may overlap across teams. Foreign keys and transactional validation keep credential/team assignments and resource references consistent. Reading a team catalog queries only the admitted scope, not a global catalog followed by UI filtering.

The pure policy projection accepts an authenticated/admitted synthetic credential and an immutable approved catalog snapshot. The effective alias and route set is the intersection of its explicit grants and host catalog capability. Explicitly empty team routes means **deny**, not the current legacy empty-list wildcard. A policy referencing an unauthorized judge/model/default/decision candidate or an invalid destination fails validation rather than silently choosing another provider. Preserve endpoint capability, health eligibility, context limit and explicit cloud permission independently; a team grant alone must never enable cloud routing or a new upstream account.

In R1, project metadata and validate candidate references only. Do not install a live catalog, route a request, create a live key, call a token endpoint, copy secret files, or access existing sessions. Keep the current single-operator and workload credential behavior unchanged.

### Storage and capacity

Choose bundled SQLite by default with private product-local state, explicit schema version and transactional updates. For R1 use a disposable new DB with tenant-qualified constraints, no-follow open, private journals/auxiliaries, trusted directory ownership and safe parent, and bounded reads. Existing key verifier DB stays separate and unchanged in this slice; a future compatibility/cutover review must decide how authoritative assignments and verifier references are coordinated, with explicit owner approval. Do not automatically assign all existing keys to new teams.

A later storage interface may support an opt-in PostgreSQL implementation for coordinated deployments; qualify its transactional isolation, uniqueness, concurrency, restart, backup and revocation semantics separately. No external database dependency is required out of the box. Neither database should store raw provider secrets or turn an invalid/missing membership into a permissive default.

Keep three different limits separate:

- Workload rate/burst and in-flight ceilings (existing semantics).
- Aggregate team admission limits across credentials, including streams; stable team/class keys and accounting across reload, with a global safety bound.
- Physical route/provider capacity shared across teams regardless of team labels. A name change cannot manufacture capacity.

Monetary or token-budget enforcement is a later feature requiring durable reservations and terminal reconciliation, including interrupted streams, retries, unknown provider outcomes and provider usage evidence. Requests/minute does not establish a monetary quota.

## R2: synchronous synthetic admission and completion

The fixture extends the R1 catalog with explicit requested alias and exact
host-selected route admission; a missing selection never falls back to an
alternate route. It rechecks the catalog instance, workspace and revision
before recording a synthetic call. Separate team start-rate and in-flight
counts share one synthetic global physical capacity, using manually advanced
window ticks. It does not implement production per-route or provider quota,
concurrent/distributed admission, persistent counters, real time, provider
execution, credentials or endpoint discovery.

Each accepted synthetic start has an origin-bound, non-cloneable completion
receipt and monotonic active start ID. An unrelated catalog or policy with
the same numeric team and start IDs cannot complete it; a foreign or unknown
receipt is returned intact without changing the recipient's counters or active
records. The original policy must still be able to finish the same operation.
Revocation/re-enrollment invalidates old scopes; fresh grants do not reset
team usage. These controls qualify a proposed model in a synchronous disposable
fixture, not a production permission or a recovery protocol.

## Existing fixture coverage (not production acceptance)

Preserved from draft #174 (design), #175 (R1 fixture) and #176 (R2 fixture,
including the independent review's origin-binding correction). The exact
combined module is unchanged from the final R2 revision.

| Fixture cases | Covered in this draft |
| --- | --- |
| R1: catalog and explicit route | Same alias across workspaces, cross-workspace membership refusal, explicit cloud grant, empty/malformed/unknown references deny. |
| R1: storage and revision | Private create/no-follow/no-clobber, schema refusal, foreign-key integrity, atomic rollback, stale scope after independent-connection revocation and re-enrollment/reopen. |
| R2: exact selection and capacity | Missing/alternate route refusal without synthetic call, explicit positive selection, distinct team rate and in-flight/global capacity, window changes that preserve active work, stale/regranted scope without usage reset. |
| R2: receipt binding | Independent catalogs and policies with identical numeric IDs, foreign/unknown receipt refusal with unchanged state, positive completion by the exact originating policy. |

The five R1 and five R2 unit-test groups previously passed under locked Rust
1.100.0 on their own historical feature trees. The consolidated current-main
candidate still needs fresh exact-tree native tests and independent review.
To reproduce just the isolated R1/R2 groups from the repository root with the
Rust toolchain used by the historical fixture runs and pinned native release
build:

```sh
cargo +1.100.0 test --locked --bin soulsteads-router team_catalog::tests
```

Expect exactly ten passing tests (five R1 and five R2). The fixture creates
its own disposable private SQLite roots and requires no Router listener,
existing configuration, provider credentials or external endpoint. A passing
filtered run is only the synthetic qualification; run the ordinary locked
Router test suite and applicable manual Linux/macOS CI before marking the
consolidated draft ready.

The pilot does not implement human membership, workload credential expiry,
production audit, endpoint capability matching, judge/default/fallback or
session-pin enforcement, real concurrent admission, monetary/token accounting,
provider custody or PostgreSQL team-catalog storage. The broader acceptance
matrix below therefore remains open. In particular, passing the synthetic
fixtures cannot authorize enabling team accounts, inference endpoints or
provider access in a live Router.

## Later integration gates (not R1 or R2)

1. **Complete authorization matrix.** Authenticate to a product-local principal before any request routing, status data, secret access or provider side effect. Validate every path: chat, Responses, embeddings, audio, passthrough, decision intake, native providers, model enumeration, status and policy reload/control. Intersect explicit team and credential grants for requested alias, all candidates, fallback, retries, judge/decision route, pinned route and cloud permission; no alternate endpoint bypass. Unknown team/catalog/route/account references or unavailable policy fail closed.
2. **Scoped human administration.** Add local SQLite membership/enrollment first; an optional identity provider can later map a verified immutable issuer+subject to a deliberately admitted user/team. Keep owner bootstrap, host operator, team admin, workload API credentials and downstream launch authorities separate. No default team administrator sees global route URLs, provider/account secrets, host configuration or other teams' receipts. Maintain an explicit independent host-only configuration review.
3. **Actual request lifecycle.** Use an immutable authorized catalog/principal generation per accepted operation and re-check authorization before undispatched effects; revocation denies new admissions, without silently replaying or transferring already-dispatched requests. Scope session and affinity pins by stable team and workload identity, explicit conversation and approved target. Honor pin conflicts and capacity; no unauthorized rebind. Preserve fail-closed invalid key-store behavior and prevent stale/counter-reset loopholes across reload.
4. **Provider custody and routing.** Keep host-approved destination/account config, opaque team-specific approved secret references and explicit cloud consent. Never expose secret values/paths through a team UI or derive credentials from an ordinary client request. A provider unavailable or unapproved for this team does not authorize another provider or cloud fallback. Peer service login/Manager launch does not automatically grant Router operator authority.
5. **Scoped telemetry and quotas.** Restrict team accounting, model listings and status/receipts to admitted resources; preserve separate host operator observability. Qualify aggregate team and per-workload limits plus shared physical concurrency under requests, streams, cancellations, retries/reload and independent key rotation. Add durable spend/token accounting only when terminal usage and reservations can be reconciled.

## Acceptance gates

These are the broader proposed acceptance gates, **not executed production results**. The isolated R1/R2 fixture groups above provide partial test coverage only. All R1 fixtures use local disposable SQLite and synthetic identities/catalog records; no real provider accounts, keys, network or live configuration. Later runtime tests may use a controlled loopback upstream with exact request counts, independent receipt logs and no externally routed calls.

| Gate | Pass | Fail |
| --- | --- | --- |
| R1-01 Identity | Two teams with equal credential/alias display names remain distinct; one credential cannot be attached to another tenant, and an unverified/expired/revoked principal reads no grant. | Client metadata or names imply membership or credential authority. |
| R1-02 Catalog | Each projection returns exactly its admitted aliases and routes; omitted/empty multiuser routes deny; invalid references and nonexplicit cloud grant refuse. | Alias or fallback resolves across teams, empty grant becomes wildcard, or provider choice silently broadens. |
| R1-03 Planner | Valid synthetic policy can be projected consistently; unauthorized decision/judge/default/fallback/pin candidate or endpoint capability mismatch is rejected. No live handler/provider is called. | Any unsupported or ungranted target becomes eligible. |
| R1-04 Persistence | SQLite private/no-follow store, foreign keys and atomic grants; restart gives same IDs, failed transaction leaves no partial assignment, corrupt/missing state refuses. | Cross-tenant relation, unsafe path or permissive fallback. |
| R1-05 Compatibility | Existing service and v1 key-store, first-run operator UI, route/auth configuration and current tests are unchanged. | Additional account/login or altered live routing, credentials or quotas. |
| Later runtime | Across every API path, two synthetic teams get separate `/models` and scoped status, no upstream count for denied targets, explicit approved provider only; aggregate team and global capacity hold; stream termination frees reservations; reload/revocation denies stale new dispatch. | Cross-team model/status exposure, credential leak, bypass through fallback/endpoint, shared capacity exceeded or stale auth accepted. |

The isolated R1/R2 draft finishes after exact test evidence and independent review, with the applicable current manual native Linux/macOS qualification passing. Production multiuser remains unsupported until the remaining authority, endpoint, capacity, identity and custody gates are separately implemented and qualified.
