"""Offline verification of the exact reviewed, vendored Platform bundle."""
from hashlib import sha256
from pathlib import Path
import runpy
import shutil
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
S = runpy.run_path(str(ROOT / "scripts/platform_components.py"))
BUNDLE = ROOT / "vendor/soulsteads-platform"


class PlatformComponents(unittest.TestCase):
    def fixture(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        bundle = root / "components"
        shutil.copytree(BUNDLE, bundle)
        return bundle

    def test_exact_reviewed_manifest_and_component_bytes(self):
        # Independent immutable review pins, not read from components.json.
        self.assertEqual(sha256((BUNDLE / "components.json").read_bytes()).hexdigest(),
                         "f5ae9ce7e7c4cec17adbce8a010206bbac764ea2de7a5c73fa4044a007511dd0")
        manifest = S["verify"]()
        self.assertEqual(manifest["source_commit"], "97401055e9d67fb5f1f304e7b2b3f0b4ff388663")
        for file, source, digest in [
            ("private_service.rs", "crates/platform-service/src/private_service.rs",
             "48b501a5b9c2aec045657da17f421232937eef1fad90ed2ef6668e7bf3219f9a"),
            ("local_registration.rs", "crates/platform-auth/src/local_registration.rs",
             "c4dee1cef11defee03aae204cddd3bac6e84e8a7d79636d7befefd1645d3bd6a"),
            ("product_app.rs", "crates/platform-core/src/product_app.rs",
             "840ca5ee737f4bdcc3acb767a82057bedd0cc9ea629a3f8c6209b4a7aa57b688"),
            ("user_layout.rs", "crates/platform-core/src/user_layout.rs",
             "d2bd807f8ee364790b1bcd519d4324dbaa2e572cee71906c904a7d8562627f80"),
            ("platform_release.py", "tooling/platform_release.py",
             "94167973b49de7e6d383ad2b15b32dca9109d2d417ea67bbbec956c2e2a4f0f1"),
            ("platform_elf_projection.py", "tooling/platform_elf_projection.py",
             "9a08e9813bcd0694e4fc21bb6aff1b25c890b7adaf9e7e5f3775da9312b56b22"),
            ("strict_json.rs", "crates/platform-config/src/strict_json.rs",
             "527360dc4f5ec44948994e68b9c6dce62066c716cd9a0c67f186316f0a1acd5a"),
            ("local_decision.rs", "crates/platform-local-decision/src/local_decision.rs",
             "b28a2d8fe3ec1100acd5f133bf610a54d2708b40793ca284a9acce7d13f1ddf8"),
        ]:
            info = next(x for x in manifest["components"].values() if x["file"] == file)
            self.assertEqual(info["source"], source)
            self.assertEqual(sha256((BUNDLE / file).read_bytes()).hexdigest(), digest)

    def test_rust_sources_are_verified_and_never_executed_as_build_helpers(self):
        for name in (name for name in S["SOURCES"] if name.startswith("rust-")):
            with self.assertRaisesRegex(ValueError, "Unknown Platform build component"):
                S["load_component"](name)

    def test_manifest_and_component_tampering_refused(self):
        for file in ["components.json", *(Path(source).name for source in S["SOURCES"].values())]:
            with self.subTest(file=file):
                bundle = self.fixture()
                with (bundle / file).open("ab") as stream:
                    stream.write(b"\n# changed fixture\n")
                with self.assertRaises(ValueError):
                    S["verify"](bundle)

    def test_extra_missing_symlink_and_hardlink_refused(self):
        import os
        for mode in ["extra", "missing", "symlink", "hardlink"]:
            with self.subTest(mode=mode):
                bundle = self.fixture()
                file = bundle / "platform_release.py"
                outside = bundle.parent / "other"
                if mode == "extra":
                    (bundle / "extra").touch()
                elif mode == "missing":
                    file.unlink()
                else:
                    shutil.copyfile(file, outside)
                    file.unlink()
                    (file.symlink_to(outside) if mode == "symlink" else os.link(outside, file))
                with self.assertRaises((ValueError, OSError)):
                    S["verify"](bundle)

    def test_refuses_changed_bytes_before_loading_helper(self):
        from unittest.mock import patch
        bundle = self.fixture()
        with (bundle / "platform_release.py").open("ab") as stream:
            stream.write(b"\n# changed fixture\n")
        with patch.dict(S["load_component"].__globals__, {"BUNDLE": bundle}), \
                patch("runpy.run_path") as loader:
            with self.assertRaises(ValueError):
                S["load_component"]("python-release")
            loader.assert_not_called()

    def test_release_scripts_use_verified_helpers(self):
        release = runpy.run_path(str(ROOT / "scripts/release-manifest.py"))
        package = runpy.run_path(str(ROOT / "scripts/package-deb.py"))
        self.assertIn("pack", release["_PLATFORM"])
        self.assertIn("project_needed_packages", package["_PLATFORM_ELF"])
        with self.assertRaises(ValueError):
            S["load_component"]("unknown")


if __name__ == "__main__":
    unittest.main()
