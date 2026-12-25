from __future__ import annotations

import json
import os
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path
from typing import Any
from urllib.parse import quote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
CATALOG_PATH = Path("build-artifacts.json")
SDK_REPOS = {
    "lez": "logos-blockchain/logos-execution-zone",
    "blockchain": "logos-blockchain/logos-blockchain",
    "zoneSdk": "logos-blockchain/logos-zone-sdk",
    "circuits": "logos-blockchain/logos-blockchain-circuits",
}
CIRCUIT_BUNDLES = ("circuits", "lezCircuits", "testnetV02Circuits")
LEZ_DEPENDENCIES = (
    "common",
    "indexer_service_protocol",
    "lee",
    "lee_core",
    "program_loader_core",
    "sequencer_service_rpc",
    "wallet",
)


def load_catalog(root: Path = ROOT) -> dict[str, Any]:
    with (root / CATALOG_PATH).open("r", encoding="utf-8") as handle:
        return json.load(handle)


def circuit_cache_root() -> Path:
    # Mirrors dirs::cache_dir() used by the upstream prebuilt feature.
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Caches"
    return Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache").resolve()


def circuits_repo(catalog: dict[str, Any] | None = None) -> str:
    return str((catalog or load_catalog())["circuits"]["repo"])


def circuit_target_by_platform(
    catalog: dict[str, Any], os_name: str, arch: str, bundle: str = "circuits"
) -> dict[str, str]:
    for target in catalog[bundle]["targets"].values():
        if target.get("os") == os_name and target.get("arch") == arch:
            return {
                "os": str(target["os"]),
                "arch": str(target["arch"]),
                "archiveHash": str(target["archiveHash"]),
                "sourceHash": str(target["sourceHash"]),
            }
    raise RuntimeError(f"no circuits artifact for {os_name}-{arch}")


def circuit_artifact_name(release: str, target: dict[str, str]) -> str:
    return f"logos-blockchain-circuits-{release}-{target['os']}-{target['arch']}.tar.gz"


def circuit_artifact_url(catalog: dict[str, Any], release: str, target: dict[str, str]) -> str:
    artifact = circuit_artifact_name(release, target)
    return f"https://github.com/{circuits_repo(catalog)}/releases/download/{quote(release)}/{quote(artifact)}"


def git_source(sdk: str, ref: str, revision: str) -> str:
    return f"git+https://github.com/{SDK_REPOS[sdk]}.git?{ref}#{revision}"


def circuit_source(catalog: dict[str, Any], bundle: str) -> str:
    pin = catalog[bundle]
    ref = f"rev={pin['revision']}" if bundle == "circuits" else f"tag={pin['release']}"
    return git_source("circuits", ref, pin["revision"])


def circuit_lock_errors(
    packages: list[dict[str, Any]], catalog: dict[str, Any], bundles: tuple[str, ...], lock: str
) -> list[str]:
    expected = {
        (catalog[key]["release"].removeprefix("v"), circuit_source(catalog, key))
        for key in bundles
    }
    actual = {
        (package.get("version"), package.get("source"))
        for package in packages
        if package["name"] == "logos-blockchain-circuits-build"
    }
    if actual != expected:
        return [f"{lock} circuits versions or sources drifted from build artifact catalog"]
    return []


@dataclass(frozen=True)
class BuildArtifacts:
    root: Path

    def validate(self) -> list[str]:
        errors: list[str] = []
        try:
            catalog = load_catalog(self.root)
        except OSError as err:
            return [f"{CATALOG_PATH}: failed to read catalog: {err}"]
        except json.JSONDecodeError as err:
            return [f"{CATALOG_PATH}: invalid JSON: {err}"]

        errors.extend(catalog_shape_errors(catalog))
        if errors:
            return errors
        errors.extend(self.cargo_manifest_errors(catalog))
        errors.extend(self.cargo_lock_errors(catalog))
        helper = Path("crates/testnet-v02-helper/Cargo.lock")
        errors.extend(circuit_lock_errors(self.load_toml(helper)["package"], catalog, ("testnetV02Circuits",), str(helper)))
        errors.extend(self.nix_errors())
        errors.extend(self.ci_errors(catalog))
        return errors

    def cargo_manifest_errors(self, catalog: dict[str, Any]) -> list[str]:
        errors: list[str] = []
        cargo = self.load_toml(Path("Cargo.toml"))
        deps = cargo.get("dependencies", {})
        lez = catalog.get("lez", {})
        revision = lez.get("cargoRev")
        repo = f"https://github.com/{lez.get('repo')}.git"
        for dep_name in LEZ_DEPENDENCIES:
            dep = deps.get(dep_name)
            if not isinstance(dep, dict):
                errors.append(f"Cargo.toml dependency `{dep_name}` must be a table")
                continue
            if dep.get("git") != repo:
                errors.append(f"Cargo.toml dependency `{dep_name}` git URL drifted from catalog")
            if dep.get("rev") != revision:
                errors.append(f"Cargo.toml dependency `{dep_name}` rev drifted from catalog")

        blockchain = catalog.get("blockchain", {})
        blockchain_dep = deps.get("lb-core")
        blockchain_repo = f"https://github.com/{blockchain.get('repo')}.git"
        if not isinstance(blockchain_dep, dict):
            errors.append("Cargo.toml dependency `lb-core` must be a table")
        else:
            if blockchain_dep.get("package") != "logos-blockchain-core":
                errors.append("Cargo.toml dependency `lb-core` must use logos-blockchain-core")
            if blockchain_dep.get("git") != blockchain_repo:
                errors.append("Cargo.toml dependency `lb-core` git URL drifted from catalog")
            if blockchain_dep.get("rev") != blockchain.get("cargoRev"):
                errors.append("Cargo.toml dependency `lb-core` rev drifted from catalog")

        standalone = self.load_toml(Path("crates/standalone-gui/Cargo.toml"))
        rapidsnark = standalone.get("dependencies", {}).get("rust-rapidsnark")
        if not isinstance(rapidsnark, dict):
            errors.append("crates/standalone-gui/Cargo.toml rust-rapidsnark dependency must be a table")
        elif rapidsnark.get("rev") != catalog.get("rapidsnark", {}).get("cargoRev"):
            errors.append("crates/standalone-gui/Cargo.toml rust-rapidsnark rev drifted from catalog")
        return errors

    def cargo_lock_errors(self, catalog: dict[str, Any]) -> list[str]:
        packages = self.load_toml(Path("Cargo.lock"))["package"]
        sources = {package["source"] for package in packages if "source" in package}
        errors: list[str] = []
        # LEZ's zone SDK pins its own Blockchain release alongside the direct one.
        zone = catalog["zoneSdk"]
        allowed = {
            sdk: {git_source(sdk, f"rev={catalog[sdk]['cargoRev']}", catalog[sdk]["revision"])}
            for sdk in ("lez", "blockchain")
        }
        allowed["zoneSdk"] = {git_source("zoneSdk", f"tag={zone['tag']}", zone["revision"])}
        allowed["blockchain"].add(git_source("blockchain", f"tag={zone['blockchainTag']}", zone["blockchainRevision"]))
        crates = {
            "lez": LEZ_DEPENDENCIES,
            "blockchain": ("logos-blockchain-core",),
            "zoneSdk": ("logos-blockchain-zone-sdk",),
        }
        for sdk, names in crates.items():
            for name in names:
                resolved = {package.get("source") for package in packages if package["name"] == name}
                if resolved != allowed[sdk]:
                    errors.append(f"Cargo.lock package `{name}` must come from {sorted(allowed[sdk])}")
        allowed["circuits"] = {circuit_source(catalog, key) for key in ("circuits", "lezCircuits")}
        for sdk, repo in SDK_REPOS.items():
            repo_name = repo.rsplit("/", 1)[1]
            for source in sorted(sources):
                source_repo = urlsplit(source).path.rsplit("/", 1)[-1].removesuffix(".git")
                if source.startswith("git+") and source_repo == repo_name and source not in allowed[sdk]:
                    errors.append(f"Cargo.lock contains an unexpected {sdk} source: {source}")

        rapidsnark_rev = str(catalog.get("rapidsnark", {}).get("cargoRev", ""))
        rapidsnark_source = (
            "git+https://github.com/logos-blockchain/logos-blockchain-rust-rapidsnark.git"
            f"?rev={rapidsnark_rev}#{rapidsnark_rev}"
        )
        if rapidsnark_source not in sources:
            errors.append("Cargo.lock rust-rapidsnark source drifted from build artifact catalog")

        errors.extend(circuit_lock_errors(packages, catalog, ("circuits", "lezCircuits"), "Cargo.lock"))
        return errors

    def ci_errors(self, catalog: dict[str, Any]) -> list[str]:
        ci_text = self.path(Path(".github/workflows/ci.yml")).read_text(encoding="utf-8")
        if any(f"setup-circuits.py {catalog[key]['release']}" in ci_text for key in CIRCUIT_BUNDLES):
            return ["CI must use the build pipeline script instead of hardcoded circuits release"]
        return []

    def nix_errors(self) -> list[str]:
        flake_text = self.path(Path("flake.nix")).read_text(encoding="utf-8")
        return circuit_nix_hash_errors(flake_text)

    def load_toml(self, relative: Path) -> dict[str, Any]:
        with self.path(relative).open("rb") as handle:
            return tomllib.load(handle)

    def path(self, relative: Path) -> Path:
        return self.root / relative


def catalog_shape_errors(catalog: dict[str, Any]) -> list[str]:
    errors: list[str] = []
    for key in CIRCUIT_BUNDLES:
        bundle = catalog.get(key)
        if not isinstance(bundle, dict):
            errors.append(f"build-artifacts.json must contain a {key} object")
            continue
        if not str(bundle.get("release", "")).startswith("v"):
            errors.append(f"{key}.release must include the leading v")
        if not bundle.get("revision"):
            errors.append(f"{key}.revision is required")
        errors.extend(
            target_errors(
                f"{key}.targets",
                bundle.get("targets"),
                ("os", "arch", "archiveHash", "sourceHash"),
            )
        )

    rapidsnark = catalog.get("rapidsnark")
    if not isinstance(rapidsnark, dict):
        errors.append("build-artifacts.json must contain a rapidsnark object")
    else:
        if not rapidsnark.get("version"):
            errors.append("rapidsnark.version is required")
        if not rapidsnark.get("cargoRev"):
            errors.append("rapidsnark.cargoRev is required")
        errors.extend(target_errors("rapidsnark.targets", rapidsnark.get("targets"), ("url", "hash")))

    for sdk, repo in SDK_REPOS.items():
        pin = catalog.get(sdk)
        if isinstance(pin, dict) and pin.get("repo") != repo:
            errors.append(f"{sdk}.repo must be {repo}")

    zone = catalog.get("zoneSdk")
    if not isinstance(zone, dict):
        errors.append("build-artifacts.json must contain a zoneSdk object")
    else:
        for key in ("tag", "revision", "blockchainTag", "blockchainRevision"):
            if not zone.get(key):
                errors.append(f"zoneSdk.{key} is required")

    lez = catalog.get("lez")
    if not isinstance(lez, dict):
        errors.append("build-artifacts.json must contain a lez object")
    else:
        for key in ("repo", "cargoRev", "revision", "sourceHash"):
            if not lez.get(key):
                errors.append(f"lez.{key} is required")

    blockchain = catalog.get("blockchain")
    if not isinstance(blockchain, dict):
        errors.append("build-artifacts.json must contain a blockchain object")
    else:
        for key in ("repo", "cargoRev", "revision"):
            if not blockchain.get(key):
                errors.append(f"blockchain.{key} is required")
    return errors


def circuit_nix_hash_errors(flake_text: str) -> list[str]:
    start = flake_text.find("mkCircuitsArtifact = pkgs:")
    end = flake_text.find("mkCircuitBuildContext", start)
    if start < 0 or end < 0:
        return ["flake.nix must define the circuit artifact fetchzip"]
    artifact_block = flake_text[start:end]
    if "hash = target.sourceHash;" not in artifact_block:
        return ["flake.nix circuit fetchzip must use target.sourceHash"]
    return []


def target_errors(label: str, targets: object, required_keys: tuple[str, ...]) -> list[str]:
    if not isinstance(targets, dict) or not targets:
        return [f"{label} must be a non-empty object"]

    errors: list[str] = []
    for system, target in targets.items():
        if not isinstance(target, dict):
            errors.append(f"{label}.{system} must be an object")
            continue
        for key in required_keys:
            if not target.get(key):
                errors.append(f"{label}.{system}.{key} is required")
    return errors
