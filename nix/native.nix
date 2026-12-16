{
  lib,
  rustPlatform,
  stdenv,
  copyDesktopItems,
  makeDesktopItem,
  wayland,
  libxkbcommon,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  libxcb,
  libglvnd,
  vulkan-loader,
}:
let
  # winit and wgpu dlopen these libraries, so the linker cannot discover them.
  graphics = lib.optionals stdenv.hostPlatform.isLinux [
    wayland
    libxkbcommon
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
    libglvnd
    vulkan-loader
  ];
in
rustPlatform.buildRustPackage (
  import ./workspace.nix { inherit lib; }
  // {
    pname = "corncheese-sim";
    cargoBuildFlags = [
      "--workspace"
      "--bins"
    ];
    cargoTestFlags = [ "--workspace" ];

    nativeBuildInputs = lib.optionals stdenv.hostPlatform.isLinux [ copyDesktopItems ];
    desktopItems = [
      (makeDesktopItem {
        name = "corncheese-sim";
        desktopName = "Corn Cheese";
        comment = "Stir and scoop corn cheese in a 3D skillet";
        exec = "sim_app";
        categories = [ "Game" ];
      })
    ];
    postFixup = lib.optionalString stdenv.hostPlatform.isLinux ''
      for bin in sim_app sim_bench; do
        patchelf --add-rpath "${lib.makeLibraryPath graphics}" "$out/bin/$bin"
      done
    '';
    passthru = { inherit graphics; };
    meta = {
      description = "Interactive corn cheese skillet and wgpu physics benchmark";
      license = lib.licenses.mit;
      mainProgram = "sim_app";
      platforms = lib.platforms.linux ++ lib.platforms.darwin;
    };
  }
)
