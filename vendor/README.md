# Reviewed Platform build-time components

This source bundle contains Python packaging helpers and two Rust modules
compiled into the binary. It needs no Platform service or runtime download. The vendored files are exact committed public source from
[Platform 9b1cd292](https://github.com/soulsteads/soulsteads-platform/tree/9b1cd292266ca56c4e20004e479198d3e01951dc),
under Apache-2.0 (see the repository LICENSE and NOTICE).

The exact reviewed manifest SHA-256 is
ef6f61c35705aeab18c81d91ac3456a636e5b358cf8a97e731d2bc4226644607.
The scripts verify the independent pin and all selected component hashes
before using the fixed local helper filenames. Existing native artifact
policy and qualification remain product-owned.

For a reviewed pin update, use the immutable
[Platform exporter 9b1cd292](https://github.com/soulsteads/soulsteads-platform/blob/9b1cd292266ca56c4e20004e479198d3e01951dc/tooling/component_bundle.py)
from a trusted local checkout, selecting python-release, python-elf-projection,
rust-strict-json and rust-local-decision in a new output directory. Independently review the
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
