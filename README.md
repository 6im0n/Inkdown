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
| Select, then Ctrl+C | Rich view: copy the Markdown behind the selection |
| Ctrl+, | Preferences |
| Ctrl+O / Ctrl+T | Open files in new tabs |
| Ctrl+S | Save now |
| Ctrl+W | Close tab |
| Ctrl+Tab / Ctrl+PgUp / Ctrl+PgDn / Alt+1…9 | Switch tabs |
| Ctrl+Q | Quit |

Edits are saved automatically shortly after you stop typing.
When the file changes on disk, the view reloads it.

## Tabs

Each file opens in its own tab: `inkdown a.md b.md`, the + button, or opening a file while
Inkdown runs. A file that is already open just gets selected. Drag a tab out of the window
to give it a window of its own, or onto another window's tabs to move it there. Each tab
keeps its own view mode, outline, search and undo history, and its edits are saved when
you close it.

## Rich view

The rich view is one continuous page: select across paragraphs, headings, lists and code
like in a browser. Ctrl+C copies the Markdown source of the selection, not the rendered
text. A selection that starts at a heading or code block also copies its `#` or fences.

Clicking a task list checkbox switches its `[ ]` / `[x]` in the file, and the change is
saved like any other edit (Ctrl+Z in the editor undoes it).

Preferences (menu button, or Ctrl+,) can switch the rich view to **Blocks**, the older
layout where each element is its own widget and you copy whole blocks. Inkdown builds
only one layout at startup, so the change applies after a restart.

## Themes

Themes set the colours of the rendered Markdown and of its code blocks. Inkdown ships
with **GitHub** (the default) and **Sepia**, both in [`theme/`](theme). Each theme has a
light and a dark palette, and Inkdown follows the system's dark style.

To make your own:

```bash
mkdir -p ~/.config/inkdown/themes
cp theme/github.theme ~/.config/inkdown/themes/mine.theme
```

Change `Name=` and any colours, then pick the theme in Preferences. Keys you leave out
fall back to GitHub's, so a theme can be as short as a few lines. `theme/github.theme`
documents every key.
