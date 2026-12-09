# Changelog

Versions follow [semantic versioning](https://semver.org). While the version starts with
0, any release may change behaviour.

## 0.1.8 – 2026-12-09

- Mouse-wheel scrolling glides to its target with a light ease-out instead of jumping, in the
  rich view and the editor. Touchpads keep GTK's own kinetic scrolling.

## 0.1.7 – 2026-12-09

- MIT license.
- Arch Linux package: a PKGBUILD in `packaging/arch`, and each published GitHub release
  gets the built `.pkg.tar.zst` attached.
- Fedora package: a spec in `packaging/fedora`, built on COPR (`6im0n/Inkdown`) for each
  published GitHub release.
- Ubuntu 26.04+ / Debian testing package: each published GitHub release gets a `.deb`
  (built with `cargo deb`).
- Nix flake: `nix run github:6im0n/Inkdown`. `packaging/nixpkgs` holds the package and the
  steps to submit it to nixpkgs.

## 0.1.6 – 2026-12-09

- Inkdown reopens the windows and tabs from last time, with their views; a file you open at start is added to them. Preferences → Reopen Tabs from Last Time turns it off.

## 0.1.4 – 2026-12-09

- Ctrl+1/2/3 switch views on every keyboard layout (AZERTY, QWERTZ…) and from the numpad.

## 0.1.3 – 2026-12-09

- Close All Tabs in the main menu: saves and closes every tab, keeping the window on an empty tab.

## 0.1.2 – 2026-12-09

- Esc closes find and replace from any of its fields or buttons, not only the Find field.

## 0.1.1 – 2026-12-09

- About: link to the GitHub repository instead of a Details page.
- Every commit is now a patch version.

## 0.1.0 – 2026-12-09

First release.

- Rich, Split and Text views (Ctrl+1/2/3), with a GitHub-style rich view and syntax-coloured code.
- Mermaid diagrams drawn natively, with no browser engine.
- ▶ button on shell code blocks to run them in a terminal.
- Autosave, live reload when another program changes the file, and a guard against
  overwriting those changes.
- Outline sidebar (F9), and find and replace in every view (Ctrl+F, Ctrl+H).
- Tabs: open several files, drag a tab out to a new window.
- Clickable task list checkboxes that edit the file.
- README-style HTML: centered logos, headings and text.
- Preferences: default view for new tabs, continuous or blocks layout, themes.
- About dialog and `inkdown --version`.
