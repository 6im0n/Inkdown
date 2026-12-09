//! Themes: colour palettes for the rendered Markdown, read from `.theme` key files.
//! Built-in themes live in the repo's `theme/` folder; users add theirs to
//! `~/.config/inkdown/themes/`. See `theme/github.theme` for the format.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

/// Colour keys a theme sets, also exposed to CSS as `var(--KEY)` on `.markdown-page`.
pub const KEYS: [&str; 13] = [
    "fg", "muted", "bg", "border", "code-bg", "inline-code", "row-alt", "link", "note", "tip",
    "important", "warning", "caution",
];

/// The first one is the default and the fallback for keys other themes leave out.
const BUILTIN: [&str; 2] = [include_str!("../theme/github.theme"), include_str!("../theme/sepia.theme")];

#[derive(Clone)]
pub struct Palette {
    colors: HashMap<&'static str, gdk::RGBA>,
    /// GtkSourceView style scheme for code blocks.
    pub code: String,
}

impl Palette {
    /// `key` must be one of `KEYS`.
    pub fn color(&self, key: &str) -> gdk::RGBA {
        self.colors[key]
    }
}

pub struct Theme {
    pub name: String,
    light: Palette,
    dark: Palette,
}

impl Theme {
    pub fn palette(&self, dark: bool) -> &Palette {
        if dark { &self.dark } else { &self.light }
    }

    fn css(&self) -> String {
        let vars = |p: &Palette| KEYS.map(|k| format!("--{k}: {};", p.color(k))).join(" ");
        format!(
            ".markdown-page {{ {} }}\n@media (prefers-color-scheme: dark) {{ .markdown-page {{ {} }} }}\n",
            vars(&self.light),
            vars(&self.dark)
        )
    }
}

fn parse(text: &str, base: Option<&Theme>) -> Result<Theme, String> {
    let kf = glib::KeyFile::new();
    kf.load_from_data(text, glib::KeyFileFlags::NONE).map_err(|e| e.to_string())?;
    let name = kf.string("Theme", "Name").map_err(|_| "[Theme] Name is missing".to_string())?;
    let palette = |group: &str, base: Option<&Palette>| -> Result<Palette, String> {
        let mut colors = HashMap::new();
        for key in KEYS {
            let color = match kf.string(group, key) {
                Ok(v) => gdk::RGBA::parse(v.as_str()).map_err(|_| format!("[{group}] {key}: bad colour “{v}”"))?,
                Err(_) => base.ok_or(format!("[{group}] {key} is missing"))?.color(key),
            };
            colors.insert(key, color);
        }
        let code = match kf.string(group, "code") {
            Ok(v) => v.to_string(),
            Err(_) => base.ok_or(format!("[{group}] code is missing"))?.code.clone(),
        };
        Ok(Palette { colors, code })
    };
    Ok(Theme {
        name: name.to_string(),
        light: palette("Light", base.map(|t| &t.light))?,
        dark: palette("Dark", base.map(|t| &t.dark))?,
    })
}

pub fn user_dir() -> PathBuf {
    glib::user_config_dir().join("inkdown").join("themes")
}

/// Every theme, built-ins first; a user theme with a built-in's name replaces it.
/// Also returns one message per theme file that couldn't be read.
pub fn all() -> (Vec<Rc<Theme>>, Vec<String>) {
    let github = Rc::new(parse(BUILTIN[0], None).expect("built-in theme is valid"));
    let mut themes = vec![github.clone()];
    themes.extend(BUILTIN[1..].iter().map(|t| Rc::new(parse(t, Some(&github)).expect("built-in theme is valid"))));
    let mut errors = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(user_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "theme"))
        .collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| parse(&t, Some(&github))) {
            Ok(theme) => match themes.iter().position(|t| t.name == theme.name) {
                Some(i) => themes[i] = Rc::new(theme),
                None => themes.push(Rc::new(theme)),
            },
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    (themes, errors)
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Theme>>> = const { RefCell::new(None) };
    static PROVIDER: gtk::CssProvider = gtk::CssProvider::new();
}

/// The active theme (GitHub until `set` is called).
pub fn current() -> Rc<Theme> {
    CURRENT.with_borrow_mut(|c| c.get_or_insert_with(|| all().0.remove(0)).clone())
}

/// Activate the theme called `name` (GitHub if there's none), for the CSS and for `current`.
/// Windows still have to re-render.
pub fn set(name: &str) {
    let mut themes = all().0;
    let i = themes.iter().position(|t| t.name == name).unwrap_or(0);
    let theme = themes.swap_remove(i);
    PROVIDER.with(|p| p.load_from_string(&theme.css()));
    CURRENT.with_borrow_mut(|c| *c = Some(theme));
}

/// Register the theme's CSS with the display; call once at startup.
pub fn install(display: &gdk::Display) {
    PROVIDER.with(|p| {
        // An app-made provider ignores the dark scheme unless told; this drives the @media query.
        gtk::Settings::for_display(display)
            .bind_property("gtk-interface-color-scheme", p, "prefers-color-scheme")
            .sync_create()
            .build();
        gtk::style_context_add_provider_for_display(display, p, 700);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_parse_and_fall_back() {
        let github = parse(BUILTIN[0], None).unwrap();
        assert_eq!(github.name, "GitHub");
        assert_eq!(github.palette(true).code, "Adwaita-dark");
        let partial = parse("[Theme]\nName=Mine\n[Light]\nlink=red\n", Some(&github)).unwrap();
        assert_eq!(partial.palette(false).color("link"), gdk::RGBA::RED);
        assert_eq!(partial.palette(false).color("fg"), github.palette(false).color("fg"));
        assert!(parse("[Theme]\nName=Bad\n[Light]\nfg=notacolour\n", Some(&github)).is_err());
        assert!(github.css().contains("--code-bg: rgb(246,248,250);"));
        for t in &BUILTIN[1..] {
            parse(t, Some(&github)).unwrap();
        }
    }
}
