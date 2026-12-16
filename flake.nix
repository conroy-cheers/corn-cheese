{
  description = "Corn Cheese — interactive wgpu skillet for desktop and browser";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs =
    { nixpkgs, flake-utils, ... }:
    flake-utils.lib.eachSystem
      [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ]
      (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          inherit (pkgs) lib;
          native = pkgs.callPackage ./nix/native.nix { };
          web = pkgs.callPackage ./nix/web.nix { };
          serve = pkgs.writeShellApplication {
            name = "corncheese-web";
            text = ''
              exec ${lib.getExe pkgs.python3} -m http.server --bind 127.0.0.1 --directory ${web} "$@"
            '';
          };
          checkWeb = pkgs.writeShellApplication {
            name = "check-corncheese-web";
            text = ''
              export CHROMIUM=${lib.getExe pkgs.chromium}
              export PLAYWRIGHT_CORE=${pkgs.playwright-driver}
              exec ${lib.getExe pkgs.nodejs-slim} ${./scripts/check-web.cjs} "$@"
            '';
          };
        in
        {
          packages = {
            default = native;
            corncheese-sim = native;
            inherit web;
          };
          apps = {
            default = {
              type = "app";
              program = lib.getExe native;
              meta.description = native.meta.description;
            };
            bench = {
              type = "app";
              program = lib.getExe' native "sim_bench";
              meta.description = "Run the corn cheese benchmark";
            };
            web = {
              type = "app";
              program = lib.getExe serve;
              meta.description = "Serve the WebGPU skillet on localhost";
            };
          }
          // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
            check-web = {
              type = "app";
              program = lib.getExe checkWeb;
              meta.description = "Test a running WebGPU skillet in Chromium";
            };
          };
          checks = { inherit native web serve; };
          formatter = pkgs.nixfmt;
          devShells.research = pkgs.mkShell {
            packages = [
              (pkgs.python3.withPackages (p: [
                p.numpy
                p.scipy
                p.matplotlib
                p.pillow
              ]))
              pkgs.poppler-utils
            ];
          };
          devShells.default = pkgs.mkShell {
            packages =
              with pkgs;
              [
                cargo
                rustc
                clippy
                rustfmt
                pkg-config
                cmake
                clang
                rustc.llvmPackages.lld
                wasm-bindgen-cli_0_2_108
                binaryen
                python3
                trunk
              ]
              ++ native.graphics;
            RUST_SRC_PATH = pkgs.rustPlatform.rustLibSrc;
            LD_LIBRARY_PATH = lib.makeLibraryPath native.graphics;
          };
        }
      );
}
