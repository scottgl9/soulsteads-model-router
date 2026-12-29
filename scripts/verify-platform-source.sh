#!/usr/bin/env bash
# CI only: independently pinned, fresh trusted public source checkout.
PLATFORM_COMMIT=97401055e9d67fb5f1f304e7b2b3f0b4ff388663
PLATFORM_MANIFEST_SHA256=f5ae9ce7e7c4cec17adbce8a010206bbac764ea2de7a5c73fa4044a007511dd0
set -euo pipefail
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_TERMINAL_PROMPT=0 GIT_ALLOW_PROTOCOL=https
[[ "$PLATFORM_COMMIT" =~ ^[0-9a-f]{40}$ ]]
[[ -f .gitmodules && ! -L .gitmodules ]]
modules=$(git rev-parse HEAD:.gitmodules)
[[ "$(git ls-tree HEAD -- .gitmodules)" == "100644 blob $modules"$'\t.gitmodules' ]]
[[ "$(git ls-files --stage -- .gitmodules)" == "100644 $modules 0"$'\t.gitmodules' ]]
[[ "$(git hash-object --no-filters .gitmodules)" == "$modules" ]]
git config --no-includes --blob HEAD:.gitmodules -z --list |
  cmp -s - <(printf '%s\0' $'submodule.platform.path\nplatform' \
    $'submodule.platform.url\nhttps://github.com/soulsteads/soulsteads-platform')
[[ "$(git ls-tree HEAD -- platform)" == "160000 commit $PLATFORM_COMMIT"$'\tplatform' ]]
[[ "$(git ls-files --stage -- platform)" == "160000 $PLATFORM_COMMIT 0"$'\tplatform' ]]
# Fresh checkout: no pre-existing local submodule URL override.
if git config --local --get-all submodule.platform.url >/dev/null; then
  exit 1
fi
git -c submodule.recurse=false -c credential.helper= submodule update --init --checkout -- platform

python3 -B platform/tooling/component_bundle.py verify-consumer \
  --consumer . --bundle vendor/soulsteads-platform \
  --commit "$PLATFORM_COMMIT" --component python-release --component python-elf-projection \
  --component rust-strict-json \
  --component rust-local-decision \
  --component rust-product-settings --component rust-product-json-fields \
  --component rust-config-reviews \
  --component rust-database \
  --component rust-config-store --component rust-config-postgres --component rust-config-sqlite \
  --component rust-config-cli --component ui-config-storage --component ui-config-storage-css \
  --component rust-local-registration \
  --component rust-loopback-cookie \
  --component rust-product-app \
  --component rust-user-layout \
  --component rust-service-control \
  --component rust-service-launchd \
  --component rust-service-systemd \
  --component rust-systemd-literal \
  --component rust-user-service --component rust-private-service \
  --manifest-sha256 "$PLATFORM_MANIFEST_SHA256"

# Independently reviewed source-only developer build helper (not the runtime gitlink).
# Platform cc6410ff3541553e01b439a13b464e6fe24d865a; manifest SHA-256:
# 3acb9dde07738eebe58d3f11fbcb55e620de1c2619c4439c6dd1fc27977f0f2e
printf '%s  %s\n' '63f909549c59d375affb37ab40a3cf3dc72198af565256afda91589af4079866' 'vendor/soulsteads-build.sha256' | shasum -a 256 -c -
(cd vendor && shasum -a 256 -c soulsteads-build.sha256)

# Generated root installer wrapper, independently pinned to public Platform
# 09b3be7a08c2f7624a92e8a3aad141b46aefbeaf (upgrade helper, not the runtime gitlink).
# Reproduce inner: generate_dynamic.py router --with-release-hooks
# Generated body SHA-256: 79d3a710f155932087e0e5d08a928221c003c46d9acc71e86d70dca489a23893
# Shared linux-user-service-upgrade.sh SHA-256: 7729c2664efd1891200999d734007ef4c2457c46568c4473cd918643931be46d
printf '%s  %s\n' '36fe13436279b063c115e48dc503d2fa9b0a0ac9862bd3f1f89b8f704ba4a14f' 'install.sh' | shasum -a 256 -c -
