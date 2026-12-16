# Cargo still needs every workspace manifest when building just the browser app.
{
  lib,
  web ? false,
}:
let
  manifest = builtins.fromTOML (builtins.readFile ../Cargo.toml);
in
{
  inherit (manifest.workspace.package) version;
  cargoLock.lockFile = ../Cargo.lock;
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions (
      [
        ../Cargo.toml
        ../Cargo.lock
        ../sim_core
        ../sim_app/Cargo.toml
        ../sim_app/src
        ../sim_bench/Cargo.toml
      ]
      ++ (
        if web then
          [
            ../sim_bench/src/main.rs
            ../sim_app/web
            ../scripts/build-web
          ]
        else
          [ ../sim_bench/src ]
      )
    );
  };
}
