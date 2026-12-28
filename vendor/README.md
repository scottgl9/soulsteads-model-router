# Reviewed Platform build-time components

This source bundle contains Python packaging helpers, Rust modules compiled
into the binary, and settings storage console assets. The vendored files are exact committed public source from
[Platform 89cc9b9](https://github.com/soulsteads/soulsteads-platform/tree/89cc9b9b4be956610146c7e3aaebe875b60cc197),
under Apache-2.0 (see the repository LICENSE and NOTICE).

The exact reviewed manifest SHA-256 is
b71508d9b29e40a8ffd15f032ef44a398223a57685e32942c8bac214b1e8761b.
The scripts verify the independent pin and all selected component hashes
before using the fixed local helper filenames. Existing native artifact
policy and qualification remain product-owned.

For a reviewed pin update, use the immutable
[Platform exporter 89cc9b9](https://github.com/soulsteads/soulsteads-platform/blob/89cc9b9b4be956610146c7e3aaebe875b60cc197/tooling/component_bundle.py)
from a trusted local checkout. Use the component selection from
`scripts/verify-platform-source.sh` and a new output directory. Independently review the
source commit, generated manifest pin and component identities. Update
the loader pin and test review pins explicitly as part of the reviewed
source change. No developer network access is needed for normal packaging
or verification of the committed bundle.

The reviewed `platform/` Git submodule and generated bundle share the
same exact commit. Fresh trusted CI uses
`bash scripts/verify-platform-source.sh` to validate the committed gitlink
and declaration before initializing only Platform, then checks the committed
snapshot against its public source with the canonical offline verifier.
For an already initialized clean reviewed checkout, run the canonical
`verify-consumer` command directly with the commit, selected components
and independent manifest digest above. Update the gitlink, generated
bundle, independent manifest pin and tests in the same reviewed commit.

A source archive, crate or installed release does not initialize the
submodule. It retains the generated build inputs and existing offline
product verification; no runtime or package-consumer fetch is required.

The build also includes the exact `rust-strict-json` component for bounded parsing with duplicate-key rejection. The optional `rust-local-decision` client uses it for local Vela choices. Operator consent, allowed inputs, and execution policy stay in this product.

The optional `rust-local-registration` module handles the private, one-use desktop setup page. Owner records, password checks and sessions stay in this product.
