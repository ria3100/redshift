{
  description = "Redshift - an Agentic Development Environment for macOS";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      system = "aarch64-darwin";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      };
      # rust-toolchain.toml is the single source of the toolchain version.
      rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
      # The terminal, linked by crates/vt. Its files are published only there, with the hash in
      # SHA256SUMS. For another version, renew licenses/libghostty-vt.txt too.
      libghosttyVt =
        let
          version = "1.1.0";
        in
        pkgs.runCommandLocal "libghostty-vt-${version}"
          {
            src = pkgs.fetchurl {
              url = "https://release.files.ghostty.org/libghostty-vt/${version}/ghostty-vt-${version}.xcframework.zip";
              sha256 = "b5f38b438b152a9814ecb17b97b8303e61a56533613034f4486af4395def236a";
            };
            nativeBuildInputs = [ pkgs.unzip ];
          }
          ''
            unzip -q "$src" 'ghostty-vt.xcframework/macos-arm64_x86_64/*'
            mv ghostty-vt.xcframework/macos-arm64_x86_64 "$out"
          '';
    in
    {
      devShells.${system}.default = pkgs.mkShell {
        packages = [
          rustToolchain
          # TypeScript tooling for the embedded scripts (crates/shell-macos/js); packages come from pnpm.
          pkgs.nodejs_24
          pkgs.pnpm
          # Generates the Rust part of the third-party licenses (scripts/licenses.sh).
          pkgs.cargo-about
        ];

        # The SDK and minimum version go in buildInputs; in packages they clash with the stdenv default SDK.
        buildInputs = [
          pkgs.apple-sdk_26
          (pkgs.darwinMinVersionHook "26.0")
        ];

        LIBGHOSTTY_VT = libghosttyVt;

        shellHook = ''
          # Prefer this project's toolchain over rustup's (~/.cargo/bin).
          export PATH="${rustToolchain}/bin:$PATH"
        '';
      };

      formatter.${system} = pkgs.nixfmt-rfc-style;
    };
}
