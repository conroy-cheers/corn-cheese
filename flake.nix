{
  description = "corncheese-sim development environment";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay.url = "github:oxalica/rust-overlay";
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs {
          inherit system overlays;
        };

        rustToolchain = pkgs.rust-bin.stable.latest.default.override {
          extensions = [
            "clippy"
            "rustfmt"
            "rust-src"
          ];
          targets = [
            "wasm32-unknown-unknown"
          ];
        };

        nativeLibs = with pkgs; [
          wayland
          libxkbcommon
          xorg.libX11
          xorg.libXcursor
          xorg.libXi
          xorg.libXrandr
          vulkan-loader
        ];

        tools = with pkgs; [
          rustToolchain
          pkg-config
          cmake
          clang
          lld
          wasm-bindgen-cli
          binaryen
          trunk
        ];
      in
      {
        devShells.research = pkgs.mkShell {
          packages = [
            (pkgs.python3.withPackages (p: [ p.numpy p.scipy p.matplotlib p.pillow ]))
            pkgs.poppler-utils
          ];
        };

        devShells.default = pkgs.mkShell {
          packages = tools ++ nativeLibs;

          RUST_SRC_PATH = "${rustToolchain}/lib/rustlib/src/rust/library";
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath nativeLibs;
        };
      });
}
