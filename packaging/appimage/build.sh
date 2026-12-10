#!/bin/bash
# Builds Inkdown-<version>-x86_64.AppImage. Run as root from the repo root on Fedora 43, the
# oldest system with GTK 4.20: the AppImage then runs on hosts with glibc >= 2.42.
set -euo pipefail

dnf -y install gcc cargo gtk4-devel libadwaita-devel gtksourceview5-devel librsvg2 gdk-pixbuf2 \
    glib2-devel file findutils curl patchelf

tools=$(mktemp -d)
curl -fsSL -o "$tools/linuxdeploy" \
    https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
curl -fsSL -o "$tools/linuxdeploy-plugin-gtk.sh" \
    https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/7a3fbc31a9e5075073ff8790f26effbac5f84453/linuxdeploy-plugin-gtk.sh
sha256sum -c - <<EOF
c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d  $tools/linuxdeploy
b0f4cbc684a0103a9651f0955b635eaea0096b3a66c0f5a2c2aa337960375171  $tools/linuxdeploy-plugin-gtk.sh
EOF
chmod +x "$tools"/*
export PATH="$tools:$PATH" APPIMAGE_EXTRACT_AND_RUN=1 # containers and CI have no FUSE
# linuxdeploy's own strip and patchelf 0.15 predate Fedora's .relr.dyn relocations: its strip
# fails and its patchelf corrupts the libraries. Fedora's libraries ship stripped anyway.
export NO_STRIP=1 PATCHELF=/usr/bin/patchelf

cargo build --release --locked
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

rm -rf AppDir
install -Dsm755 target/release/inkdown -t AppDir/usr/bin
install -Dm644 assets/inkdown.desktop -t AppDir/usr/share/applications
install -Dm644 assets/logo-128.png AppDir/usr/share/icons/hicolor/128x128/apps/dev.inkdown.Inkdown.png
# GtkSourceView finds its languages and styles through XDG_DATA_DIRS; the host may lack them.
cp -r /usr/share/gtksourceview-5 AppDir/usr/share/

DEPLOY_GTK_VERSION=4 linuxdeploy --appdir AppDir --executable AppDir/usr/bin/inkdown --plugin gtk

# Replace the plugin's hook: its GDK_BACKEND=x11 forces XWayland, and its GSETTINGS_SCHEMA_DIR,
# GTK_PATH and GDK_PIXBUF_* would reach the terminal Inkdown opens for code blocks and break it.
# Bundled schemas and data are found through XDG_DATA_DIRS, with the host's dirs kept after ours;
# images are decoded by the host's glycin loaders (gdk-pixbuf 2.44 bundles no loader modules).
cat > AppDir/apprun-hooks/linuxdeploy-plugin-gtk.sh <<'EOF'
export XDG_DATA_DIRS="$APPDIR/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
EOF

LINUXDEPLOY_OUTPUT_VERSION=$version linuxdeploy --appdir AppDir --output appimage
ls -l "Inkdown-$version-x86_64.AppImage"
