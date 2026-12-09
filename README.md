<p align="center">
  <img src="assets/inkdown-logo-light.svg" width="128" alt="Inkdown logo">
</p>

<h1 align="center">Inkdown</h1>

<p align="center"><b>GNOME-style lightweight Markdown rich viewer</b></p>

A fast Markdown viewer and editor for GNOME, written in Rust with GTK 4 and
libadwaita. It renders natively, with no browser engine.

## Install

1. Install Rust 1.95 or newer and the development files for GTK ≥ 4.20,
   libadwaita ≥ 1.7 and GtkSourceView 5:

   ```bash
   # Arch
   sudo pacman -S --needed base-devel rustup gtk4 libadwaita gtksourceview5
   rustup default stable
   # Fedora
   sudo dnf install gcc gtk4-devel libadwaita-devel gtksourceview5-devel
   # Debian / Ubuntu
   sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev
   ```

   On Fedora, Debian and Ubuntu, get Rust from [rustup.rs](https://rustup.rs): the
   distribution's own Rust is often older than 1.95.

2. Build:

   ```bash
   cargo build --release
   ```

   It takes a few minutes: the release build optimises the whole program at once (LTO) for
   a smaller binary. You can already run it with `./target/release/inkdown FILE.md`.

3. Install it, so it shows up in the app grid and runs as `inkdown`:

   ```bash
   sudo install -Dm755 target/release/inkdown /usr/local/bin/inkdown
   install -Dm644 assets/inkdown.desktop ~/.local/share/applications/inkdown.desktop
   install -Dm644 assets/logo-128.png ~/.local/share/icons/hicolor/128x128/apps/dev.inkdown.Inkdown.png
   xdg-mime default inkdown.desktop text/markdown   # optional: open .md files with Inkdown
   ```

To update, pull the changes, build again (step 2), then re-run the first `install` line.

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
| Ctrl+O | Open a file in this tab (folder button) |
| Ctrl+T | Open files in new tabs (+ button) |
| Ctrl+S | Save now |
| Ctrl+W | Close tab |
| Ctrl+Tab / Ctrl+PgUp / Ctrl+PgDn / Alt+1…9 | Switch tabs |
| Ctrl+Q | Quit |

Edits are saved automatically shortly after you stop typing.
When the file changes on disk, the view reloads it.

## Tabs

Each file opens in its own tab: `inkdown a.md b.md`, the + button, or opening a file while
Inkdown runs. The folder button shows another file in the current tab instead. A file that
is already open just gets its tab selected. Drag a tab out of the window
to give it a window of its own, or onto another window's tabs to move it there. Each tab
keeps its own view mode, outline, search and undo history, and its edits are saved when
you close it. New tabs open in Rich view; Preferences → **Default View** can make that
Split or Text. When Inkdown starts, it reopens the tabs from last time, and a file you open
is added to them; Preferences → **Reopen Tabs from Last Time** turns that off.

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

## Performance

`assets/bench-run.sh` measures startup, rendering, typing, scrolling, RAM, CPU and GPU in
a hidden headless GNOME session (nothing opens on screen). It needs `mutter`, and uses
`nvidia-smi` for GPU numbers when present. Run `GSK_RENDERER=cairo assets/bench-run.sh` to
compare with CPU rendering.

Results on a Ryzen 7 3700X with an RTX 3080 (Vulkan renderer). The small file is
`assets/samples/demo.md` (147 lines); the big file is 35 copies of it (5,145 lines):

| | small | big |
|---|---:|---:|
| Startup to first frame | 0.61 s | 0.87 s |
| Full render (open, theme change) | 19 ms | 190 ms |
| Keystroke in Split mode: render + paint | 0.7 ms | 3.8 ms |
| CPU per keystroke | 1.6 ms | 8.0 ms |
| Idle CPU | 0.05 % | 0.06 % |
| RAM (PSS) after opening | 90 MiB | 107 MiB |
| GPU memory | 22 MiB | 22 MiB |

Syntax colours of code blocks and of the editor load just after the first frame, since
compiling a language's rules costs 5–70 ms. Each run starts a fresh session, which adds
about 0.25 s to startup that a normal desktop session doesn't pay.

For comparison, GNOME Text Editor on the same files uses 69 MiB (PSS) and 30 MiB of GPU
memory. The Blocks layout costs more on big files: 63 ms of paint per keystroke and 170 MiB.
Rendering on the CPU (`GSK_RENDERER=cairo`) saves about 38 MiB, but scrolling a big file
then costs 64 ms of CPU per frame instead of 7 ms.

## Releases

`inkdown --version` and **About Inkdown** in the main menu show the version, which comes
from `Cargo.toml`. [CHANGELOG.md](CHANGELOG.md) lists what changed in each version. Every
commit that changes the app is a patch version (0.1.1, 0.1.2…): it bumps `version` in
`Cargo.toml`, adds its line to the changelog and is tagged (`git tag v0.1.2`). Commits that
only touch documentation keep the version. A minor version (0.2.0) marks a bigger step.

## AI assistance

This project was built with the help of AI: parts of its code were generated by large
language models (LLMs) and other AI tools.
