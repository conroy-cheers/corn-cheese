{
  lib,
  rustPlatform,
  rustc,
  wasm-bindgen-cli_0_2_108,
  nodejs-slim,
}:
rustPlatform.buildRustPackage (
  import ./workspace.nix {
    inherit lib;
    web = true;
  }
  // {
    pname = "corncheese-web";
    nativeBuildInputs = [
      rustc.llvmPackages.lld
      wasm-bindgen-cli_0_2_108
    ];
    nativeCheckInputs = [ nodejs-slim ];
    auditable = false;
    buildPhase = ''
      runHook preBuild
      export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS="$NIX_BUILD_CORES"
      bash scripts/build-web
      runHook postBuild
    '';

    # Validate the generated modules in the sandbox without a display or GPU.
    checkPhase = ''
      runHook preCheck
      node --check --input-type=module < target/web/sim_app.js
      node -e "new WebAssembly.Module(require('node:fs').readFileSync('target/web/sim_app_bg.wasm'))"
      runHook postCheck
    '';

    installPhase = ''
      runHook preInstall
      install -Dm644 -t "$out" target/web/{index.html,sim_app.js,sim_app_bg.wasm}
      runHook postInstall
    '';
    allowedReferences = [ ];
    meta = {
      description = "Static WebAssembly and WebGPU files for the corn cheese skillet";
      license = lib.licenses.mit;
      platforms = lib.platforms.linux ++ lib.platforms.darwin;
    };
  }
)
