"""Verify the pinned, build-owned Platform component snapshot before use.

The source checkout and ancestors must be trusted/exclusive. This is an
offline integrity check, not signature, publication or path authorization.
No Git checkout, network, registry or runtime dependency is required.
"""
from hashlib import sha256
import json
import os
from pathlib import Path
import runpy
import stat

BUNDLE = Path(__file__).resolve().parents[1] / "vendor/soulsteads-platform"
SOURCE_COMMIT = "97401055e9d67fb5f1f304e7b2b3f0b4ff388663"
MANIFEST_SHA256 = "f5ae9ce7e7c4cec17adbce8a010206bbac764ea2de7a5c73fa4044a007511dd0"
REPOSITORY = "https://github.com/soulsteads/soulsteads-platform"
SOURCES = {
    "rust-private-service": "crates/platform-service/src/private_service.rs",
    "rust-user-service": "crates/platform-service/src/user_service.rs",
    "rust-systemd-literal": "crates/platform-service/src/systemd_literal.rs",
    "rust-service-systemd": "crates/platform-service/src/service_systemd.rs",
    "rust-service-launchd": "crates/platform-service/src/service_launchd.rs",
    "rust-service-control": "crates/platform-service/src/control.rs",
    "rust-loopback-cookie": "crates/platform-web-security/src/loopback_cookie.rs",
    "rust-product-app": "crates/platform-core/src/product_app.rs",
    "rust-user-layout": "crates/platform-core/src/user_layout.rs",
    "rust-local-registration": "crates/platform-auth/src/local_registration.rs",
    "rust-strict-json": "crates/platform-config/src/strict_json.rs",
    "rust-local-decision": "crates/platform-local-decision/src/local_decision.rs",
    "rust-product-settings": "crates/platform-config/src/product_settings.rs",
    "rust-product-json-fields": "crates/platform-product-adapters/src/product_json_fields.rs",
    "rust-database": "crates/platform-config-store/src/database.rs",
    "rust-config-reviews": "crates/platform-config-store/src/config_reviews.rs",
    "rust-config-store": "crates/platform-config-store/src/config_store.rs",
    "rust-config-postgres": "crates/platform-config-store/src/config_postgres.rs",
    "rust-config-sqlite": "crates/platform-config-store/src/config_sqlite.rs",
    "rust-config-cli": "crates/platform-config-store/src/config_cli.rs",
    "ui-config-storage": "ui/config-storage.js",
    "ui-config-storage-css": "ui/config-storage.css",
    "python-release": "tooling/platform_release.py",
    "python-elf-projection": "tooling/platform_elf_projection.py",
}
MAX_BYTES = 1024 * 1024


def read_regular(path):
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        stream = os.fdopen(descriptor, "rb")
    except BaseException:
        os.close(descriptor)
        raise
    with stream:
        before = os.fstat(stream.fileno())
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or not 0 < before.st_size <= MAX_BYTES:
            raise ValueError("Invalid Platform bundle file")
        data = stream.read(MAX_BYTES + 1)
        after = os.fstat(stream.fileno())
        identity = lambda s: (s.st_dev, s.st_ino, s.st_mode, s.st_nlink, s.st_size, s.st_mtime_ns, s.st_ctime_ns)
        if len(data) != before.st_size or identity(before) != identity(after) or identity(after) != identity(path.stat(follow_symlinks=False)):
            raise ValueError("Platform bundle file changed during verification")
        return data


def verify(bundle=BUNDLE):
    bundle = Path(bundle)
    if not bundle.is_dir() or bundle.is_symlink():
        raise ValueError("Expected a real Platform component directory")
    expected = {"components.json", *(Path(source).name for source in SOURCES.values())}
    if {p.name for p in bundle.iterdir()} != expected:
        raise ValueError("Unexpected Platform component file set")
    data = read_regular(bundle / "components.json")
    if sha256(data).hexdigest() != MANIFEST_SHA256:
        raise ValueError("Platform component manifest pin mismatch")
    manifest = json.loads(data)
    if (set(manifest) != {"schema_version", "repository", "source_commit", "components"}
            or type(manifest["schema_version"]) is not int or manifest["schema_version"] != 1
            or manifest["repository"] != REPOSITORY or manifest["source_commit"] != SOURCE_COMMIT
            or set(manifest["components"]) != set(SOURCES)):
        raise ValueError("Invalid Platform component manifest")
    for name, source in SOURCES.items():
        file = Path(source).name
        content = read_regular(bundle / file)
        if manifest["components"][name] != {
            "source": source, "file": file, "bytes": len(content), "sha256": sha256(content).hexdigest(),
        }:
            raise ValueError("Platform component identity mismatch")
    return manifest


def load_component(name):
    if name not in SOURCES or not name.startswith("python-"):
        raise ValueError("Unknown Platform build component")
    verify(BUNDLE)
    return runpy.run_path(str(BUNDLE / Path(SOURCES[name]).name))
