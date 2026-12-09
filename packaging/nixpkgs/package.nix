{
  lib,
  rustPlatform,
  fetchFromGitHub,
  pkg-config,
  wrapGAppsHook4,
  gtk4,
  libadwaita,
  gtksourceview5,
  nix-update-script,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "inkdown";
  version = "0.1.7";

  src = fetchFromGitHub {
    owner = "6im0n";
    repo = "Inkdown";
    tag = "v${finalAttrs.version}";
    hash = lib.fakeHash;
  };

  cargoHash = "sha256-sJ8Aqaw+5sQ/CFPK0Ct1HjNoYvm08Z6Rfy/X56hY6H0=";

  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook4
  ];

  buildInputs = [
    gtk4
    libadwaita
    gtksourceview5
  ];

  postInstall = ''
    install -Dm644 assets/inkdown.desktop -t $out/share/applications
    install -Dm644 assets/logo-128.png $out/share/icons/hicolor/128x128/apps/dev.inkdown.Inkdown.png
  '';

  passthru.updateScript = nix-update-script { };

  meta = {
    description = "Lightweight Markdown viewer and editor for GNOME";
    homepage = "https://github.com/6im0n/Inkdown";
    changelog = "https://github.com/6im0n/Inkdown/blob/v${finalAttrs.version}/CHANGELOG.md";
    license = lib.licenses.mit;
    maintainers = with lib.maintainers; [ _6im0n ];
    mainProgram = "inkdown";
    platforms = lib.platforms.linux;
  };
})
