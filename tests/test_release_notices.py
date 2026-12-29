"""Exercise the notice generator used by the release build with local fixtures."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


BUILD_SCRIPT = Path(__file__).resolve().parents[1] / 'scripts/build-release-bundle.sh'


@unittest.skipUnless(BUILD_SCRIPT.is_file(), 'requires the source checkout release builder')
class ReleaseNoticeTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.repo = root / 'repo'
        self.repo.mkdir()
        self.source = root / 'fixture-crate'
        self.source.mkdir()
        self.bundle = root / 'bundle'
        self.bundle.mkdir()
        self.metadata = root / 'metadata.json'
        self.metadata.write_text(json.dumps({
            'resolve': {'root': 'router', 'nodes': [
                {'id': 'router', 'deps': [{'pkg': 'dependency', 'dep_kinds': [{'kind': None}]}]},
                {'id': 'dependency', 'deps': []},
            ]},
            'packages': [{'id': 'dependency', 'name': 'fixture-crate', 'version': '1.0.0',
                          'manifest_path': str(self.source / 'Cargo.toml'),
                          'license': 'Apache-2.0', 'license_file': None}],
        }), encoding='utf-8')
        script = BUILD_SCRIPT.read_text(encoding='utf-8')
        self.script = script.split("<<'PY'\n", 1)[1].split('\nPY\n', 1)[0]
        self.notices = self.bundle / 'dependency-notices'

    def generate(self):
        return subprocess.run([sys.executable, '-B', '-c', self.script,
                               self.metadata, self.bundle, self.repo], capture_output=True, text=True, timeout=10)

    def assert_missing_notice_fails(self):
        result = self.generate()
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn('No nonempty license or notice files for fixture-crate-1.0.0', result.stderr)
        self.assertFalse((self.notices / 'INDEX.tsv').exists())

    def test_spdx_declaration_without_notice_fails(self):
        self.assert_missing_notice_fails()

    def test_whitespace_only_notice_fails(self):
        (self.source / 'LICENSE').write_bytes(b' \n\t')
        self.assert_missing_notice_fails()

    def test_notice_is_indexed_and_preserved_byte_for_byte(self):
        notice = b'Synthetic notice.\r\n'
        (self.source / 'LICENSE').write_bytes(notice)
        (self.source / 'NOTICE').touch()
        result = self.generate()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.notices / 'fixture-crate-1.0.0' / 'LICENSE').read_bytes(), notice)
        self.assertIn('fixture-crate-1.0.0\tApache-2.0\tLICENSE\n',
                      (self.notices / 'INDEX.tsv').read_text())

    def prepare_objc2(self, name='objc2-core-foundation'):
        checksum = {
            'objc2-core-foundation': '2a180dd8642fa45cdb7dd721cd4c11b1cadd4929ce112ebd8b9f5803cc79d536',
            'objc2-system-configuration': '7216bd11cbda54ccabcab84d523dc93b858ec75ecfb3a7d89513fa22464da396',
        }[name]
        metadata = json.loads(self.metadata.read_text())
        metadata['packages'][0].update(name=name, version='0.3.2',
            source='registry+https://github.com/rust-lang/crates.io-index',
            repository='https://github.com/madsmtm/objc2',
            license='Zlib OR Apache-2.0 OR MIT')
        self.metadata.write_text(json.dumps(metadata))
        (self.source / '.cargo_vcs_info.json').write_text(json.dumps({
            'git': {'sha1': '7b1abfd750a2cacaea71d6a56ecfb83cb7de560b'},
            'path_in_vcs': f'framework-crates/{name}'}))
        (self.repo / 'Cargo.lock').write_text(f'[[package]]\nname = "{name}"\nversion = "0.3.2"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "{checksum}"\n')
        self.supplement = self.repo / 'third_party/cargo-notices/objc2-0.3.2/LICENSE.md'
        self.supplement.parent.mkdir(parents=True)
        self.supplement.write_bytes((BUILD_SCRIPT.parents[1] / 'third_party/cargo-notices/objc2-0.3.2/LICENSE.md').read_bytes())
        self.target = self.notices / f'{name}-0.3.2'
        self.checksum = checksum

    def assert_supplement_rejected(self, message):
        result = self.generate()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(message, result.stderr)
        self.assertFalse((self.notices / 'INDEX.tsv').exists())

    def assert_objc2_supplement(self):
        result = self.generate()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.target / 'LICENSE.md').read_bytes(), self.supplement.read_bytes())
        self.assertIn(self.checksum, (self.target / 'ORIGIN.txt').read_text())
        self.assertIn('LICENSE.md, ORIGIN.txt', (self.notices / 'INDEX.tsv').read_text())
        self.assertIn('Bundled notice and provenance files', (self.notices / 'INDEX.tsv').read_text())

    def test_core_foundation_verified_supplement(self):
        self.prepare_objc2()
        self.assert_objc2_supplement()

    def test_system_configuration_verified_supplement(self):
        self.prepare_objc2('objc2-system-configuration')
        self.assert_objc2_supplement()

    def test_missing_supplement_rejected(self):
        self.prepare_objc2()
        self.supplement.unlink()
        self.assert_supplement_rejected('Missing upstream notice')

    def test_changed_supplement_rejected(self):
        self.prepare_objc2()
        self.supplement.write_bytes(b'not the upstream license')
        self.assert_supplement_rejected('Upstream notice checksum mismatch')

    def test_wrong_vcs_origin_rejected(self):
        self.prepare_objc2()
        (self.source / '.cargo_vcs_info.json').write_text(json.dumps({
            'git': {'sha1': '0' * 40},
            'path_in_vcs': 'framework-crates/objc2-core-foundation'}))
        self.assert_supplement_rejected('Upstream notice VCS mismatch')

    def test_wrong_lock_checksum_rejected(self):
        self.prepare_objc2()
        lock = self.repo / 'Cargo.lock'
        lock.write_text(lock.read_text().replace(self.checksum, '0' * 64))
        self.assert_supplement_rejected('Upstream notice lock mismatch')

    def test_wrong_registry_rejected(self):
        self.prepare_objc2()
        metadata = json.loads(self.metadata.read_text())
        metadata['packages'][0]['source'] = 'git+https://example.invalid'
        self.metadata.write_text(json.dumps(metadata))
        self.assert_supplement_rejected('Upstream notice metadata mismatch')

    def test_existing_crate_notice_keeps_normal_path(self):
        self.prepare_objc2()
        (self.source / 'LICENSE').write_bytes(b'Synthetic crate notice.')
        result = self.generate()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.target / 'LICENSE').read_bytes(), b'Synthetic crate notice.')
        self.assertFalse((self.target / 'ORIGIN.txt').exists())
        self.assertIn('Files supplied by the crate', (self.notices / 'INDEX.tsv').read_text())
