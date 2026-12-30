{
  description = "Development environment for efekt, an experimental Rust effect system";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      inherit (nixpkgs) lib;

      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];

      overlay = final: _: {
        efektToolchain = final.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        verus = final.callPackage ./nix/verus.nix { };
      };

      forEachSystem =
        f:
        lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [
                rust-overlay.overlays.default
                overlay
              ];
            }
          )
        );
    in
    {
      devShells = forEachSystem (pkgs: rec {
        default = pkgs.mkShell {
          packages = with pkgs; [
            efektToolchain
            cargo-deny
            cargo-expand
            cargo-flamegraph
            cargo-hack
            cargo-llvm-cov
            cargo-nextest
            cargo-watch
            deadnix
            hyperfine
            nixfmt
            statix
          ];
        };

        verification = pkgs.mkShell {
          inputsFrom = [ default ];
          packages = [ pkgs.verus ];
        };
      });

      packages = forEachSystem (pkgs: {
        inherit (pkgs) verus;
      });

      formatter = forEachSystem (pkgs: pkgs.nixfmt-tree);

      checks = forEachSystem (
        pkgs:
        let
          cargoCheck =
            {
              name,
              src,
              script,
              tools ? [ ],
            }:
            pkgs.stdenv.mkDerivation {
              inherit name src;
              cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = src + "/Cargo.lock"; };
              nativeBuildInputs = [
                pkgs.efektToolchain
                pkgs.rustPlatform.cargoSetupHook
              ]
              ++ tools;
              buildPhase = script;
              installPhase = "touch $out";
            };
        in
        {
          nix =
            pkgs.runCommand "efekt-nix"
              {
                nativeBuildInputs = with pkgs; [
                  deadnix
                  nixfmt
                  statix
                ];
              }
              ''
                cd ${
                  lib.fileset.toSource {
                    root = ./.;
                    fileset = lib.fileset.fileFilter (file: file.hasExt "nix") ./.;
                  }
                }
                nixfmt --check flake.nix nix/*.nix
                statix check .
                deadnix --fail .
                touch $out
              '';

          workspace = cargoCheck {
            name = "efekt-workspace";
            src = ./.;
            script = ''
              cargo fmt --all --check
              cargo clippy --workspace --all-targets -- -D warnings
              cargo test --workspace
            '';
          };

          verification = cargoCheck {
            name = "efekt-verification";
            src = ./verification/smoke-test;
            tools = [ pkgs.verus ];
            script = "cargo verus verify --check-toolchain";
          };

          verification-rejection = cargoCheck {
            name = "efekt-verification-rejection";
            src = ./verification/smoke-test;
            tools = [ pkgs.verus ];
            script = ''
              if cargo verus focus --features invalid-postcondition 2> rejected.log; then
                echo "Verus accepted an incorrect postcondition" >&2
                exit 1
              fi
              grep "postcondition not satisfied" rejected.log
            '';
          };
        }
      );
    };
}
