# Request correlation

**[Model Router](../README.md)**  /  [All guides](README.md)

Use a server-issued request ID to connect a client-visible outcome to the matching structured records. This guide is about correlation, not access or authentication.

**On this page:** [Request lifecycle events](#request-lifecycle-events) · [Verify correlation behavior](#verify-correlation-behavior)

Soulsteads Router generates a fresh opaque 128-bit ID for each incoming HTTP request. It returns the ID in `X-Request-ID`, replacing any caller-supplied value so arbitrary caller metadata does not become log identity. IDs are correlation metadata, not credentials.

Structured JSON events expose the ID in `span.request_id` (and the request entry of `spans`). Route selection, skips, upstream failures, retries, and successful routing inside the handler share the request span. Body polling is instrumented too, so stream errors after response headers retain the original ID.

## Request lifecycle events

- `request rejected or failed`: response status >= 400, including admission and validation errors. The event reports status, not request content.
- `request response headers`: successful response headers; this does not prove stream completion.
- `request stream failed`: body-consumption error with a safe category, without raw upstream errors, body contents, or secrets.
- `request body completed`: response body exhausted without a body error. An HTTP error body can complete too; inspect its status and preceding events.
- `request body cancelled` and `request handler cancelled`: terminal cancellation observations, emitted when the body or handler is dropped before normal completion. Cancellation can happen before response, before the first body poll, or mid-stream.

Background health/qualification probes are not incoming HTTP requests and do not receive these IDs. Existing route/stage fields identify probe failures. IDs are local correlation metadata, not distributed tracing; Soulsteads Router does not currently propagate them to upstream providers. Client cancellation can drop a response body without a completion event. Request/body completion describes server-side polling and does not prove remote receipt or display.

## Verify correlation behavior

Build the binary and set `SOULSTEADS_ROUTER_TEST_HOST` to an address assigned to your
test host, as described in [development checks](DEVELOPMENT.md#real-http-fixture-processes).
Then run the fixture from the repository root:

```sh
python3 tests/stream_deadline_validation.py
```

This script checks unique server IDs, replacement of spoofed IDs, rejection correlation, route/stream-error correlation, and primary transport failure followed by fallback success under the same ID against isolated HTTP fixtures. It is a local fixture check, not evidence of production deployment or remote behavior.

## Real-time telemetry and OpenTelemetry

Operator `/status` includes `realtime_telemetry`: a bounded in-memory ring
buffer (500 events, newest first in the payload) of request lifecycle stages —
route selected, attempt started/finished, first output, headers, rejected
(including `no_serving_capacity`), repetition detected, and terminal — with
request ID, alias/route, endpoint, and elapsed milliseconds. No prompt or
response text is stored. Repetition detection hashes normalized 8-word output
sequences in memory and flags a sequence repeated at least 3 times. For Chat
Completions it follows words across streaming chunks; for Responses streams it
checks the validated completed or incomplete response, not individual events
or an optional tail. Buffered replies are checked too. For Responses reasoning,
only validated summaries are checked. It keeps each choice, text part, and
output channel separate and ignores tool arguments.
`agent_loop_detected` flags a long passage (about 31 words) that also appears
in the same output channel for at least 3 different prompts within about 5
minutes. Visible text and reasoning count separately. Only hashes are kept,
and a retry or replay of the same prompt counts once.

The dashboard shows these events in **Live request telemetry** and refreshes
status every 5 seconds while signed in and visible.

For OpenTelemetry, build with the optional `otel` feature and set
`OTEL_EXPORTER_OTLP_ENDPOINT` to an OTLP/gRPC collector (for example
`http://127.0.0.1:4317`). Existing `tracing` request spans/events are then
exported as `soulsteads-router` traces alongside the JSON audit log. Without
the feature or endpoint, no exporter runs.

Capacity queue: when no compatible route has a free slot, Router waits up to
`SOULSTEADS_QUEUE_WAIT_MS` before returning 503 `no_serving_capacity` with
`Retry-After`. The value is read once at startup and defaults to 0, which
returns the 503 immediately; set it to opt in to queueing. Retry polling includes
per-credential fairness jitter so one looping client does not win every freed
slot. Queued waits appear in realtime telemetry as `queued_for_capacity`.

For a **direct generated auto alias** with an existing affinity lease, Router
first tries the same compatible, authorized and serving endpoint when a slot
is available. If it is busy or ineligible, Router immediately tries the other
compatible serving routes using existing occupancy, priority and rotation.
It does not add paid routes or change explicit aliases (including an explicit
alias using the auto name), routing-policy model pins or physical concurrency
limits. Selection is a bounded observation of changing capacity, not a
reservation of every backend slot.

Direct generated-auto requests distinguish 503 `no_serving_capacity` (all
currently eligible permits unavailable; they may be reserved by work,
probes or quarantine, not necessarily active model work), `no_compatible_serving_route` (none currently
authorized, compatible and serving), `serving_capacity_changed` (a race
changed the bounded admission snapshot), and `capacity_queue_expired` (the
opt-in wait budget ran out). Request-level validation retains specific
context/capability errors, and the overall deadline still returns 504
`timeout_budget`. Direct-auto admission checks both deadlines again under
the selection lock immediately before committing a physical placement:
when already expired it does not refresh a live affinity lease, create a
new one or advance selection rotation. These generic responses disclose no route or credential
details. Existing explicit alias error contracts are unchanged.
