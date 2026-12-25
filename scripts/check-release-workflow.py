#!/usr/bin/env python3
"""Check source-owned LGX and standalone release workflow contracts."""

from __future__ import annotations

import json
import re
import subprocess
import sys
from collections.abc import Iterator
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = {
    "complete": ROOT / ".github" / "workflows" / "release.yml",
    "core": ROOT / ".github" / "workflows" / "release-core.yml",
    "ui": ROOT / ".github" / "workflows" / "release-ui.yml",
    "standalone": ROOT / ".github" / "workflows" / "release-standalone.yml",
    "cli": ROOT / ".github" / "workflows" / "release-cli.yml",
}
RELEASE_ACTION_SHA = "99b1c62a16172e0570b512762fb8138a6472b15c"
ACTION_SHA = re.compile(r"^[0-9a-f]{40}$")
CORE_MODULE_INPUTS = {
    "blockchain_module": (
        "logos-blockchain/logos-blockchain-module",
        "58dbef1bf4d959d91d2ae4ded5f36bbf11360f50",
    ),
    "storage_module": (
        "logos-co/logos-storage-module",
        "ecea43aed02afd33c30b13779d22c5e3d18b3936",
    ),
    "delivery_module": (
        "logos-co/logos-delivery-module",
        "c35b100c7837d4ba4b4b324097fd28bbe70ac2ca",
    ),
    "lez_core": (
        "logos-blockchain/logos-execution-zone-module",
        "8f165ae2b9831b1737f938b5e74d373653bc10b9",
    ),
    "lez_indexer_module": (
        "logos-blockchain/lez-indexer-module",
        "55cf6c7f50fbb17c873f3e8822a0039a8b8f749c",
    ),
}
MODULE_TOOLCHAIN_INPUTS = {
    "logos-module-builder": (
        "logos-co/logos-module-builder",
        "c1572d8fab858151e2547c752a856dc96215c290",
    ),
    "logos-protocol": (
        "logos-co/logos-protocol",
        "9d59f5de526624b120d42f4c422a3d83c0b9d64f",
    ),
}
BUNDLER_INPUTS = {
    "nix-bundle-dir": (
        "logos-co/nix-bundle-dir",
        "4f72d7a64dd83979d771c17161f23ebc9dbedb40",
    ),
    "nix-bundle-appimage": (
        "logos-co/nix-bundle-appimage",
        "8fcc56b5afcc313ca917cf3487be082ae2f0184c",
    ),
    "nix-bundle-macos-app": (
        "logos-co/nix-bundle-macos-app",
        "d6b0cc518e599ab7a52258bf3e1f8123c8a01d31",
    ),
}

PINNED_INPUTS = {**CORE_MODULE_INPUTS, **MODULE_TOOLCHAIN_INPUTS, **BUNDLER_INPUTS}
INPUT_FOLLOWS = {
    **{(name, "logos-module-builder"): "logos-module-builder" for name in CORE_MODULE_INPUTS},
    ("lez_core", "blockchain_module"): "blockchain_module",
    ("logos-module-builder", "logos-protocol"): "logos-protocol",
    ("logos-protocol", "logos-nix"): "logos-module-builder/logos-nix",
    ("logos-protocol", "nixpkgs"): "logos-module-builder/nixpkgs",
    **{(name, "nixpkgs"): "nixpkgs" for name in BUNDLER_INPUTS},
    ("nix-bundle-appimage", "nix-bundle-dir"): "nix-bundle-dir",
    ("nix-bundle-macos-app", "nix-bundle-dir"): "nix-bundle-dir",
}


def read(path: Path, errors: list[str]) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except OSError as error:
        errors.append(f"failed to read {path.relative_to(ROOT)}: {error}")
        return ""


def require(text: str, needles: tuple[str, ...], label: str, errors: list[str]) -> None:
    for needle in needles:
        if needle not in text:
            errors.append(f"{label} is missing `{needle}`")


# Match both mapping-form and list-item-form `uses:` keys.
USES_LINE = re.compile(r"^\s*-?\s*uses:\s*(.+?)\s*(?:#.*)?$")


def iter_action_definition_files(root: Path = ROOT) -> list[Path]:
    paths: list[Path] = []
    workflows = root / ".github" / "workflows"
    actions = root / ".github" / "actions"
    if workflows.is_dir():
        paths.extend(sorted(workflows.glob("*.yml")))
        paths.extend(sorted(workflows.glob("*.yaml")))
    if actions.is_dir():
        paths.extend(sorted(actions.glob("**/action.yml")))
        paths.extend(sorted(actions.glob("**/action.yaml")))
    return paths


def check_pinned_actions(text: str, label: str, errors: list[str]) -> None:
    for line in text.splitlines():
        match = USES_LINE.match(line)
        if match is None:
            continue
        reference = match.group(1).strip().strip("\"'")
        if not reference:
            continue
        if reference.startswith("./") or reference.startswith(".\\"):
            # Local reusable workflows and composite actions are repository-relative.
            continue
        if reference.startswith("docker://"):
            if "@sha256:" not in reference:
                errors.append(
                    f"{label} uses mutable Docker action reference `{reference}`"
                )
            continue
        if "@" not in reference:
            errors.append(f"{label} uses unpinned action reference `{reference}`")
            continue
        pin = reference.rsplit("@", 1)[1]
        if not ACTION_SHA.fullmatch(pin):
            errors.append(f"{label} uses mutable action reference `{pin}`")


FLAKE_TOKEN = re.compile(
    r'\s+|\#[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"|[A-Za-z_][A-Za-z0-9_\'-]*|.',
    re.DOTALL,
)
FLAKE_ATTRIBUTE = re.compile(r"[A-Za-z_][A-Za-z0-9_'-]*")


def flake_tokens(text: str) -> Iterator[str]:
    for match in FLAKE_TOKEN.finditer(text):
        token = match.group()
        if token.isspace() or token.startswith(("#", "/*")):
            continue
        # Inputs must be literal. Do not tokenize interpolation contents as
        # declarations, even when an expression contains nested quotes.
        if token.startswith('"') and (len(token) == 1 or "${" in token):
            raise ValueError("nonliteral or unterminated input string")
        yield token


def flake_attribute(token: str) -> str:
    if token.startswith('"') and token.endswith('"') and "\\" not in token:
        token = token[1:-1]
    if not FLAKE_ATTRIBUTE.fullmatch(token):
        raise ValueError("unsupported input attribute")
    return token


def flake_binding(
    tokens: Iterator[str], first: str
) -> tuple[tuple[str, ...], dict[tuple[str, ...], str]]:
    path = [flake_attribute(first)]
    token = next(tokens)
    while token == ".":
        path.append(flake_attribute(next(tokens)))
        token = next(tokens)
    if token != "=":
        raise ValueError("expected input assignment")
    token = next(tokens)
    if token == "{":
        values = flake_bindings(tokens)
    elif token.startswith('"') or token in ("true", "false"):
        values = {(): token}
    else:
        raise ValueError("unsupported input expression")
    if next(tokens) != ";":
        raise ValueError("expected literal input terminator")
    return tuple(path), values


def flake_bindings(tokens: Iterator[str]) -> dict[tuple[str, ...], str]:
    bindings: dict[tuple[str, ...], str] = {}
    while (token := next(tokens)) != "}":
        path, values = flake_binding(tokens, token)
        for suffix, value in values.items():
            key = path + suffix
            if any(key[:len(old)] == old or old[:len(key)] == key for old in bindings):
                raise ValueError("duplicate or conflicting input declaration")
            bindings[key] = value
    return bindings


def flake_inputs(text: str) -> dict[tuple[str, ...], str]:
    """Read the literal root inputs and leave arbitrary output code to Nix."""
    try:
        tokens = flake_tokens(text)
        if next(tokens) != "{":
            return {}
        while (token := next(tokens)) != "}":
            path, values = flake_binding(tokens, token)
            if path == ("inputs",):
                return values
    except (StopIteration, ValueError, RecursionError):
        return {}
    return {}


def flake_input(inputs: dict[tuple[str, ...], str], name: str) -> tuple[str, str] | None:
    url = inputs.get((name, "url"), "")
    match = re.fullmatch(r'"github:([^"?\\]+)\?rev=([0-9a-f]{40})"', url)
    return (match.group(1), match.group(2)) if match else None


def check_declared_flake_inputs(flake: str, errors: list[str]) -> None:
    inputs = flake_inputs(flake)
    for name, (repository, revision) in PINNED_INPUTS.items():
        if inputs.get((name, "flake"), "true") != "true":
            errors.append(f"flake input {name} must be a flake")
        actual = flake_input(inputs, name)
        if actual != (repository, revision):
            errors.append(
                f"flake input {name} must be github:{repository}?rev={revision}; found {actual}"
            )
    for (name, dependency), target in INPUT_FOLLOWS.items():
        actual = inputs.get((name, "inputs", dependency, "follows"))
        if actual != f'"{target}"':
            errors.append(f"flake input {name}.{dependency} must follow {target}; found {actual}")


def check_locked_flake_inputs(lock_text: str, errors: list[str]) -> None:
    try:
        lock = json.loads(lock_text)
        nodes = lock["nodes"]
        root_inputs = nodes[lock["root"]]["inputs"]
        for name, (repository, revision) in PINNED_INPUTS.items():
            node_name = root_inputs.get(name)
            node = nodes.get(node_name, {}) if isinstance(node_name, str) else {}
            owner, repo = repository.split("/", maxsplit=1)
            if node.get("flake", True) is not True:
                errors.append(f"flake lock {name} must be a flake")
            expected = ("github", owner, repo, revision)
            for field in ("original", "locked"):
                source = node.get(field, {})
                actual = tuple(source.get(key) for key in ("type", "owner", "repo", "rev"))
                if source.get("host", "github.com") != "github.com":
                    errors.append(f"flake lock {name}.{field} must use github.com")
                if actual != expected:
                    errors.append(
                        f"flake lock {name}.{field} must identify "
                        f"github:{repository}/{revision}; found {actual}"
                    )
        for (name, dependency), target in INPUT_FOLLOWS.items():
            node_name = root_inputs.get(name)
            node = nodes.get(node_name, {}) if isinstance(node_name, str) else {}
            actual = node.get("inputs", {}).get(dependency)
            if actual != target.split("/"):
                errors.append(
                    f"flake lock {name}.{dependency} must follow {target}; found {actual}"
                )
    except (AttributeError, KeyError, json.JSONDecodeError, TypeError) as error:
        errors.append(f"failed to read root flake lock inputs: {error}")


def run_check(command: list[str], label: str, errors: list[str]) -> None:
    result = subprocess.run(command, cwd=ROOT, check=False, capture_output=True, text=True)
    if result.returncode != 0:
        detail = result.stderr.strip() or result.stdout.strip()
        errors.append(f"{label} failed: {detail}")


def main() -> int:
    errors: list[str] = []
    texts = {name: read(path, errors) for name, path in WORKFLOWS.items()}
    complete = texts["complete"]
    core = texts["core"]
    ui = texts["ui"]
    standalone = texts["standalone"]
    cli = texts["cli"]
    release_action = (
        "3esmit/logos-modules-release-action/.github/workflows/release.yml"
        f"@{RELEASE_ACTION_SHA}"
    )

    common_lgx = (
        "workflow_dispatch:",
        "workflow_call:",
        release_action,
        "variants: linux-amd64,darwin-arm64",
        "require_all_variants: true",
        "dispatch_rebuild_index: false",
        "prerelease: true",
        "signing_mode: none",
    )
    require(core, common_lgx, "core release workflow", errors)
    require(
        core,
        (
            "metadata_path: core/metadata.json",
            "build_attr: core-lgx-portable",
            "install_macos_metal_toolchain: true",
        ),
        "core release workflow",
        errors,
    )
    require(ui, common_lgx, "UI release workflow", errors)
    require(
        ui,
        (
            "metadata_path: metadata.json",
            "build_attr: lgx-portable",
            "install_macos_metal_toolchain: false",
        ),
        "UI release workflow",
        errors,
    )
    require(
        standalone,
        (
            "workflow_dispatch:",
            "workflow_call:",
            ".#standalone-appimage",
            ".#standalone-macos-app",
            "Select and verify macOS Metal Toolchain",
            "for candidate in /Applications/Xcode.app/Contents/Developer /Applications/Xcode_*.app/Contents/Developer; do",
            'test -x "$candidate/usr/bin/xcodebuild" || continue',
            'if ! sudo xcode-select --switch "$candidate"; then',
            'xcode_developer="$candidate"',
            'if [ -z "$xcode_developer" ]; then',
            'test "$(xcode-select --print-path)" = "$xcode_developer"',
            'toolchain_help="$(env -u DEVELOPER_DIR -u SDKROOT xcodebuild -help 2>&1)"',
            'case "$toolchain_help" in',
            "*-downloadComponent*)",
            "env -u DEVELOPER_DIR -u SDKROOT xcodebuild -downloadComponent MetalToolchain",
            'metal_path="$(env -u DEVELOPER_DIR -u SDKROOT xcrun_nocache=1 /usr/bin/xcrun --sdk macosx --find metal)"',
            'metallib_path="$(env -u DEVELOPER_DIR -u SDKROOT xcrun_nocache=1 /usr/bin/xcrun --sdk macosx --find metallib)"',
            'case "$tool_path" in',
            '/*) test -x "$tool_path" ;;',
            "printf 'LOGOS_INSPECTOR_METAL=%s\\n' \"$metal_path\" >> \"$GITHUB_ENV\"",
            "printf 'LOGOS_INSPECTOR_METALLIB=%s\\n' \"$metallib_path\" >> \"$GITHUB_ENV\"",
            "nix build --impure --option sandbox false",
            "unshare --mount",
            "mount -t tmpfs tmpfs /nix/store",
            "Install Linux host graphics runtime for smoke",
            (
                "apt-get install --yes --no-install-recommends "
                "libegl1 libglx0 libopengl0 libvulkan1"
            ),
            "for library in libEGL.so.1 libGLX.so.0 libOpenGL.so.0 "
            "libGLdispatch.so.0 libvulkan.so.1",
            'ldd "$native"',
            "standalone-linux-dynamic-dependencies.txt",
            "grep -F 'not found'",
            "Ubuntu packages: \\`libvulkan1 libegl1 libglx0 libopengl0\\`",
            "verify-tree",
            "audit-binary-refs",
            "standalone_release.py verify",
            "draft: true",
            "prerelease: true",
            "gh release download",
            "gh release edit",
            "--draft=false",
        ),
        "standalone release workflow",
        errors,
    )
    if "xcodebuild -importComponent MetalToolchain" in standalone:
        errors.append(
            "standalone release workflow must not import a Metal component on Xcode 26"
        )
    require(
        cli,
        (
            "workflow_dispatch:",
            "workflow_call:",
            "cli-v$VERSION",
            "DeterminateSystems/nix-installer-action@ef8a148080ab6020fd15196c2084a2eea5ff2d25",
            ".#cli-bundle",
            "--bundle-root result-cli",
            "test \"$(uname -m)\" = arm64",
            "scripts/cli_release.py package",
            "scripts/cli_release.py smoke-archive",
            "scripts/cli_release.py verify",
            "Smoke extracted Linux CLI bundle without the Nix store",
            "unshare --mount",
            "mount -t tmpfs tmpfs /nix/store",
            "--write-checksums",
            "draft: true",
            "prerelease: true",
            "gh release download",
            "gh release edit",
            "target_commitish: ${{ github.sha }}",
        ),
        "CLI release workflow",
        errors,
    )
    for forbidden in (
        "Install Qt",
        "qt6",
        "qml",
        "standalone",
        "musl",
    ):
        if forbidden.lower() in cli.lower():
            errors.append(
                f"CLI release workflow must not install or package desktop dependency `{forbidden}`"
            )
    require(
        complete,
        (
            "workflow_dispatch:",
            "uses: ./.github/workflows/release-core.yml",
            "uses: ./.github/workflows/release-ui.yml",
            "uses: ./.github/workflows/release-standalone.yml",
            "confirm: true",
            "logos_inspector-v",
            "logos_inspector_ui-v",
            "standalone-v",
            "publish-aggregate:",
            "gh release upload",
            "logos_inspector_ui-sidecar.json",
            "Verify canonical Inspector tag contains every artifact class",
            "standalone_release.py verify",
            'test -f "published/core/logos_inspector-$VERSION.lgx"',
            'test -f "published/ui/logos_inspector_ui-$VERSION.lgx"',
        ),
        "complete release workflow",
        errors,
    )
    if "release-cli.yml" in complete:
        errors.append("complete release workflow must not include the independent CLI stream")
    linux_build = standalone.find("- name: Build AppImage")
    linux_graphics = standalone.find(
        "- name: Install Linux host graphics runtime for smoke"
    )
    linux_smoke = standalone.find(
        "- name: Smoke extracted AppImage without the Nix store"
    )
    if not 0 <= linux_build < linux_graphics < linux_smoke:
        errors.append(
            "standalone release workflow must install the host graphics runtime "
            "after building and before smoking the Linux AppImage"
        )
    linux_extract = standalone.find("--appimage-extract", linux_smoke)
    linux_ldd = standalone.find('ldd "$native"', linux_smoke)
    linux_verify = standalone.find(
        "standalone_release.py verify-tree",
        linux_smoke,
    )
    linux_unshare = standalone.find("unshare --mount", linux_smoke)
    if not 0 <= linux_extract < linux_ldd < linux_verify < linux_unshare:
        errors.append(
            "standalone release workflow must extract, audit dynamic "
            "dependencies, verify the tree, then smoke with the Nix store hidden"
        )
    macos_metal = standalone.find("- name: Select and verify macOS Metal Toolchain")
    macos_candidates = standalone.find(
        "for candidate in /Applications/Xcode.app/Contents/Developer "
        "/Applications/Xcode_*.app/Contents/Developer; do",
        macos_metal,
    )
    macos_help = standalone.find("toolchain_help=", macos_metal)
    macos_selected = standalone.find('xcode_developer="$candidate"', macos_help)
    macos_download = standalone.find(
        "env -u DEVELOPER_DIR -u SDKROOT xcodebuild -downloadComponent MetalToolchain",
        macos_metal,
    )
    macos_metal_binary = standalone.find(
        'metal_path="$(env -u DEVELOPER_DIR -u SDKROOT xcrun_nocache=1 /usr/bin/xcrun --sdk macosx --find metal)"',
        macos_download,
    )
    macos_metallib_binary = standalone.find(
        'metallib_path="$(env -u DEVELOPER_DIR -u SDKROOT xcrun_nocache=1 /usr/bin/xcrun --sdk macosx --find metallib)"',
        macos_metal,
    )
    macos_path_validation = standalone.find('case "$tool_path" in', macos_metallib_binary)
    macos_metal_env = standalone.find(
        "printf 'LOGOS_INSPECTOR_METAL=%s\\n' \"$metal_path\" >> \"$GITHUB_ENV\"",
        macos_path_validation,
    )
    macos_metallib_env = standalone.find(
        "printf 'LOGOS_INSPECTOR_METALLIB=%s\\n' \"$metallib_path\" >> \"$GITHUB_ENV\"",
        macos_metal_env,
    )
    macos_build = standalone.find("- name: Build and archive app")
    macos_impure_build = standalone.find(
        "nix build --impure --option sandbox false",
        macos_build,
    )
    if not (
        0
        <= macos_metal
        < macos_candidates
        < macos_help
        < macos_selected
        < macos_download
        < macos_metal_binary
        < macos_metallib_binary
        < macos_path_validation
        < macos_metal_env
        < macos_metallib_env
        < macos_build
        < macos_impure_build
    ):
        errors.append(
            "standalone release workflow must select a Metal-capable Xcode, "
            "resolve verified host Metal tools, and pass their paths through "
            "an impure Nix evaluation"
        )
    if '--option build-users-group' in standalone:
        errors.append(
            "standalone release workflow must retain Nix's default build-user isolation"
        )
    for forbidden in (
        "nix config show --json",
        "dscl . -list /Users PrimaryGroupID",
        "ensure_identity_metal() {",
        "sudo -u \"$identity\"",
        "/usr/bin/xcodebuild -downloadComponent MetalToolchain",
    ):
        if forbidden in standalone:
            errors.append(
                "standalone release workflow must not provision Metal for a Nix build identity"
            )
    if "xcodebuild -help " + chr(92) in standalone:
        errors.append(
            "standalone release workflow must not pipe xcodebuild help into grep under pipefail"
        )
    if 'toolchain_help="$(env -u DEVELOPER_DIR -u SDKROOT xcodebuild -help)"' in standalone:
        errors.append(
            "standalone release workflow must capture xcodebuild help from standard error"
        )
    for name, text in texts.items():
        label = f"{name} release workflow"
        for forbidden in (
            "catalog_e2e_evidence_url",
            "dispatch_rebuild_index: true",
            "logos-3esmit-release",
        ):
            if forbidden in text:
                errors.append(f"{label} retains catalog-coupled input `{forbidden}`")
        if "\npush:" in text:
            errors.append(f"{label} must remain manual during alpha")
    for path in iter_action_definition_files(ROOT):
        relative = path.relative_to(ROOT)
        check_pinned_actions(
            read(path, errors),
            str(relative),
            errors,
        )

    if (ROOT / ".github" / "workflows" / "release-alpha.yml").exists():
        errors.append("obsolete combined alpha release workflow still exists")
    if (ROOT / "scripts" / "release_artifacts.py").exists():
        errors.append("obsolete combined release artifact tool still exists")

    flake = read(ROOT / "flake.nix", errors)
    check_declared_flake_inputs(flake, errors)
    check_locked_flake_inputs(read(ROOT / "flake.lock", errors), errors)
    require(
        flake,
        (
            "standalone-bundle-dir = standaloneBundles.${system};",
            "standalone-appimage = standaloneAppImages.${system};",
            "standalone-macos-app = standaloneMacApps.${system};",
            "nix-bundle-dir.bundlers.${system}.qtApp standalone",
            "mkStandalonePortablePackage",
            'unwrapped="${binary}/bin/.logos-inspector-standalone-gui-wrapped"',
            'extraDirs = [ "libexec" "share" ];',
            'for framework in "$qtDir"/lib/*.framework; do',
            'module="$(basename "$framework" .framework)"',
            'ln -sfn "$framework/Headers" "$qtBuildRoot/include/$module"',
        ),
        "flake standalone package",
        errors,
    )
    require(
        flake,
        (
            "mkCliBinary",
            '"--no-default-features"',
            '"cli,local-wallet-runtime"',
            "mkCliPackage",
            "unset PYTHONPATH PYTHONSTARTUP PYTHONUSERBASE",
            'export PYTHONHOME="$root/python"',
            "export PYTHONNOUSERSITE=1",
            "extraDirs = [ \"python\" ];",
            "nix-bundle-dir.lib.${system}.mkBundle",
            "cli-bundle = cliBundles.${system};",
        ),
        "flake CLI package",
        errors,
    )
    require(
        flake,
        ('artifactsLink="$NIX_BUILD_TOP/cargo-vendor-dir/artifacts"',),
        "flake program artifact linker",
        errors,
    )
    if "/build/cargo-vendor-dir" in flake:
        errors.append("flake program artifact linker assumes `/build` is the build root")
    metal_wrapper = flake.find("metalXcrun =")
    release_metal_env = flake.find(
        'builtins.getEnv "LOGOS_MODULES_RELEASE_METAL"', metal_wrapper
    )
    release_metallib_env = flake.find(
        'builtins.getEnv "LOGOS_MODULES_RELEASE_METALLIB"', release_metal_env
    )
    release_pair = flake.find(
        'useReleaseTools = releaseMetal != "" && releaseMetallib != "";',
        release_metallib_env,
    )
    inspector_metal_env = flake.find(
        'builtins.getEnv "LOGOS_INSPECTOR_METAL"', release_pair
    )
    inspector_metallib_env = flake.find(
        'builtins.getEnv "LOGOS_INSPECTOR_METALLIB"', inspector_metal_env
    )
    metal_direct = flake.find(
        'exec ${lib.escapeShellArg (requireHostTool hostMetalName hostMetal)}',
        inspector_metallib_env,
    )
    metallib_direct = flake.find(
        'exec ${lib.escapeShellArg (requireHostTool hostMetallibName hostMetallib)}',
        metal_direct,
    )
    metal_fallback = flake.find("exec /usr/bin/xcrun", metallib_direct)
    if not (
        0
        <= metal_wrapper
        < release_metal_env
        < release_metallib_env
        < release_pair
        < inspector_metal_env
        < inspector_metallib_env
        < metal_direct
        < metallib_direct
        < metal_fallback
    ):
        errors.append(
            "Darwin Metal xcrun wrapper must prefer the reusable release "
            "tool contract, retain standalone inputs, and fall back only "
            "after verified host tool paths"
        )
    try:
        ui_metadata = json.loads((ROOT / "metadata.json").read_text(encoding="utf-8"))
        core_metadata = json.loads(
            (ROOT / "core" / "metadata.json").read_text(encoding="utf-8")
        )
    except (OSError, json.JSONDecodeError) as error:
        errors.append(f"failed to read module metadata: {error}")
    else:
        if ui_metadata.get("display_name") != "Logos Inspector":
            errors.append("UI metadata display_name must be `Logos Inspector`")
        if ui_metadata.get("dependencies") != ["logos_inspector"]:
            errors.append("UI dependency name must remain `logos_inspector`")
        expected_core = list(CORE_MODULE_INPUTS)
        if core_metadata.get("dependencies") != expected_core:
            errors.append(f"core dependency names must be {expected_core}")

    changelog = read(ROOT / "CHANGELOG.md", errors)
    process = read(ROOT / "docs" / "release-process.md", errors)
    require(
        changelog,
        ("source-owned", "AppImage", "Apple silicon", "CLI"),
        "CHANGELOG.md",
        errors,
    )
    require(
        process,
        (
            "logos_inspector-v<version>",
            "logos_inspector_ui-v<version>",
            "standalone-v<version>",
            "cli-v<version>",
            "release.yml",
            "release-cli.yml",
            "gh workflow run release.yml -f confirm=true --ref main",
            "gh workflow run release-cli.yml -f confirm=true --ref main",
            "AppImage",
            "Apple silicon",
            "x86_64-unknown-linux-gnu",
            "`bin/logos-inspector`",
            "embedded Python runtime",
            "BUILD-INFO.json",
            "`/nix/store` hidden",
            "`libEGL.so.1`",
            "`libGLX.so.0`",
            "`libOpenGL.so.0`",
            "`libGLdispatch.so.0`",
            "`libvulkan.so.1`",
            "`ldd`",
        ),
        "release process",
        errors,
    )

    run_check(
        [sys.executable, "scripts/standalone_release.py", "validate-source", "--root", "."],
        "standalone source validation",
        errors,
    )
    run_check(
        [sys.executable, "scripts/standalone_release.py", "self-test"],
        "standalone artifact fixture",
        errors,
    )
    run_check(
        [sys.executable, "scripts/cli_release.py", "validate-source", "--root", "."],
        "CLI source validation",
        errors,
    )
    run_check(
        [sys.executable, "scripts/cli_release.py", "self-test"],
        "CLI artifact fixture",
        errors,
    )

    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
