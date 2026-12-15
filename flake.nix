{
  description = "sdl: the build environment for a clone and for CI, and sdl as a package";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    {
      nixpkgs,
      fenix,
      crane,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-linux"
      ];
      forEachSystem = f: nixpkgs.lib.genAttrs systems (system: f system nixpkgs.legacyPackages.${system});

      # fenix nightly (the complete profile: every component from one date), with Gen.v2's components (Jefferies/nix/rust-toolchain.nix there).
      toolchainFor =
        system:
        fenix.packages.${system}.complete.withComponents [
          "cargo"
          "clippy"
          "llvm-tools-preview"
          "rust-src"
          "rustc"
          "rustfmt"
        ];
    in
    {
      devShells = forEachSystem (
        system: pkgs:
        let
          packages = [
            (toolchainFor system)
            pkgs.mise
          ];
        in
        {
          # The toolchain and mise. The machine's own linker links, so what is built runs
          # without Nix. Inside it `mise run <task>` runs every task.
          default = pkgs.mkShellNoCC { inherit packages; };
          # The same with Nix's C compiler, for a machine with no linker of its own.
          nixos = pkgs.mkShell { inherit packages; };
        }
      );

      packages = forEachSystem (
        system: pkgs:
        let
          craneLib = (crane.mkLib pkgs).overrideToolchain (_: toolchainFor system);
          args = {
            pname = "sdl";
            src = craneLib.cleanCargoSource ./.;
            strictDeps = true;
            cargoExtraArgs = "--locked -p sdl";
            # The gate runs the tests.
            doCheck = false;
            # The rustc lint levels alone, as the release-build task sets them: this replaces
            # build.rustflags whole, so the binary is built for its target's generic baseline.
            RUSTFLAGS = "-D warnings -F unsafe_code";
          };
        in
        {
          default = craneLib.buildPackage (args // { cargoArtifacts = craneLib.buildDepsOnly args; });
        }
      );
    };
}
