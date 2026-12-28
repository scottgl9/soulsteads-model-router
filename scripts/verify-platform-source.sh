#!/usr/bin/env bash
# CI only: independently pinned, fresh trusted public source checkout.
PLATFORM_COMMIT=d5090c7cf9cbea907939553af2f1ae9a353a8327
PLATFORM_MANIFEST_SHA256=0b205e1955f3aa28b0399ea7d33162fc9ee2e6ffd72427c57b6024f1e88ece78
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
