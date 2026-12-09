//! Markdown → GTK widget tree (GitHub look), with per-block widget reuse.
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;

/// What the renderer needs from the window.
pub struct Env {
    /// Folder of the open .md file, for relative image paths.
    pub base_dir: Option<PathBuf>,
    pub dark: bool,
    /// Window scale factor, for crisp Mermaid rasters.
    pub scale: i32,
    /// ▶ clicked on a shell code block; gets the block's code.
    pub on_run: Rc<dyn Fn(&str)>,
    /// A link was activated; gets the raw href (e.g. "#install", "https://…", "docs/a.md").
    pub on_link: Rc<dyn Fn(&str)>,
}

pub struct Heading {
    pub level: u8,
    pub text: String,
    /// GitHub-style anchor, deduplicated ("intro", "intro-1", …).
    pub slug: String,
    /// Byte offset in the source of the block holding this heading.
    pub offset: usize,
    pub widget: gtk::Widget,
}

#[derive(Default)]
pub struct Renderer {
    /// Source byte range of each top-level block; `target`'s children match it 1:1, in order.
    pub blocks: Vec<Range<usize>>,
    pub headings: Vec<Heading>,
}

impl Renderer {
    /// Render `src` into `target` (a vertical Box), rebuilding only blocks whose text changed.
    pub fn render(&mut self, _src: &str, _target: &gtk::Box, _env: &Env) {
        todo!()
    }

    /// Drop every cache (theme or scale changed); the next render rebuilds everything.
    pub fn reset(&mut self) {
        todo!()
    }
}

/// GitHub heading anchor: lowercase, spaces → '-', punctuation removed (keeps '-' and '_').
pub fn slug(_text: &str) -> String {
    todo!()
}

#[allow(dead_code)]
fn _uses(_: &gtk::Box) {
    let _ = gtk::Box::default().first_child();
}
