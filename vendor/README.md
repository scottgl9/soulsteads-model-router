# Reviewed Platform build-time components

This source bundle contains Python packaging helpers, Rust modules compiled
into the binary, and settings storage console assets. The vendored files are exact committed public source from
[Platform 9740105](https://github.com/soulsteads/soulsteads-platform/tree/97401055e9d67fb5f1f304e7b2b3f0b4ff388663),
under Apache-2.0 (see the repository LICENSE and NOTICE).

The exact reviewed manifest SHA-256 is
f5ae9ce7e7c4cec17adbce8a010206bbac764ea2de7a5c73fa4044a007511dd0.
The scripts verify the independent pin and all selected component hashes
before using the fixed local helper filenames. Existing native artifact
policy and qualification remain product-owned.

For a reviewed pin update, use the immutable
[Platform exporter 9740105](https://github.com/soulsteads/soulsteads-platform/blob/97401055e9d67fb5f1f304e7b2b3f0b4ff388663/tooling/component_bundle.py)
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

## Generated root installer

The self-contained Bash `install.sh` is generated from the reviewed public
Platform commit `147755eab640fb8271acab05cb8f6dd97f81062c`, independently
of the product runtime gitlink. From a trusted checkout of that exact
Platform commit, run `python3 -B tooling/installer/generate_dynamic.py router
--check /absolute/path/to/router/install.sh` to reproduce and compare it.
The product source verifier also checks the reviewed generated script's
SHA-256. No Python is required to run the installer.
