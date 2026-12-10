<p align="center">
  <img src="assets/inkdown-logo-light.svg" width="128" alt="Inkdown logo">
</p>

<h1 align="center">Inkdown</h1>

<p align="center"><b>GNOME-style lightweight Markdown rich viewer</b></p>

A fast Markdown viewer and editor for GNOME, written in Rust with GTK 4 and
libadwaita. It renders natively, with no browser engine.

## Why Inkdown

Markdown is everywhere now, and LLMs write a lot of it for every project: plans, notes,
docs, READMEs. It has to be easy and fast to read. Yet there is still no native,
lightweight app to read and edit it: you end up loading a whole IDE to read one small
Markdown file (or a big one, that depends on you, folks). A big IDE takes RAM and CPU, and
these days those resources matter. Inkdown came from that idea: open a Markdown file, read
it, edit it, and keep your resources for the rest. It is also very snappy: Markdown opens
and renders fast, so reading feels smooth.

- **Light and native.** GTK draws everything; no hungry web browser eating up the little
  RAM you have left.
- **Written in Rust**, on Rust libraries for Markdown parsing and diagrams.
- **Mermaid diagrams**, drawn natively.
- **Autosave and live reload**, with conflict detection when the file is changed somewhere
  else at the same time.
- **Find, and find and replace**, with shortcuts.
- **Tabs**, to keep several Markdown files open at once.
- **Reopens your tabs** from last time, if you want it to.
- **Keyboard first.** Views, tabs, search, outline, saving and preferences all have
  shortcuts: no need for the mouse.

## Install

### Arch Linux

Download `inkdown-<version>-x86_64.pkg.tar.zst` from the
[latest release](https://github.com/6im0n/Inkdown/releases/latest), then:

```bash
sudo pacman -U inkdown-*-x86_64.pkg.tar.zst
```

Or build the package yourself with the PKGBUILD in this repository:

```bash
git clone https://github.com/6im0n/Inkdown && cd Inkdown/packaging/arch
makepkg -si
```

### Fedora

Fedora 43 or newer, from [COPR](https://copr.fedorainfracloud.org/coprs/6im0n/Inkdown/):

```bash
sudo dnf copr enable 6im0n/Inkdown
sudo dnf install inkdown
```

Or download the RPM for your Fedora release (`.fc43`, `.fc44`…) from the
[latest release](https://github.com/6im0n/Inkdown/releases/latest) and run
`sudo dnf install ./inkdown-*.rpm`. It won't update itself: COPR does.

### Ubuntu 26.04+ and Debian testing

Download `inkdown_<version>-1_amd64.deb` from the
[latest release](https://github.com/6im0n/Inkdown/releases/latest), then:

```bash
sudo apt install ./inkdown_*_amd64.deb
```

Debian 13 (stable) is too old: it ships GTK 4.18 and Inkdown needs 4.20.

### Nix

With [flakes](https://wiki.nixos.org/wiki/Flakes) enabled:

```bash
nix run github:6im0n/Inkdown            # try it without installing
nix profile add github:6im0n/Inkdown    # install it
```

On NixOS, add `inputs.inkdown.url = "github:6im0n/Inkdown";` to your flake and
`inputs.inkdown.packages.${pkgs.stdenv.hostPlatform.system}.default` to
`environment.systemPackages`.

### AppImage

For any recent distribution (glibc 2.42 or newer: Fedora 43, Ubuntu 26.04, Debian testing,
Arch, openSUSE Tumbleweed…), download `Inkdown-<version>-x86_64.AppImage` from the
[latest release](https://github.com/6im0n/Inkdown/releases/latest), then:

```bash
chmod +x Inkdown-*-x86_64.AppImage
./Inkdown-*-x86_64.AppImage
```

### From source

[Build a release binary](#build), then install it, so it shows up in the app grid and runs
as `inkdown`:

```bash
sudo install -Dm755 target/release/inkdown /usr/local/bin/inkdown
install -Dm644 assets/inkdown.desktop ~/.local/share/applications/inkdown.desktop
install -Dm644 assets/logo-128.png ~/.local/share/icons/hicolor/128x128/apps/dev.inkdown.Inkdown.png
xdg-mime default inkdown.desktop text/markdown   # optional: open .md files with Inkdown
```

To update, pull the changes, build again, then re-run the first `install` line.

## Usage

```bash
inkdown                # the tabs from last time, or an empty window
inkdown a.md b.md      # each file in its own tab
```

Or open Inkdown from the app grid, or double-click a `.md` file once Inkdown is its default
app. Running `inkdown FILE.md` while Inkdown is already open adds a tab to the open window.

Each tab shows its file in one of three views:

- **Rich** (Ctrl+1): the rendered document, like GitHub shows it.
- **Split** (Ctrl+2): the Markdown source on the left, the rendered document on the right,
  updated as you type.
- **Text** (Ctrl+3): the Markdown source only, with syntax colours.

Edits are saved automatically shortly after you stop typing, and the view reloads when the
file changes on disk.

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

`inkdown --version` and **About Inkdown** in the main menu show the version.

## Build

You need Rust 1.95 or newer and the development files for GTK ≥ 4.20, libadwaita ≥ 1.7
and GtkSourceView 5:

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

### Release

```bash
cargo build --release
./target/release/inkdown FILE.md
```

It takes a few minutes: the release build optimises the whole program at once (LTO) for a
smaller binary. [Install](#from-source) it from there.

### Development

```bash
cargo run -- assets/samples/demo.md   # debug build, much faster to compile
cargo test                            # unit tests
```

`assets/samples/demo.md` shows most of what the renderer handles.
`assets/bench-run.sh` builds with the `bench` feature and measures Inkdown in a headless
session; see [Performance](#performance).

### Versions

The version comes from `Cargo.toml`, and [CHANGELOG.md](CHANGELOG.md) lists what changed in
each one. Every commit that changes the app is a patch version (0.1.1, 0.1.2…): it bumps
`version` in `Cargo.toml`, adds its line to the changelog and is tagged (`git tag v0.1.2`).
Commits that only touch documentation keep the version. A minor version (0.2.0) marks a
bigger step.

## Screenshots

![Rich view with coloured alerts and syntax-coloured code, Sepia theme in light mode](assets/screenshot/rich-view.png)

*Rich view, Sepia theme in light mode: alerts and syntax-coloured code.*

![Split view with tabs, the outline sidebar and Mermaid diagrams, Sepia theme in dark mode](assets/screenshot/split-view.png)

*Split view, Sepia theme in dark mode: tabs, outline sidebar (F9), and Mermaid diagrams
drawn next to their source.*

## Features

### Rendering

[pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) parses the file into
events, and Inkdown turns them straight into GTK text and widgets: no HTML, no web view. It
handles CommonMark plus the GitHub extensions: tables, task lists, strikethrough,
footnotes, alerts (`> [!NOTE]`), YAML front matter, superscript and subscript, local
images, and the HTML that READMEs use to center logos, headings and text. Code blocks get
syntax colours from GtkSourceView; the colours load just after the first frame, so a file
shows up without waiting for them.

The rich view is one continuous page: select across paragraphs, headings, lists and code
like in a browser. Ctrl+C copies the Markdown source of the selection, not the rendered
text. A selection that starts at a heading or code block also copies its `#` or fences.

Preferences (menu button, or Ctrl+,) can switch the rich view to **Blocks**, the older
layout where each element is its own widget and you copy whole blocks. Inkdown builds
only one layout at startup, so the change applies after a restart.

### Mermaid diagrams

A ` ```mermaid ` code block is drawn as a diagram. [merman](https://crates.io/crates/merman)
turns the Mermaid source into SVG, and [resvg](https://github.com/linebender/resvg) draws
that SVG into pixels at your screen's scale, in light or dark colours to match the system.
Both are Rust libraries: no JavaScript, no browser.

### Autosave, live reload and conflicts

Inkdown watches each open file. It remembers the content it last read or wrote, and
compares it with the editor and the disk one second after you stop typing, and whenever the
file changes on disk:

| Editor | Disk | What happens |
| --- | --- | --- |
| unchanged | unchanged | nothing |
| edited | unchanged | your edits are saved |
| unchanged | changed | the new version is loaded, keeping cursor and scroll |
| edited | changed | a banner asks you to choose |

So an LLM agent or another editor can rewrite the file while you read it, and the view
follows. When both sides changed, Inkdown never overwrites either: **Reload** takes the
disk version (Ctrl+Z undoes the reload), and Ctrl+S keeps yours. The same banner shows if
the file is deleted while you have unsaved edits.

Saving writes a temporary file and renames it over the original, so a file is never left
half-written. A tab or window with edits that can't be saved refuses to close until you
choose. The tab title shows • while edits are not yet on disk.

### Find and replace

Ctrl+F finds in every view, Ctrl+H adds the replace field. The search bar floats over the
top-right corner, like in an IDE. Ctrl+G and Ctrl+Shift+G move between matches, Esc closes
the bar from any of its fields.

### Tabs and sessions

Each file opens in its own tab: `inkdown a.md b.md`, the + button, or opening a file while
Inkdown runs. The folder button shows another file in the current tab instead. A file that
is already open just gets its tab selected, so two tabs never save over each other. Drag a
tab out of the window to give it a window of its own, or onto another window's tabs to move
it there. Each tab keeps its own view mode, outline, search and undo history, and its edits
are saved when you close it. **Close All Tabs** in the main menu saves and closes them all.

New tabs open in Rich view; Preferences → **Default View** can make that Split or Text.
When Inkdown starts, it reopens the windows and tabs from last time, each in its view, and
a file you open is added to them. Preferences → **Reopen Tabs from Last Time** turns that
off.

### Outline

F9 shows a sidebar with the document's headings. Click one to jump to it.

### Task lists

Clicking a task list checkbox switches its `[ ]` / `[x]` in the file, and the change is
saved like any other edit (Ctrl+Z in the editor undoes it).

### Running shell code blocks

Code blocks marked `bash`, `sh`, `shell` or `zsh` get a ▶ button. It opens a terminal in
the file's folder with the command typed at the prompt: nothing runs until you press Enter.
A multi-line block is printed first, then Enter runs it and Ctrl+C cancels. Inkdown uses
`$TERMINAL`, or else the first of `ghostty`, `kgx` and `gnome-terminal` it finds.

### Themes

Themes set the colours of the rendered Markdown and of its code blocks. Inkdown ships
with **GitHub** (the default) and **Sepia**, both in [`theme/`](theme). Each theme has a
light and a dark palette, and Inkdown follows the system's dark style. See
[Configuration](#configuration) to make your own.

### Performance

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

## Configuration

Inkdown works without any configuration. Its files follow the XDG directories
(`$XDG_CONFIG_HOME`, `$XDG_STATE_HOME`):

| File | What it holds |
| --- | --- |
| `~/.config/inkdown/settings.ini` | Preferences, written by the Preferences dialog |
| `~/.config/inkdown/themes/*.theme` | Your own themes |
| `~/.local/state/inkdown/session.ini` | The windows and tabs to reopen |

`settings.ini` only exists once you change a preference. You can also edit it by hand:

```ini
[View]
# continuous or blocks
layout=continuous
# the Name= of a theme
theme=GitHub
# view of new tabs: rich, split or text
mode=rich
# reopen the tabs from last time
restore-tabs=true
```

To make your own theme:

```bash
mkdir -p ~/.config/inkdown/themes
cp theme/github.theme ~/.config/inkdown/themes/mine.theme
```

Change `Name=` and any colours, then pick the theme in Preferences. Keys you leave out
fall back to GitHub's, so a theme can be as short as a few lines. `theme/github.theme`
documents every key.

The `TERMINAL` environment variable picks the terminal that the ▶ button opens.

## AI assistance

This project was built with the help of AI: parts of its code were generated by large
language models (LLMs) and other AI tools.

## License

Inkdown is released under the [MIT license](LICENSE).
