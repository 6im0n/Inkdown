# Inkdown

A fast Markdown viewer and editor for GNOME, written in Rust with GTK 4 and
libadwaita. It renders natively, with no browser engine.

## Build

Needs the development packages for GTK ≥ 4.20, libadwaita ≥ 1.7 and
gtksourceview 5.

```bash
cargo build --release
```

## Install

```bash
cargo install --path .
cp data/inkdown.desktop ~/.local/share/applications/
xdg-mime default inkdown.desktop text/markdown   # optional: make it the default
```

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+1 / Ctrl+2 / Ctrl+3 | Rich / Split / Text view |
| Ctrl+F | Find |
| Ctrl+H | Replace |
| Ctrl+G / Ctrl+Shift+G | Next / previous match |
| Esc | Close search |
| F9 | Outline sidebar |
| Drag across blocks / Ctrl+A, then Ctrl+C | Rich view: copy whole blocks as Markdown |
| Ctrl+O | Open |
| Ctrl+S | Save now |
| Ctrl+W | Close |
| Ctrl+Q | Quit |

Edits are saved automatically shortly after you stop typing.
When the file changes on disk, the view reloads it.
