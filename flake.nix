{
  description = "Logos Inspector QML UI plugin and standalone app";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder?rev=c1572d8fab858151e2547c752a856dc96215c290"; # 0.4.0
    logos-module-builder.inputs.logos-protocol.follows = "logos-protocol";
    # Keep the builder and the native host on the same published C ABI.
    logos-protocol.url = "github:logos-co/logos-protocol?rev=9d59f5de526624b120d42f4c422a3d83c0b9d64f"; # builder 0.4.0 ABI
    logos-protocol.inputs.logos-nix.follows = "logos-module-builder/logos-nix";
    logos-protocol.inputs.nixpkgs.follows = "logos-module-builder/nixpkgs";
    blockchain_module = {
      url = "github:logos-blockchain/logos-blockchain-module?rev=58dbef1bf4d959d91d2ae4ded5f36bbf11360f50"; # 0.5.0-rc.1
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    storage_module = {
      url = "github:logos-co/logos-storage-module?rev=ecea43aed02afd33c30b13779d22c5e3d18b3936"; # v3.2.0
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    delivery_module = {
      url = "github:logos-co/logos-delivery-module?rev=c35b100c7837d4ba4b4b324097fd28bbe70ac2ca"; # v0.4.2
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    lez_core = {
      url = "github:logos-blockchain/logos-execution-zone-module?rev=8f165ae2b9831b1737f938b5e74d373653bc10b9"; # 0.8.2 (metadata, no tag)
      inputs.logos-module-builder.follows = "logos-module-builder";
      inputs.blockchain_module.follows = "blockchain_module";
    };
    lez_indexer_module = {
      url = "github:logos-blockchain/lez-indexer-module?rev=55cf6c7f50fbb17c873f3e8822a0039a8b8f749c"; # 1.2.2 (metadata, no tag)
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    nix-bundle-dir = {
      url = "github:logos-co/nix-bundle-dir?rev=4f72d7a64dd83979d771c17161f23ebc9dbedb40";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nix-bundle-appimage = {
      url = "github:logos-co/nix-bundle-appimage?rev=8fcc56b5afcc313ca917cf3487be082ae2f0184c";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nix-bundle-dir.follows = "nix-bundle-dir";
    };
    nix-bundle-macos-app = {
      url = "github:logos-co/nix-bundle-macos-app?rev=d6b0cc518e599ab7a52258bf3e1f8123c8a01d31";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nix-bundle-dir.follows = "nix-bundle-dir";
    };
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = inputs@{
    logos-module-builder,
    nix-bundle-appimage,
    nix-bundle-dir,
    nix-bundle-macos-app,
    nixpkgs,
    ...
  }:
    let
      lib = nixpkgs.lib;
      cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      packageVersion = cargoToml.workspace.package.version;
      buildArtifacts = builtins.fromJSON (builtins.readFile ./build-artifacts.json);

      qmlSystems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];

      standaloneSystems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];

      standaloneReleaseSystems = [
        "x86_64-linux"
        "aarch64-darwin"
      ];

      cliReleaseSystems = standaloneReleaseSystems;

      coreSystems = standaloneSystems;

      rapidsnarkVersion = buildArtifacts.rapidsnark.version;
      rapidsnarkTargets = buildArtifacts.rapidsnark.targets;
      lezRepo = buildArtifacts.lez.repo;
      lezRevision = buildArtifacts.lez.revision;
      lezSourceHash = buildArtifacts.lez.sourceHash;
      # Testnet v0.2 sequencers were deployed with these proof artifacts.
      # Keep their prover in a separate binary so current and historical
      # artifact trees are never linked into the same Cargo build.
      testnetV02LezRevision = "1a94c8612fa7fcc4acecde44b973d942eab19f11";
      testnetV02LezSourceHash = "sha256-GBvyfRoJc41wBE4XG1mf5vSWLbR1V17wrqdHi9RHze8=";
      testnetV02HelperBinaryName = "logos-inspector-testnet-v02-helper";
      risc0RecursionArtifactHash = "744b999f0a35b3c86753311c7efb2a0054be21727095cf105af6ee7d3f4d8849";

      standaloneShareDir = "share/logos-inspector";
      standaloneQmlEnvVar = "LOGOS_INSPECTOR_QML_DIR";
      standaloneQmlSubdir = "${standaloneShareDir}/qml";
      standaloneIconsSubdir = "${standaloneShareDir}/icons";

      rapidsnarkAssetUrl = system:
        rapidsnarkTargets.${system}.url;

      mkRapidsnark = pkgs:
        let
          system = pkgs.stdenv.hostPlatform.system;
        in
        pkgs.stdenv.mkDerivation {
          pname = "rapidsnark";
          version = rapidsnarkVersion;
          src = pkgs.fetchzip {
            url = rapidsnarkAssetUrl system;
            hash = rapidsnarkTargets.${system}.hash;
          };
          phases = [ "installPhase" ];
          installPhase = ''
            mkdir -p "$out"
            cp "$src"/lib/* "$out"/
          '';
        };

      mkLezSource = pkgs:
        pkgs.fetchzip {
          url = "https://github.com/${lezRepo}/archive/${lezRevision}.tar.gz";
          hash = lezSourceHash;
        };

      mkTestnetV02LezSource = pkgs:
        pkgs.fetchzip {
          url = "https://github.com/${lezRepo}/archive/${testnetV02LezRevision}.tar.gz";
          hash = testnetV02LezSourceHash;
        };

      mkRisc0RecursionArtifact = pkgs:
        pkgs.fetchurl {
          # The v0.2 helper needs the original RISC Zero recursion programs.
          name = "${risc0RecursionArtifactHash}.zip";
          url = "https://media.githubusercontent.com/media/risc0/risc0/1cc70cf05033a79ebc90f07c679cb4bd1cd301b9/risc0/circuit/recursion/src/recursion_zkr.zip";
          sha256 = risc0RecursionArtifactHash;
        };

      mkCircuitsArtifact = pkgs: bundle:
        let
          target = bundle.targets.${pkgs.stdenv.hostPlatform.system};
          release = builtins.replaceStrings [ "+" ] [ "%2B" ] bundle.release;
        in
        pkgs.fetchzip {
          url = "https://github.com/${buildArtifacts.circuits.repo}/releases/download/${release}/logos-blockchain-circuits-${release}-${target.os}-${target.arch}.tar.gz";
          hash = target.sourceHash;
        };

      mkCircuitBuildContext = pkgs:
        let
          linkBundle = bundle:
            let
              target = bundle.targets.${pkgs.stdenv.hostPlatform.system};
              name = "logos-blockchain-circuits-${bundle.release}-${target.os}-${target.arch}";
            in
            ''
              ln -s ${mkCircuitsArtifact pkgs bundle} "$circuitCache/${name}"
            '';
        in
        {
          env = {
            RAPIDSNARK_LIB_DIR = "${mkRapidsnark pkgs}";
            RISC0_SKIP_BUILD = "1";
          };
          # Both SDKs use the same LBC_ROOT_DIR override, but require distinct
          # pol/poq artifacts. Populate the versioned prebuilt cache instead.
          preBuild = ''
            unset LBC_ROOT_DIR
            export HOME="$NIX_BUILD_TOP/home"
            export XDG_CACHE_HOME="$HOME/.cache"
            circuitCache="${if pkgs.stdenv.isDarwin then "$HOME/Library/Caches" else "$XDG_CACHE_HOME"}/logos/blockchain"
            mkdir -p "$circuitCache"
            ${linkBundle buildArtifacts.circuits}
            ${linkBundle buildArtifacts.lezCircuits}
            ${linkLezArtifacts (mkLezSource pkgs)}
          '';
        };

      linkLezArtifacts = lezSource: ''
        artifactsLink="$NIX_BUILD_TOP/cargo-vendor-dir/artifacts"
        rm -rf "$artifactsLink"
        ln -s ${lezSource}/artifacts "$artifactsLink"
      '';

      qtUnifiedQmakeSetup = pkgs: ''
        qtBuildRoot="$TMPDIR/qt-unified"
        mkdir -p "$qtBuildRoot/bin" "$qtBuildRoot/include" "$qtBuildRoot/lib" "$qtBuildRoot/libexec" "$qtBuildRoot/plugins"

        for qtDir in ${pkgs.qt6.qtbase} ${pkgs.qt6.qtdeclarative}; do
          if [ -d "$qtDir/bin" ]; then
            for item in "$qtDir"/bin/*; do
              ln -sfn "$item" "$qtBuildRoot/bin/$(basename "$item")"
            done
          fi
          if [ -d "$qtDir/include" ]; then
            for item in "$qtDir"/include/*; do
              ln -sfn "$item" "$qtBuildRoot/include/$(basename "$item")"
            done
          fi
          if [ -d "$qtDir/lib" ]; then
            for item in "$qtDir"/lib/*; do
              ln -sfn "$item" "$qtBuildRoot/lib/$(basename "$item")"
            done
            # CXX-Qt emits module-prefixed includes such as
            # <QtCore/QObject>. Darwin stores those headers in frameworks,
            # so mirror each framework as a module in QT_INSTALL_HEADERS.
            for framework in "$qtDir"/lib/*.framework; do
              if [ -d "$framework/Headers" ]; then
                module="$(basename "$framework" .framework)"
                ln -sfn "$framework/Headers" "$qtBuildRoot/include/$module"
              fi
            done
          fi
          if [ -d "$qtDir/libexec" ]; then
            for item in "$qtDir"/libexec/*; do
              ln -sfn "$item" "$qtBuildRoot/libexec/$(basename "$item")"
            done
          fi
          if [ -d "$qtDir/lib/qt-6/plugins" ]; then
            for item in "$qtDir"/lib/qt-6/plugins/*; do
              ln -sfn "$item" "$qtBuildRoot/plugins/$(basename "$item")"
            done
          fi
        done

        rm -f "$qtBuildRoot/bin/qmake" "$qtBuildRoot/bin/qmake6"
        cat > "$qtBuildRoot/bin/qmake6" <<EOF
#!/bin/sh
if [ "\$1" = "-query" ]; then
  case "\$2" in
    QT_HOST_BINS | QT_HOST_BINS/get | QT_INSTALL_BINS | QT_INSTALL_BINS/get) echo "$qtBuildRoot/bin"; exit 0 ;;
    QT_HOST_LIBEXECS | QT_HOST_LIBEXECS/get | QT_INSTALL_LIBEXECS | QT_INSTALL_LIBEXECS/get) echo "$qtBuildRoot/libexec"; exit 0 ;;
    QT_INSTALL_HEADERS) echo "$qtBuildRoot/include"; exit 0 ;;
    QT_INSTALL_LIBS) echo "$qtBuildRoot/lib"; exit 0 ;;
    QT_INSTALL_PLUGINS) echo "$qtBuildRoot/plugins"; exit 0 ;;
    QT_INSTALL_PREFIX) echo "$qtBuildRoot"; exit 0 ;;
  esac
fi
exec ${pkgs.qt6.qtbase}/bin/qmake6 "\$@"
EOF
        chmod +x "$qtBuildRoot/bin/qmake6"
        export QMAKE="$qtBuildRoot/bin/qmake6"
      '';

      # Use the same official overlay as the pinned Blockchain module. The
      # default Rust compiler in our nixpkgs predates its SDK.
      inspectorRustPlatform = pkgs:
        let
          rustOverlay = inputs.blockchain_module.inputs.logos-blockchain.inputs.rust-overlay;
          rustPkgs = pkgs.extend rustOverlay.overlays.default;
          channel = (builtins.fromTOML (builtins.readFile ./rust-toolchain.toml)).toolchain.channel;
          toolchain = rustPkgs.rust-bin.stable.${channel}.minimal;
        in
        pkgs.makeRustPlatform { cargo = toolchain; rustc = toolchain; };

      forSystems = systems: f:
        lib.genAttrs systems
          (system: f (import nixpkgs { inherit system; }));

      forAllSystems = forSystems qmlSystems;

      # Within flake evaluation, ./. is the Git-filtered source, not the raw worktree.
      sourceSets = import ./nix/source-sets.nix {
        inherit lib;
        root = ./.;
      };
      source = sourceSets.workspace;
      standaloneRustSource = sourceSets.standaloneRust;
      standaloneAssetSource = sourceSets.standaloneAssets;
      coreModuleSource = sourceSets.coreModule;

      mkTestnetV02HelperBinary = pkgs:
        let
          circuitBuild = mkCircuitBuildContext pkgs;
          testnetV02LezSource = mkTestnetV02LezSource pkgs;
          risc0RecursionArtifact = mkRisc0RecursionArtifact pkgs;
          # RISC Zero invokes `xcrun --sdk macosx metal` and `metallib` on
          # Darwin. Xcode 26 registers the downloadable Metal component for
          # the invoking user, while Nix builds as an isolated `_nixbld`
          # account. The reusable release workflow resolves working host
          # tools before the build and passes their exact paths through its
          # `LOGOS_MODULES_RELEASE_*` contract via `--impure`; standalone
          # releases retain their Inspector-specific inputs. This wrapper
          # avoids asking Xcode to discover tools under `_nixbld`.
          metalXcrun =
            if pkgs.stdenv.isDarwin then
              let
                releaseMetal = builtins.getEnv "LOGOS_MODULES_RELEASE_METAL";
                releaseMetallib = builtins.getEnv "LOGOS_MODULES_RELEASE_METALLIB";
                useReleaseTools = releaseMetal != "" && releaseMetallib != "";
                hostMetal =
                  if useReleaseTools then releaseMetal else builtins.getEnv "LOGOS_INSPECTOR_METAL";
                hostMetallib =
                  if useReleaseTools then releaseMetallib else builtins.getEnv "LOGOS_INSPECTOR_METALLIB";
                hostMetalName =
                  if useReleaseTools then "LOGOS_MODULES_RELEASE_METAL" else "LOGOS_INSPECTOR_METAL";
                hostMetallibName =
                  if useReleaseTools then "LOGOS_MODULES_RELEASE_METALLIB" else "LOGOS_INSPECTOR_METALLIB";
                requireHostTool = name: path:
                  if path == "" then
                    throw "${name} must name a verified host Metal tool; build with nix --impure"
                  else
                    path;
              in
              pkgs.writeShellScriptBin "xcrun" ''
                if [ "$#" -ge 3 ] && [ "$1" = "--sdk" ] && [ "$2" = "macosx" ]; then
                  case "$3" in
                    metal)
                      shift 3
                      unset DEVELOPER_DIR SDKROOT
                      exec ${lib.escapeShellArg (requireHostTool hostMetalName hostMetal)} "$@"
                      ;;
                    metallib)
                      shift 3
                      unset DEVELOPER_DIR SDKROOT
                      exec ${lib.escapeShellArg (requireHostTool hostMetallibName hostMetallib)} "$@"
                      ;;
                  esac
                fi
                exec /usr/bin/xcrun "$@"
              ''
            else
              null;
        in
        (inspectorRustPlatform pkgs).buildRustPackage {
          pname = testnetV02HelperBinaryName;
          version = packageVersion;
          src = standaloneRustSource;
          cargoRoot = "crates/testnet-v02-helper";
          # buildRustPackage installs from the source-root target directory.
          # Keep this nested workspace's build output there instead of passing
          # a manifest path that makes Cargo write under the helper directory.
          buildAndTestSubdir = "crates/testnet-v02-helper";
          cargoLock = {
            lockFile = ./crates/testnet-v02-helper/Cargo.lock;
            allowBuiltinFetchGit = true;
          };
          env = circuitBuild.env // {
            LBC_ROOT_DIR = "${mkCircuitsArtifact pkgs buildArtifacts.testnetV02Circuits}";
            RECURSION_SRC_PATH = "${risc0RecursionArtifact}";
          };
          nativeBuildInputs = [ pkgs.python3 ];
          preBuild = ''
            export HOME=$(mktemp -d)
            ${linkLezArtifacts testnetV02LezSource}
          '' + lib.optionalString pkgs.stdenv.isDarwin ''
            export PATH="${metalXcrun}/bin:$PATH:/usr/bin"
          '';
          doCheck = false;
          meta.mainProgram = testnetV02HelperBinaryName;
        };

      qmlModule = logos-module-builder.lib.mkLogosQmlModule {
        src = source;
        configFile = ./metadata.json;
        # The UI consumes the sibling core module. Expose that local module
        # output so current module-builder can install its published LIDL
        # contract without treating the core as an external flake input.
        flakeInputs = inputs // { logos_inspector = coreModule; };
      };

      mkCoreFfiPackage = pkgs:
        let
          circuitBuild = mkCircuitBuildContext pkgs;
          testnetV02Helper = mkTestnetV02HelperBinary pkgs;
        in
        (inspectorRustPlatform pkgs).buildRustPackage {
          pname = "logos-inspector-core-ffi";
          version = packageVersion;
          src = standaloneRustSource;
          cargoLock = {
            lockFile = ./Cargo.lock;
            allowBuiltinFetchGit = true;
          };
          cargoBuildFlags = [
            "--package"
            "logos-inspector-core-ffi"
          ];
          env = circuitBuild.env // {
            LOGOS_INSPECTOR_TESTNET_V02_HELPER = "${testnetV02Helper}/bin/${testnetV02HelperBinaryName}";
          };
          nativeBuildInputs = [ pkgs.python3 pkgs.rustPlatform.bindgenHook ];
          inherit (circuitBuild) preBuild;
          postInstall = ''
            mkdir -p "$out/include"
            cp ${./crates/core-ffi/include/logos_inspector_core.h} "$out/include/logos_inspector_core.h"
          '';
          doCheck = false;
        };

      coreFfiPackages = forSystems coreSystems (pkgs: {
        default = mkCoreFfiPackage pkgs;
      });

      coreModule = logos-module-builder.lib.mkLogosModule {
        src = coreModuleSource;
        configFile = ./core/metadata.json;
        flakeInputs = inputs;
        externalLibInputs = {
          logos_inspector_core = {
            input = {
              packages = coreFfiPackages;
            };
            packages.default = "default";
          };
        };
        tests = {
          dir = coreModuleSource + "/tests";
          extraCmakeFlags = [
            "-DLOGOS_INSPECTOR_ENABLE_COMPOSED_HOST_TESTS=ON"
          ];
        };
      };

      mkCliBinary = pkgs:
        let
          circuitBuild = mkCircuitBuildContext pkgs;
        in
        (inspectorRustPlatform pkgs).buildRustPackage {
          pname = "logos-inspector-cli-bin";
          version = packageVersion;
          src = standaloneRustSource;
          cargoLock = {
            lockFile = ./Cargo.lock;
            allowBuiltinFetchGit = true;
          };
          cargoBuildFlags = [
            "--package"
            "logos-inspector"
            "--no-default-features"
            "--features"
            "cli,local-wallet-runtime"
            "--bin"
            "logos-inspector"
          ];
          nativeBuildInputs = [ pkgs.python3 pkgs.rustPlatform.bindgenHook ];
          buildInputs = [ pkgs.python3 ];
          env = circuitBuild.env // {
            PYO3_PYTHON = "${pkgs.python3}/bin/python3";
          };
          inherit (circuitBuild) preBuild;
          doCheck = false;
          meta.mainProgram = "logos-inspector";
        };

      mkCliPackage = pkgs: binary:
        pkgs.stdenvNoCC.mkDerivation {
          pname = "logos-inspector-cli";
          version = packageVersion;
          dontUnpack = true;
          nativeBuildInputs = [ pkgs.findutils ];
          installPhase = ''
            runHook preInstall

            mkdir -p "$out/bin" "$out/python/lib"
            cp ${binary}/bin/logos-inspector "$out/bin/logos-inspector-bin"
            cat > "$out/bin/logos-inspector" <<'EOF'
            #!/bin/sh
            set -eu
            root="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
            unset PYTHONPATH PYTHONSTARTUP PYTHONUSERBASE
            export PYTHONHOME="$root/python"
            export PYTHONNOUSERSITE=1
            exec "$root/bin/logos-inspector-bin" "$@"
            EOF
            chmod +x "$out/bin/logos-inspector"

            python_lib="$(find ${pkgs.python3}/lib -maxdepth 1 -type d -name 'python3.*' -print -quit)"
            test -n "$python_lib"
            cp -a "$python_lib" "$out/python/lib/"

            runHook postInstall
          '';
          extraDirs = [ "python" ];
          extraClosurePaths = [ binary pkgs.python3 ];
          meta.mainProgram = "logos-inspector";
        };

      mkStandaloneBinary = pkgs: { buildType, staticRapidsnarkFeature }:
        let
          circuitBuild = mkCircuitBuildContext pkgs;
          testnetV02Helper = mkTestnetV02HelperBinary pkgs;
          qtInputs = with pkgs.qt6; [
            qtbase
            qtdeclarative
            qttools
          ] ++ pkgs.lib.optionals pkgs.stdenv.isLinux [
            qtwayland
          ];
        in
        (inspectorRustPlatform pkgs).buildRustPackage {
          pname = "logos-inspector-standalone-gui-bin";
          version = packageVersion;
          src = standaloneRustSource;
          inherit buildType;
          cargoLock = {
            lockFile = ./Cargo.lock;
            allowBuiltinFetchGit = true;
          };
          cargoBuildFlags = [
            "--package"
            "logos-inspector-standalone-gui"
          ] ++ lib.optionals staticRapidsnarkFeature [
            "--features" "static-rapidsnark-link"
          ];
          cargoTestFlags = [ "--package" "logos-inspector-standalone-gui" ];
          nativeBuildInputs = [
            pkgs.python3
            pkgs.rustPlatform.bindgenHook
            pkgs.cmake
            pkgs.pkg-config
            pkgs.qt6.qmake
            pkgs.qt6.wrapQtAppsHook
          ];
          buildInputs = qtInputs;
          env = circuitBuild.env // {
            QT_VERSION_MAJOR = "6";
          };
          doCheck = false;
          preBuild = ''
            ${circuitBuild.preBuild}
            ${qtUnifiedQmakeSetup pkgs}
          '';
          preFixup = ''
            ${lib.optionalString pkgs.stdenv.isLinux ''
              if [ -x "$out/bin/logos-inspector-standalone-gui" ]; then
                ${pkgs.patchelf}/bin/patchelf \
                  --set-rpath "${lib.makeLibraryPath (qtInputs ++ [ pkgs.stdenv.cc.cc.lib pkgs.python3 ])}" \
                  "$out/bin/logos-inspector-standalone-gui"
              fi
            ''}
            qtWrapperArgs+=(
              --set-default QT_QUICK_BACKEND software
              --set-default QSG_RHI_BACKEND software
            )
          '';
          meta.mainProgram = "logos-inspector-standalone-gui";
        };

      mkStandalonePackage = pkgs: binary: testnetV02Helper:
        pkgs.stdenvNoCC.mkDerivation {
          pname = "logos-inspector-standalone-gui";
          version = packageVersion;
          dontUnpack = true;
          nativeBuildInputs = [ pkgs.makeWrapper ];
          installPhase = ''
            runHook preInstall

            mkdir -p "$out/bin" "$out/${standaloneShareDir}"
            cp -r ${standaloneAssetSource}/qml "$out/${standaloneQmlSubdir}"
            cp -r ${standaloneAssetSource}/icons "$out/${standaloneIconsSubdir}"
            mkdir -p "$out/libexec"
            cp ${testnetV02Helper}/bin/${testnetV02HelperBinaryName} \
              "$out/libexec/${testnetV02HelperBinaryName}"

            makeWrapper ${binary}/bin/logos-inspector-standalone-gui \
              "$out/bin/logos-inspector-standalone-gui" \
              --set ${standaloneQmlEnvVar} "$out/${standaloneQmlSubdir}" \
              --set LOGOS_INSPECTOR_TESTNET_V02_HELPER \
                "$out/libexec/${testnetV02HelperBinaryName}"

            runHook postInstall
          '';
          passthru = {
            extraDirs = [ "libexec" "share" ];
            extraClosurePaths = [ binary testnetV02Helper ];
          };
          meta.mainProgram = "logos-inspector-standalone-gui";
        };

      mkStandalonePortablePackage = pkgs: binary: testnetV02Helper:
        pkgs.stdenvNoCC.mkDerivation {
          pname = "logos-inspector-standalone-gui-portable-source";
          version = packageVersion;
          dontUnpack = true;
          installPhase = ''
            runHook preInstall

            unwrapped="${binary}/bin/.logos-inspector-standalone-gui-wrapped"
            if [ ! -x "$unwrapped" ]; then
              echo "Qt build did not expose the unwrapped standalone executable" >&2
              exit 1
            fi

            mkdir -p \
              "$out/bin" \
              "$out/libexec" \
              "$out/${standaloneShareDir}"
            cp "$unwrapped" "$out/bin/logos-inspector-standalone-gui"
            cp ${testnetV02Helper}/bin/${testnetV02HelperBinaryName} \
              "$out/libexec/${testnetV02HelperBinaryName}"
            cp -r ${standaloneAssetSource}/qml "$out/${standaloneQmlSubdir}"
            cp -r ${standaloneAssetSource}/icons "$out/${standaloneIconsSubdir}"

            runHook postInstall
          '';
          passthru = {
            extraDirs = [ "libexec" "share" ];
            extraClosurePaths = [ binary testnetV02Helper ];
          };
          meta.mainProgram = "logos-inspector-standalone-gui";
        };

      standalonePackages = forSystems standaloneSystems (pkgs:
        mkStandalonePackage
          pkgs
          (mkStandaloneBinary pkgs {
            buildType = "release";
            staticRapidsnarkFeature = true;
          })
          (mkTestnetV02HelperBinary pkgs));

      standaloneDevPackages = forSystems standaloneSystems (pkgs:
        mkStandalonePackage
          pkgs
          (mkStandaloneBinary pkgs {
            buildType = "debug";
            staticRapidsnarkFeature = false;
          })
          (mkTestnetV02HelperBinary pkgs));

      standalonePortablePackages = forSystems standaloneReleaseSystems (pkgs:
        mkStandalonePortablePackage
          pkgs
          (mkStandaloneBinary pkgs {
            buildType = "release";
            staticRapidsnarkFeature = true;
          })
          (mkTestnetV02HelperBinary pkgs));

      standaloneBundles = forSystems standaloneReleaseSystems (pkgs:
        let
          system = pkgs.stdenv.hostPlatform.system;
          standalone = standalonePortablePackages.${system};
        in
        # Qt and GLib contain inert build-prefix strings in compiled vendor
        # binaries. qtApp preserves them as visible warnings while retaining
        # strict dynamic-loader, shebang, and symlink portability checks.
        nix-bundle-dir.bundlers.${system}.qtApp standalone);

      standaloneAppImages = forSystems [ "x86_64-linux" ] (pkgs:
        let
          system = pkgs.stdenv.hostPlatform.system;
        in
        nix-bundle-appimage.lib.${system}.mkAppImage {
          drv = standalonePackages.${system};
          name = "logos-inspector-standalone";
          bundle = standaloneBundles.${system};
          desktopFile = ./packaging/logos-inspector.desktop;
          icon = ./icons/inspector.svg;
        });

      standaloneMacApps = forSystems [ "aarch64-darwin" ] (pkgs:
        let
          system = pkgs.stdenv.hostPlatform.system;
        in
        nix-bundle-macos-app.lib.${system}.mkMacOSApp {
          drv = standalonePackages.${system};
          name = "LogosInspector";
          bundle = standaloneBundles.${system};
          icon = ./icons/inspector.svg;
          infoPlist = ./packaging/Info.plist.in;
          version = packageVersion;
        });

      cliPackages = forSystems cliReleaseSystems (pkgs:
        mkCliPackage pkgs (mkCliBinary pkgs));

      cliBundles = forSystems cliReleaseSystems (pkgs:
        let
          system = pkgs.stdenv.hostPlatform.system;
          cli = cliPackages.${system};
        in
        nix-bundle-dir.lib.${system}.mkBundle {
          drv = cli;
          name = "logos-inspector-cli";
          extraDirs = cli.extraDirs;
          extraClosurePaths = cli.extraClosurePaths;
          warnOnBinaryData = true;
        });

      testnetV02HelperPackages = forSystems standaloneSystems mkTestnetV02HelperBinary;

      mkRenamedLgxPackage = pkgs: { source, outputName }:
        pkgs.runCommand (lib.removeSuffix ".lgx" outputName) { } ''
          shopt -s nullglob
          files=("${source}"/*.lgx)
          if [ "''${#files[@]}" -ne 1 ]; then
            echo "expected exactly one .lgx in ${source}, got ''${#files[@]}" >&2
            exit 1
          fi

          mkdir -p "$out"
          cp "''${files[0]}" "$out/${outputName}"
        '';
    in
    qmlModule // {
      checks = lib.recursiveUpdate
        qmlModule.checks
        (builtins.mapAttrs
          (_system: coreChecks: {
            core-host-transport-integration = coreChecks.unit-tests;
          })
          (lib.getAttrs coreSystems coreModule.checks));
      packages = builtins.mapAttrs
        (system: packages:
          let
            pkgs = import nixpkgs { inherit system; };
            uiLgx = mkRenamedLgxPackage pkgs {
              source = packages.lgx-portable;
              outputName = "logos-inspector-ui-module.lgx";
            };
            coreLgx = mkRenamedLgxPackage pkgs {
              source = coreModule.packages.${system}.lgx-portable;
              outputName = "logos-inspector-lib.lgx";
            };
          in
          packages // {
            lgx = uiLgx;
            lgx-portable = uiLgx;
          } // lib.optionalAttrs (builtins.hasAttr system standalonePackages) {
            standalone = standalonePackages.${system};
          } // lib.optionalAttrs (builtins.hasAttr system standaloneDevPackages) {
            standalone-dev = standaloneDevPackages.${system};
          } // lib.optionalAttrs (builtins.hasAttr system testnetV02HelperPackages) {
            "testnet-v02-helper" = testnetV02HelperPackages.${system};
          } // lib.optionalAttrs (builtins.hasAttr system standaloneBundles) {
            standalone-bundle-dir = standaloneBundles.${system};
          } // lib.optionalAttrs (builtins.hasAttr system standaloneAppImages) {
            standalone-appimage = standaloneAppImages.${system};
          } // lib.optionalAttrs (builtins.hasAttr system standaloneMacApps) {
            standalone-macos-app = standaloneMacApps.${system};
          } // lib.optionalAttrs (builtins.hasAttr system cliPackages) {
            cli = cliPackages.${system};
            cli-bundle = cliBundles.${system};
          } // lib.optionalAttrs (builtins.elem system coreSystems) {
            core = coreModule.packages.${system}.default;
            core-ffi = coreFfiPackages.${system}.default;
            core-lib = coreModule.packages.${system}.lib;
            core-lgx = coreLgx;
            core-lgx-portable = coreLgx;
            logos_inspector = coreModule.packages.${system}.default;
            logos_inspector-lgx = coreLgx;
          })
        qmlModule.packages;
      apps = builtins.mapAttrs
        (system: apps:
          apps // { qml-ui = apps.default; }
          // lib.optionalAttrs (builtins.hasAttr system standalonePackages) {
            standalone = {
              type = "app";
              program = "${standalonePackages.${system}}/bin/logos-inspector-standalone-gui";
            };
          } // lib.optionalAttrs (builtins.hasAttr system standaloneDevPackages) {
            standalone-dev = {
              type = "app";
              program = "${standaloneDevPackages.${system}}/bin/logos-inspector-standalone-gui";
            };
          } // lib.optionalAttrs (builtins.hasAttr system cliPackages) {
            cli = {
              type = "app";
              program = "${cliPackages.${system}}/bin/logos-inspector";
            };
          })
        qmlModule.apps;
    };
}
