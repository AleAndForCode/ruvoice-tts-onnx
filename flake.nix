{
  description = "RuVoice ONNX with a native Russian text frontend";
  inputs.self.lfs = true;
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;
      systems = [ "x86_64-linux" "aarch64-linux" ];
      hostPkgs = nixpkgs.legacyPackages.x86_64-linux;
      frontend = pkgs: pkgs.rustPlatform.buildRustPackage {
        pname = "ruvoice-prepare";
        version = "1.1.3";
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ./tests ];
        };
        cargoLock.lockFile = ./Cargo.lock;
        nativeCheckInputs = [ pkgs.buildPackages.bash ];
        doCheck = pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform
          && pkgs.stdenv.buildPlatform.system == pkgs.stdenv.hostPlatform.system;
      };
      overlay = final: _:
        let
          inherit (final) buildPackages;
          upstream = buildPackages.fetchzip {
            url = "https://codeload.github.com/kost-t-human/ruvoice-tts/tar.gz/6ae704fc52c029f444a29bd78ee1b59b9e92bbf0";
            extension = "tar.gz";
            hash = "sha256-xldtzwF5WsSql+BNxr99DTa3r8/Kprr8WchMlpQVCs4=";
          };
        in {
          ruvoice-tts = final.callPackage ./linux/runtime.nix {
            inherit upstream;
            models = buildPackages.callPackage ./linux/models.nix { };
            frontend = frontend final;
            hostFrontend = frontend buildPackages;
            onnxruntime = final.onnxruntime.override {
              pythonSupport = false;
              openvinoSupport = false;
            };
          };
        };
      productionPackages = pkgs: {
        default = pkgs.ruvoice-tts;
        ruvoice-tts-docker = (pkgs.buildPackages.dockerTools.buildLayeredImage {
          name = "ruvoice-onnx";
          tag = "int8";
          architecture = pkgs.stdenv.hostPlatform.go.GOARCH;
          extraCommands = "mkdir -m 1777 tmp";
          config.Entrypoint = [ "${pkgs.ruvoice-tts}/bin/ruvoice-tts" ];
        }).overrideAttrs (_: { name = "ruvoice-tts-docker.tar.gz"; });
      };
      packageSet = system: nixpkgs.legacyPackages.${system}.extend overlay;
    in {
      overlays.default = overlay;
      packages = lib.genAttrs systems (system: productionPackages (packageSet system));
      legacyPackages.x86_64-linux.pkgsCross.aarch64-multiplatform =
        productionPackages (packageSet "x86_64-linux").pkgsCross.aarch64-multiplatform;

      checks.x86_64-linux.reference =
        let runtime = self.packages.x86_64-linux.default; in
        (frontend hostPkgs).overrideAttrs (_: {
          pname = "ruvoice-russian-reference";
          RUVOICE_REFERENCE_RUNTIME = "${runtime}";
          RUVOICE_REFERENCE_ENGINE = "${runtime.engine}/bin/ruvoice-engine";
          RUVOICE_REFERENCE_MODELS = "${runtime.models}";
          cargoTestFlags = [ "--test" "cli" ];
          checkFlags = [ "--ignored" "--nocapture" ];
        });

      devShells = lib.genAttrs systems (system:
        let pkgs = nixpkgs.legacyPackages.${system}; in {
          default = pkgs.mkShell {
            packages = with pkgs; [ cargo rustc clippy rustfmt cargo-tarpaulin shellcheck git-lfs ];
          };
        });
    };
}
