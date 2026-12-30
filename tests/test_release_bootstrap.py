"""Exercise the plain README pipeline without claiming an empty stream installed."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "install.sh"


class ReleaseBootstrapTest(unittest.TestCase):
    def pipeline(self, content, *, help_only=False, failed_download=True):
        readme = (ROOT / "README.md").read_text()
        section = readme.split("## Install Model Router\n", 1)[1]
        command = section.split("```bash\n", 1)[1].split("\n```", 1)[0]
        self.assertEqual(command,
                         "curl -fsSL https://raw.githubusercontent.com/soulsteads/"
                         "soulsteads-model-router/main/install.sh | bash")
        if help_only:
            command += " -s -- --help"
        with tempfile.TemporaryDirectory(prefix="router-bootstrap-") as directory:
            root = Path(directory)
            fixture = root / "download"
            fixture.write_bytes(content)
            home = root / "home"
            home.mkdir(mode=0o700)
            env = dict(os.environ, HOME=str(home), TMPDIR=str(home),
                       FIXTURE_SCRIPT=str(fixture), FIXTURE_FAILURE=str(int(failed_download)))
            env.pop("SOULSTEADS_BIN_DIR", None)
            result = subprocess.run(
                ["bash", "--noprofile", "--norc", "-c",
                 'set +o pipefail; curl() { cat "$FIXTURE_SCRIPT"; '
                 'if [ "$FIXTURE_FAILURE" = 1 ]; then '
                 'printf "fixture download failed\\n" >&2; return 22; fi; }; eval "$1"',
                 "bash", command],
                env=env, capture_output=True, text=True, timeout=10,
            )
            self.assertEqual(list(home.iterdir()), [], "fixture must not install or write state")
            return result

    def test_empty_failed_download_does_not_claim_an_install(self):
        # A plain shell pipeline cannot propagate curl's status for empty stdin.
        # It still reports the download error and does not run an installer.
        result = self.pipeline(b"")
        self.assertEqual(result.stderr, "fixture download failed\n")
        self.assertEqual(result.stdout, "")

    def test_truncated_nonempty_download_cannot_start_installer(self):
        script = SCRIPT.read_bytes()
        self.assertTrue(script.endswith(b"\n}\n"))
        result = self.pipeline(script[:-2])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("fixture download failed", result.stderr)
        self.assertEqual(result.stdout, "")

    def test_complete_download_reaches_actual_script(self):
        result = self.pipeline(SCRIPT.read_bytes(), help_only=True, failed_download=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Usage: install.sh", result.stdout)
        self.assertIn("latest stable GitHub release", result.stdout)


if __name__ == "__main__":
    unittest.main()
