#!/usr/bin/env python3
from __future__ import annotations

import base64
import hashlib
import importlib.util
import json
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock


def load_module():
    path = Path(__file__).resolve().parent / "setup-circuits.py"
    spec = importlib.util.spec_from_file_location("setup_circuits", path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    # setup-circuits imports build_artifacts from the same directory.
    import sys

    sys.path.insert(0, str(path.parent))
    spec.loader.exec_module(module)
    return module


setup_circuits = load_module()

import build_artifacts
import build_pipeline


class DecodeSriTests(unittest.TestCase):
    def test_valid_sri(self) -> None:
        digest = hashlib.sha256(b"payload").digest()
        sri = "sha256-" + base64.b64encode(digest).decode("ascii")
        self.assertEqual(setup_circuits.decode_sri_sha256(sri), digest)

    def test_malformed_sri(self) -> None:
        with self.assertRaises(ValueError):
            setup_circuits.decode_sri_sha256("not-a-hash")
        with self.assertRaises(ValueError):
            setup_circuits.decode_sri_sha256("sha512-abc")
        with self.assertRaises(ValueError):
            setup_circuits.decode_sri_sha256("sha256-")
        with self.assertRaises(ValueError):
            setup_circuits.decode_sri_sha256("sha256-@@@")


class SetupCircuitsTests(unittest.TestCase):
    def _archive_bytes(self, payload: bytes = b"circuit-bytes") -> tuple[bytes, str]:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            package = root / "circuits-root"
            package.mkdir()
            (package / "proof.bin").write_bytes(payload)
            archive_path = root / "circuits.tar.gz"
            with tarfile.open(archive_path, "w:gz") as tar:
                tar.add(package, arcname="circuits-root")
            data = archive_path.read_bytes()
        digest = hashlib.sha256(data).digest()
        sri = "sha256-" + base64.b64encode(digest).decode("ascii")
        return data, sri

    def test_hash_match_and_marker(self) -> None:
        data, sri = self._archive_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            install_dir = base / "install"
            cache_dir = base / "cache"
            cache_dir.mkdir()
            (cache_dir / "circuits.tar.gz").write_bytes(data)

            setup_circuits.setup_circuits(
                release="v0.5.3",
                target={"os": "linux", "arch": "x86_64"},
                artifact="circuits.tar.gz",
                expected_archive_hash=sri,
                url="https://example.test/circuits.tar.gz",
                install_dir=install_dir,
                cache_dir=cache_dir,
            )
            self.assertTrue((install_dir / "proof.bin").is_file())
            marker = json.loads((install_dir / setup_circuits.MARKER_NAME).read_text(encoding="utf-8"))
            self.assertEqual(marker["release"], "v0.5.3")
            self.assertEqual(marker["archiveHash"], sri)
            self.assertEqual(marker["artifact"], "circuits.tar.gz")

    def test_hash_mismatch(self) -> None:
        data, _ = self._archive_bytes()
        wrong = "sha256-" + base64.b64encode(hashlib.sha256(b"other").digest()).decode("ascii")
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            cache_dir = base / "cache"
            cache_dir.mkdir()
            (cache_dir / "circuits.tar.gz").write_bytes(data)
            with self.assertRaises(RuntimeError):
                setup_circuits.setup_circuits(
                    release="v0.5.3",
                    target={"os": "linux", "arch": "x86_64"},
                    artifact="circuits.tar.gz",
                    expected_archive_hash=wrong,
                    url="https://example.test/circuits.tar.gz",
                    install_dir=base / "install",
                    cache_dir=cache_dir,
                )

    def test_idempotent_when_marker_matches(self) -> None:
        data, sri = self._archive_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            install_dir = base / "install"
            cache_dir = base / "cache"
            cache_dir.mkdir()
            (cache_dir / "circuits.tar.gz").write_bytes(data)
            kwargs = dict(
                release="v0.5.3",
                target={"os": "linux", "arch": "x86_64"},
                artifact="circuits.tar.gz",
                expected_archive_hash=sri,
                url="https://example.test/circuits.tar.gz",
                install_dir=install_dir,
                cache_dir=cache_dir,
            )
            setup_circuits.setup_circuits(**kwargs)
            first_mtime = (install_dir / "proof.bin").stat().st_mtime_ns
            with mock.patch.object(setup_circuits, "download_archive") as download:
                setup_circuits.setup_circuits(**kwargs)
                download.assert_not_called()
            self.assertEqual((install_dir / "proof.bin").stat().st_mtime_ns, first_mtime)

    def test_stale_marker_invalidates(self) -> None:
        data, sri = self._archive_bytes(b"fresh")
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            install_dir = base / "install"
            install_dir.mkdir()
            (install_dir / "proof.bin").write_bytes(b"stale")
            (install_dir / setup_circuits.MARKER_NAME).write_text(
                json.dumps(
                    {
                        "release": "v0.0.1",
                        "platform": {"os": "linux", "arch": "x86_64"},
                        "artifact": "old.tar.gz",
                        "archiveHash": "sha256-" + base64.b64encode(b"0" * 32).decode("ascii"),
                    }
                ),
                encoding="utf-8",
            )
            cache_dir = base / "cache"
            cache_dir.mkdir()
            (cache_dir / "circuits.tar.gz").write_bytes(data)
            setup_circuits.setup_circuits(
                release="v0.5.3",
                target={"os": "linux", "arch": "x86_64"},
                artifact="circuits.tar.gz",
                expected_archive_hash=sri,
                url="https://example.test/circuits.tar.gz",
                install_dir=install_dir,
                cache_dir=cache_dir,
            )
            self.assertEqual((install_dir / "proof.bin").read_bytes(), b"fresh")

    def test_main_installs_verified_versioned_caches(self) -> None:
        catalog = build_artifacts.load_catalog()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            archives = root / "archives"
            archives.mkdir()
            for key in ("circuits", "lezCircuits", "testnetV02Circuits"):
                bundle = catalog[key]
                data, sri = self._archive_bytes(key.encode())
                bundle["targets"]["x86_64-linux"]["archiveHash"] = sri
                name = f"logos-blockchain-circuits-{bundle['release']}-linux-x86_64.tar.gz"
                (archives / name).write_bytes(data)
            with (
                mock.patch.object(setup_circuits, "load_catalog", return_value=catalog),
                mock.patch.object(setup_circuits.platform, "system", return_value="Linux"),
                mock.patch.object(setup_circuits.platform, "machine", return_value="x86_64"),
                mock.patch.object(setup_circuits, "download_archive") as download,
            ):
                self.assertEqual(setup_circuits.main(["--install-dir", tmp, "--cache-dir", str(archives)]), 0)
                download.assert_not_called()
            for key in ("circuits", "lezCircuits", "testnetV02Circuits"):
                release = catalog[key]["release"]
                path = root / "logos" / "blockchain" / f"logos-blockchain-circuits-{release}-linux-x86_64"
                self.assertEqual((path / "proof.bin").read_bytes(), key.encode())

    def test_ci_cargo_profiles_set_cache_and_clears_single_version_override(self) -> None:
        with (
            mock.patch.dict(build_pipeline.os.environ, {"LBC_ROOT_DIR": "/old"}),
            mock.patch.object(build_pipeline.subprocess, "run") as run,
            mock.patch.object(build_pipeline, "write_timing_summary"),
            mock.patch("builtins.print"),
        ):
            run.return_value.returncode = 0
            for profile in ("ci-rust", "ci-generated", "ci-cli"):
                with self.subTest(profile=profile):
                    run.reset_mock()
                    self.assertEqual(build_pipeline.run_profile(profile), 0)
                    setup, *cargo = run.call_args_list
                    self.assertIn("scripts/setup-circuits.py", setup.args[0])
                    for call in cargo:
                        env = call.kwargs["env"]
                        self.assertEqual(env["XDG_CACHE_HOME"], setup.args[0][-1])
                        self.assertNotIn("LBC_ROOT_DIR", env)


class BuildArtifactCatalogTests(unittest.TestCase):
    def catalog(self) -> dict:
        catalog = build_artifacts.load_catalog()
        target = catalog["circuits"]["targets"]["x86_64-linux"]
        target.update(archiveHash="sha256-archive", sourceHash="sha256-source")
        return catalog

    def test_release_metadata_is_encoded_in_github_urls_only(self) -> None:
        catalog = self.catalog()
        target = build_artifacts.circuit_target_by_platform(catalog, "linux", "x86_64")
        url = build_artifacts.circuit_artifact_url(catalog, "v1.0.0+build", target)
        self.assertTrue(url.endswith("/v1.0.0%2Bbuild/logos-blockchain-circuits-v1.0.0%2Bbuild-linux-x86_64.tar.gz"))

    def test_target_exposes_archive_and_source_hashes(self) -> None:
        target = build_artifacts.circuit_target_by_platform(self.catalog(), "linux", "x86_64")
        self.assertEqual(target["archiveHash"], "sha256-archive")
        self.assertEqual(target["sourceHash"], "sha256-source")

    def test_target_requires_both_hash_domains(self) -> None:
        for key in ("archiveHash", "sourceHash"):
            with self.subTest(key=key):
                catalog = self.catalog()
                del catalog["circuits"]["targets"]["x86_64-linux"][key]
                self.assertIn(
                    f"circuits.targets.x86_64-linux.{key} is required",
                    build_artifacts.catalog_shape_errors(catalog),
                )

    def test_catalog_rejects_forked_sdks(self) -> None:
        for sdk in ("lez", "blockchain", "zoneSdk", "circuits"):
            with self.subTest(sdk=sdk):
                catalog = self.catalog()
                official = catalog[sdk]["repo"]
                catalog[sdk]["repo"] = official.replace("logos-blockchain/", "fork/")
                self.assertIn(f"{sdk}.repo must be {official}", build_artifacts.catalog_shape_errors(catalog))

    def test_lock_rejects_mixed_transitive_sources(self) -> None:
        catalog = build_artifacts.load_catalog()
        lockfile = (build_artifacts.ROOT / "Cargo.lock").read_text()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for sdk in ("lez", "blockchain", "zoneSdk", "circuits"):
                repo = catalog[sdk]["repo"]
                for unexpected in (repo.replace("logos-blockchain/", "fork/"), repo):
                    with self.subTest(sdk=sdk, repo=unexpected):
                        source = f"git+https://github.com/{unexpected}.git?rev=other#other"
                        (root / "Cargo.lock").write_text(
                            lockfile + f'\n[[package]]\nname = "transitive"\nsource = "{source}"\n'
                        )
                        self.assertIn(
                            f"Cargo.lock contains an unexpected {sdk} source: {source}",
                            build_artifacts.BuildArtifacts(root).cargo_lock_errors(catalog),
                        )

    def test_lock_requires_both_workspace_releases_and_separate_testnet_release(self) -> None:
        checker = build_artifacts.BuildArtifacts(build_artifacts.ROOT)
        self.assertEqual(checker.validate(), [])
        for bundle in ("circuits", "lezCircuits", "testnetV02Circuits"):
            with self.subTest(bundle=bundle):
                altered = build_artifacts.load_catalog()
                altered[bundle]["release"] = "v99.0.0"
                with mock.patch.object(build_artifacts, "load_catalog", return_value=altered):
                    errors = checker.validate()
                lock = "crates/testnet-v02-helper/Cargo.lock" if bundle == "testnetV02Circuits" else "Cargo.lock"
                self.assertTrue(any(error.startswith(f"{lock} circuits") for error in errors))

    def test_nix_circuit_fetch_requires_source_hash(self) -> None:
        source_hash = """
            mkCircuitsArtifact = pkgs:
              pkgs.fetchzip {
                hash = target.sourceHash;
              };
            mkCircuitBuildContext = pkgs: {};
        """
        archive_hash = source_hash.replace("target.sourceHash", "target.archiveHash")

        self.assertEqual(build_artifacts.circuit_nix_hash_errors(source_hash), [])
        self.assertEqual(
            build_artifacts.circuit_nix_hash_errors(archive_hash),
            ["flake.nix circuit fetchzip must use target.sourceHash"],
        )


if __name__ == "__main__":
    unittest.main()
