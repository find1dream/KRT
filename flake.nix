{
  description = "KRT - Kinescope Retro Terminal, a retro CRT terminal with warm phosphor";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forEachSystem = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forEachSystem (pkgs: rec {
        krt = pkgs.callPackage ./nix/package.nix { };
        default = krt;
      });

      # Opens the packaged program on a virtual display with a software GPU, which shows that
      # the libraries loaded at run time are found.
      checks = forEachSystem (pkgs: {
        launch =
          pkgs.runCommand "krt-launch"
            {
              nativeBuildInputs = [
                self.packages.${pkgs.stdenv.hostPlatform.system}.krt
                pkgs.xvfb-run
              ];
            }
            ''
              export HOME=$TMPDIR XDG_RUNTIME_DIR=$TMPDIR KRT_LOG=krt=info
              export VK_DRIVER_FILES=$(echo ${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.*.json)
              xvfb-run krt -e sh -c "sleep 3; echo done > typed" 2>&1 | tee log
              grep "window ready" log
              grep done typed
              touch $out
            '';
      });

      overlays.default = final: _: { krt = final.callPackage ./nix/package.nix { }; };
    };
}
