{
  description = "Lightweight Markdown viewer and editor for GNOME";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      forAllSystems = nixpkgs.lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
      ];
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.rustPlatform.buildRustPackage {
            pname = "inkdown";
            version = (pkgs.lib.importTOML ./Cargo.toml).package.version;
            src = self;
            cargoLock.lockFile = ./Cargo.lock;

            nativeBuildInputs = with pkgs; [
              pkg-config
              wrapGAppsHook4
            ];
            buildInputs = with pkgs; [
              gtk4
              libadwaita
              gtksourceview5
            ];

            postInstall = ''
              install -Dm644 assets/inkdown.desktop -t $out/share/applications
              install -Dm644 assets/logo-128.png $out/share/icons/hicolor/128x128/apps/dev.inkdown.Inkdown.png
            '';

            meta = {
              description = "Lightweight Markdown viewer and editor for GNOME";
              homepage = "https://github.com/6im0n/Inkdown";
              license = pkgs.lib.licenses.mit;
              mainProgram = "inkdown";
              platforms = pkgs.lib.platforms.linux;
            };
          };
        }
      );
    };
}
