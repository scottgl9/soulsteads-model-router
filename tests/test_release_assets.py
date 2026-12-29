"""Exercise the exact artifact manifest code with local files and read-only stubs."""
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/release-manifest.py"
exports = runpy.run_path(SCRIPT)
with (ROOT / "Cargo.toml").open("rb") as manifest:
    TAG = "v" + tomllib.load(manifest)["package"]["version"]
WRONG_TAG = "v0.4.0"  # An existing stable release that belongs to another checkout.
REPO, COMMIT = "soulsteads/soulsteads-model-router", "a"*40


class ReleaseAssets(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.payload = self.root / "dist"
        self.payload.mkdir()
        self.names = exports["expected_names"](TAG)
        for name in self.names:
            (self.payload / name).write_text("Synthetic asset " + name)

    def test_wrong_version_cannot_create_checksums_even_for_matching_filenames(self):
        for platform in (None, "linux-x86_64"):
            with self.subTest(platform=platform):
                stage = self.root / (platform or "all")
                stage.mkdir()
                for name in exports["expected_names"](WRONG_TAG, platform):
                    (stage / name).write_bytes(b"fixture")
                with self.assertRaisesRegex(ValueError, "Cargo.toml"):
                    exports["generate_checksums"](WRONG_TAG, stage, platform)
                self.assertFalse((stage / "SHA256SUMS").exists())

    def test_wrong_publication_tag_fails_before_remote_checks(self):
        for prerelease in (True, False):
            with self.subTest(prerelease=prerelease), patch("subprocess.check_output") as remote:
                remote.side_effect = AssertionError("unexpected remote call")
                with self.assertRaisesRegex(ValueError, "Cargo.toml"):
                    exports["verify_published"](WRONG_TAG, REPO, "42", COMMIT,
                                                expected_prerelease=prerelease)
                remote.assert_not_called()

    def test_canonical_archive_ignores_ownership_mode_and_mtime(self):
        bundle = self.root / "router"
        bundle.mkdir()
        binary = bundle / "soulsteads-router"
        binary.write_text("fixture binary")
        binary.chmod(0o711)
        a, b = self.root / "a.tar.gz", self.root / "b.tar.gz"
        exports["pack"](bundle, a, 1_725_000_000)
        binary.chmod(0o755)
        exports["pack"](bundle, b, 1_725_000_000)
        self.assertEqual(a.read_bytes(), b.read_bytes())
        with tarfile.open(b) as tar:
            member = tar.getmember("router/soulsteads-router")
            self.assertEqual((member.uid, member.gid, member.mode), (0, 0, 0o755))
        with self.assertRaises(FileExistsError):
            exports["pack"](bundle, a, 1_725_000_000)

    def test_symlink_archive_is_refused_without_partial_output(self):
        bundle = self.root / "router"
        bundle.mkdir()
        (bundle / "unexpected").symlink_to("/tmp")
        output = self.root / "no.tar.gz"
        with self.assertRaises(ValueError):
            exports["pack"](bundle, output, 1_725_000_000)
        self.assertFalse(output.exists())

    def test_manifest_is_exact_and_ordered(self):
        exports["generate_checksums"](TAG, self.payload)
        manifest = (self.payload / "SHA256SUMS").read_text()
        self.assertEqual([row.split()[1] for row in manifest.splitlines()], self.names)
        with self.assertRaises(ValueError):
            exports["generate_checksums"](TAG, self.payload)

    def test_unexpected_file_or_missing_file_is_refused(self):
        (self.payload / ".unverified").touch()
        with self.assertRaises(ValueError):
            exports["generate_checksums"](TAG, self.payload)
        (self.payload / ".unverified").unlink()
        (self.payload / self.names[0]).unlink()
        with self.assertRaises(ValueError):
            exports["generate_checksums"](TAG, self.payload)

    def release_fixtures(self):
        exports["generate_checksums"](TAG, self.payload)
        assets = [
            {"name": path.name, "state": "uploaded", "size": path.stat().st_size,
             "digest": "sha256:" + sha256(path.read_bytes()).hexdigest(),
             "browser_download_url": f"https://github.com/{REPO}/releases/download/{TAG}/{path.name}"}
            for path in self.payload.iterdir()
        ]
        return assets, (self.payload / "SHA256SUMS").read_bytes()

    def verify(self, assets, manifest, target=COMMIT, *, prerelease=False,
               expected_prerelease=False, draft=False):
        release = {"id": 42, "tag_name": TAG, "draft": draft, "prerelease": prerelease, "immutable": True}
        ref = f"refs/tags/{TAG}"
        with patch.dict(exports["verify_published"].__globals__, {"get_json": lambda path: assets if "/assets?" in path else release}):
            with patch("subprocess.check_output", side_effect=[f"{'b'*40}\t{ref}\n{target}\t{ref}^{{}}\n", manifest]) as command:
                exports["verify_published"](TAG, REPO, "42", COMMIT,
                                            expected_prerelease=expected_prerelease)
        self.assertEqual([call.args[0][0] for call in command.call_args_list], ["git", "curl"])

    def test_accepts_only_existing_exact_bytes_and_tag(self):
        assets, manifest = self.release_fixtures()
        self.verify(assets, manifest)
        with self.assertRaisesRegex(ValueError, "peel"):
            self.verify(assets, manifest, target="c"*40)
        with self.assertRaisesRegex(ValueError, "checksum manifest bytes"):
            self.verify(assets, manifest+b"\n")

    def test_exact_prerelease_channel_and_draft_refusal(self):
        assets, manifest = self.release_fixtures()
        self.verify(assets, manifest, prerelease=True, expected_prerelease=True)
        for actual, expected in [(True, False), (False, True), ("true", True)]:
            with self.subTest(actual=actual, expected=expected):
                with self.assertRaisesRegex(ValueError, "published release/channel"):
                    self.verify(assets, manifest, prerelease=actual,
                                expected_prerelease=expected)
        with self.assertRaisesRegex(ValueError, "published release/channel"):
            self.verify(assets, manifest, prerelease=True,
                        expected_prerelease=True, draft=True)
        with self.assertRaisesRegex(ValueError, "must be a boolean"):
            self.verify(assets, manifest, prerelease=True, expected_prerelease="true")
        with self.assertRaisesRegex(ValueError, "peel"):
            self.verify(assets, manifest, target="c"*40, prerelease=True,
                        expected_prerelease=True)
        asset = next(item for item in assets if item["name"] != "SHA256SUMS")
        asset["digest"] = "sha256:" + "f"*64
        with self.assertRaisesRegex(ValueError, "must cover"):
            self.verify(assets, manifest, prerelease=True, expected_prerelease=True)

    def test_versioned_prerelease_asset_names_match_native_contract(self):
        self.assertEqual(exports["expected_names"]("v0.5.0"), [
            "soulsteads-model-router-linux-aarch64.tar.gz",
            "soulsteads-model-router-linux-x86_64.tar.gz",
            "soulsteads-model-router-v0.5.0-macos-arm64.tar.gz",
            "soulsteads-model-router-v0.5.0-macos-x86_64.tar.gz",
            "soulsteads-model-router_0.5.0-1_amd64.deb",
            "soulsteads-model-router_0.5.0-1_arm64.deb",
        ])

    def test_explicit_channel_argument_is_validated(self):
        for value in ("", "yes", "1", "TRUE"):
            result = subprocess.run(
                ["python3", "-B", str(SCRIPT), "verify-published", TAG, REPO,
                 "42", COMMIT, "--expected-prerelease", value],
                capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 2)
            self.assertIn("invalid choice", result.stderr)

    def test_no_missing_extra_or_inconsistent_payloads(self):
        assets, manifest = self.release_fixtures()
        with self.assertRaisesRegex(ValueError, "six release payloads"):
            self.verify(assets[:-1], manifest)
        payload = next(asset for asset in assets if asset["name"] != "SHA256SUMS")
        payload["digest"] = "sha256:" + "f"*64
        with self.assertRaisesRegex(ValueError, "must cover"):
            self.verify(assets, manifest)

    @unittest.skipUnless(shutil.which("openssl") and shutil.which("jq"), "requires native release build tools")
    def test_release_smoke_uses_relative_path_in_private_fixture(self):
        # Execute the actual smoke block with a controlled binary and an
        # intentionally long runner directory. Native package jobs use the
        # real Router binary in the same block.
        scratch = self.root.resolve() / ("runner-" + "x" * 120)
        scratch.mkdir(mode=0o700)
        bundle_name = "fixture-bundle"
        bundle = scratch / bundle_name
        bundle.mkdir(mode=0o700)
        binary = bundle / "soulsteads-router"
        binary.write_text("""#!/usr/bin/env python3
import os
from pathlib import Path
import stat
import sys

root = Path.cwd()
assert sys.argv[1:] == ["--check-config", "./smoke.yaml"]
assert root.parent == Path(os.environ["RUNNER_TEMP"])
assert root.name.startswith("soulsteads-router-smoke.")
assert root.stat().st_uid == os.geteuid()
assert stat.S_IMODE(root.stat().st_mode) == 0o700
assert len(os.fsencode(root / "smoke.yaml.policy.sock")) > 107
assert (root / "smoke.yaml").is_file()
assert stat.S_IMODE((root / "smoke.key").stat().st_mode) == 0o600
""")
        binary.chmod(0o700)
        builder = (ROOT / "scripts/build-release-bundle.sh").read_text()
        block = builder.split("# Validate a disposable configuration without starting the service.\n", 1)[1]
        block = block.split("\ncargo +1.100.0 metadata", 1)[0]
        subprocess.run(["bash", "-c", "set -euo pipefail\n" + block],
                       env=dict(os.environ, RUNNER_TEMP=str(scratch), bundle=bundle_name),
                       check=True, capture_output=True, timeout=15)
        self.assertEqual(list(scratch.iterdir()), [bundle])

    def test_release_platforms_are_selected_before_runner_allocation(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        matrix = workflow.split("\n      matrix:\n", 1)[1].split("\n    env:", 1)[0]
        # Validate the actual folded expression, not the presence of runner names.
        # GitHub formats the two JSON fragments before expanding the matrix.
        expression = matrix.split("        include: >-\n", 1)[1]
        match = re.fullmatch(
            r"\s*\$\{\{\s*fromJSON\(format\('\[\{0\}\{1\}\]',\s*"
            r"'([^']+)',\s*github\.event_name == 'workflow_dispatch'\s*"
            r"&& '([^']+)'\s*\|\| ''\)\)\s*\}\}\s*",
            expression,
        )
        self.assertIsNotNone(match, "Release matrix must select the macOS suffix only on manual dispatch")
        linux, manual_suffix = match.groups()
        expected_linux = [
            {"runner": "ubuntu-24.04", "platform": "linux-x86_64", "target": "x86_64-unknown-linux-gnu",
             "machine": "x86_64", "deb": "amd64"},
            {"runner": "ubuntu-24.04-arm", "platform": "linux-aarch64", "target": "aarch64-unknown-linux-gnu",
             "machine": "aarch64", "deb": "arm64"},
        ]
        expected_macos = [
            {"runner": "macos-15-intel", "platform": "macos-x86_64", "target": "x86_64-apple-darwin",
             "machine": "x86_64"},
            {"runner": "macos-15", "platform": "macos-arm64", "target": "aarch64-apple-darwin",
             "machine": "arm64"},
        ]
        for event in ("push", "pull_request", "workflow_dispatch"):
            with self.subTest(event=event):
                manual = event == "workflow_dispatch"
                rows = json.loads("[" + linux + (manual_suffix if manual else "") + "]")
                self.assertEqual(rows, expected_linux + (expected_macos if manual else []))
        self.assertIn("  build:\n    if: github.event_name != 'release'\n", workflow)
        self.assertIn("  verify-published:\n    if: github.event_name == 'release'", workflow)

    def test_actions_only_packages_before_release(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertIn("scripts/build-linux-bundle.sh", workflow)
        self.assertIn("contents: read", workflow)
        self.assertNotIn("contents: write", workflow)
        self.assertNotIn("release upload", workflow)
        published = workflow.split("  verify-published:", 1)[1]
        before_platform = published.split("bash scripts/verify-platform-source.sh", 1)[0]
        self.assertIn("RELEASE_TAG: ${{ github.event.release.tag_name }}", before_platform)
        self.assertIn('[[ "$(git rev-parse HEAD)" == "$GITHUB_SHA" ]]', before_platform)
        self.assertIn('[[ "$RELEASE_TAG" == "v$version" ]]', before_platform)
        self.assertIn("EXPECTED_PRERELEASE: ${{ github.event.release.prerelease }}", workflow)
        self.assertIn('--expected-prerelease "$EXPECTED_PRERELEASE"', workflow)
        self.assertIn('tests/first_endpoint_setup.py "$binary"', workflow)
        self.assertIn("\"$binary\" setup --help | grep -F 'setup init [DIR]'", workflow)
        self.assertIn("\"$installed\" setup --help | grep -F 'setup init [DIR]'", workflow)
        builder = (ROOT / "scripts/build-release-bundle.sh").read_text()
        self.assertIn("--bin soulsteads-router", builder)
        self.assertIn("tests/service_install_validation.py --binary", builder)
        self.assertIn('soulsteads-router" --check-config', builder)


if __name__ == "__main__":
    unittest.main()
