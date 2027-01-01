{
  lib,
  rustPlatform,
  patchelf,
  libx11,
  libxcb,
  libxcursor,
  libxi,
  libxkbcommon,
  vulkan-loader,
  wayland,
}:

let
  # Loaded at run time, so the linker does not know about them.
  runtimeLibraries = [
    libx11
    libxcb
    libxcursor
    libxi
    libxkbcommon
    vulkan-loader
    wayland
  ];
  manifest = (lib.importTOML ./Cargo.toml).package;
in
rustPlatform.buildRustPackage {
  pname = manifest.name;
  inherit (manifest) version;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./config.example.toml
      ./src
      ./assets
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ patchelf ];

  # The tests need a Vulkan driver, fonts and a pseudo terminal. They run in the
  # development container instead, see CLAUDE.md.
  doCheck = false;

  postInstall = ''
    install -Dm644 assets/linux/krt.desktop -t $out/share/applications
    install -Dm644 assets/linux/krt.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 config.example.toml -t $out/share/doc/krt
    install -Dm644 assets/fonts/3270-LICENSE.txt -t $out/share/doc/krt
  '';

  # After stripping and shrinking, which would drop paths that look unused.
  postFixup = ''
    patchelf --add-rpath ${lib.makeLibraryPath runtimeLibraries} $out/bin/krt
  '';

  meta = {
    inherit (manifest) description;
    homepage = manifest.repository;
    license = lib.licenses.gpl3Plus;
    mainProgram = "krt";
    platforms = lib.platforms.linux;
  };
}
