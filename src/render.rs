//! Markdown → GTK widget tree (GitHub look), with per-block widget reuse.
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib, pango};
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd,
};
use sourceview5::prelude::*;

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
    /// A task checkbox was clicked; gets the source byte offset of its `[ ]`/`[x]`.
    pub on_task: Rc<dyn Fn(usize)>,
}

#[derive(Clone)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// GitHub-style anchor, deduplicated ("intro", "intro-1", …).
    pub slug: String,
    /// Byte offset in the source of the block holding this heading.
    pub offset: usize,
    /// The heading's label (block layout only).
    pub widget: Option<gtk::Widget>,
}

#[derive(Default)]
pub struct Renderer {
    /// Source byte range of each top-level block; `target`'s children match it 1:1, in order.
    pub blocks: Vec<Range<usize>>,
    pub headings: Vec<Heading>,
    /// Built blocks by source hash; a Vec because identical blocks can repeat.
    cache: HashMap<u64, Vec<CachedBlock>>,
    /// Mermaid rasters by source hash: rasterizing costs tens of ms.
    textures: HashMap<u64, gdk::Texture>,
}

struct CachedBlock {
    widget: gtk::Widget,
    /// (level, text, label) of each heading inside the block.
    headings: Vec<(u8, String, gtk::Widget)>,
    /// Source byte where the block starts now, read by its task checkboxes.
    start: Rc<Cell<usize>>,
}

impl Renderer {
    /// Render `src` into `target` (a vertical Box), rebuilding only blocks whose text changed.
    pub fn render(&mut self, src: &str, target: &gtk::Box, env: &Env) {
        let events: Vec<_> = Parser::new_ext(src, options()).into_offset_iter().collect();
        // shortcut: reference links/footnote numbering defined in another block don't refresh a cached block until it changes; reset() on open fixes it.
        let mut old = std::mem::take(&mut self.cache);
        let mut slugs = HashSet::new();
        let mut widgets = Vec::new();
        self.blocks.clear();
        self.headings.clear();
        for (evs, range) in split_blocks(&events) {
            let key = hash(&src[range.clone()]);
            let block = match old.get_mut(&key).and_then(Vec::pop) {
                Some(block) => block,
                None => build(&events[evs], env, &mut self.textures),
            };
            block.start.set(range.start);
            for (level, text, widget) in &block.headings {
                self.headings.push(Heading {
                    level: *level,
                    text: text.clone(),
                    slug: unique(&mut slugs, slug(text)),
                    offset: range.start,
                    widget: Some(widget.clone()),
                });
            }
            widgets.push(block.widget.clone());
            self.cache.entry(key).or_default().push(block);
            self.blocks.push(range);
        }
        // pop() takes from the back: reverse so duplicates come back in document order.
        self.cache.values_mut().for_each(|v| v.reverse());
        sync_children(target, &widgets);
    }

    /// Drop every cache (theme or scale changed); the next render rebuilds everything.
    pub fn reset(&mut self) {
        self.cache.clear();
        self.textures.clear();
    }
}

/// GitHub heading anchor: lowercase, spaces → '-', punctuation removed (keeps '-' and '_').
pub fn slug(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// Appends -1, -2, … until the slug is unused, like GitHub.
pub(crate) fn unique(seen: &mut HashSet<String>, base: String) -> String {
    let mut s = base.clone();
    let mut n = 0;
    while !seen.insert(s.clone()) {
        n += 1;
        s = format!("{base}-{n}");
    }
    s
}

pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_SUPERSCRIPT
        | Options::ENABLE_SUBSCRIPT
}

pub(crate) fn hash(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Groups events into top-level blocks: (event index range, source byte range).
pub(crate) fn split_blocks(events: &[(Event, Range<usize>)]) -> Vec<(Range<usize>, Range<usize>)> {
    let mut blocks = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, (event, _)) in events.iter().enumerate() {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        // A depth-0 event that isn't a Start/End pair (a Rule) is a block on its own.
        if depth == 0 {
            blocks.push((start..i + 1, events[start].1.clone()));
            start = i + 1;
        }
    }
    blocks
}

/// Makes `target`'s children equal `widgets`, touching only what moved.
fn sync_children(target: &gtk::Box, widgets: &[gtk::Widget]) {
    let mut current = Vec::new();
    let mut child = target.first_child();
    while let Some(w) = child {
        child = w.next_sibling();
        current.push(w);
    }
    if current == widgets {
        return;
    }
    let keep: HashSet<&gtk::Widget> = widgets.iter().collect();
    for w in current.iter().filter(|w| !keep.contains(w)) {
        target.remove(w);
    }
    let mut prev: Option<&gtk::Widget> = None;
    for w in widgets {
        if w.parent().is_none() {
            target.insert_child_after(w, prev);
        } else if w.prev_sibling().as_ref() != prev {
            target.reorder_child_after(w, prev);
        }
        prev = Some(w);
    }
}

/// Widgets for one element's events (a table or a diagram, embedded by the continuous view).
pub(crate) fn build_widget(
    events: &[(Event, Range<usize>)],
    env: &Env,
    textures: &mut HashMap<u64, gdk::Texture>,
) -> gtk::Widget {
    build(events, env, textures).widget
}

fn build(
    events: &[(Event, Range<usize>)],
    env: &Env,
    textures: &mut HashMap<u64, gdk::Texture>,
) -> CachedBlock {
    let block = vbox("block", 8);
    let base = events.first().map_or(0, |(_, r)| r.start);
    let mut b = Builder {
        env,
        start: Rc::new(Cell::new(base)),
        base,
        textures,
        stack: vec![block.clone()],
        markup: String::new(),
        plain: String::new(),
        pictures: Vec::new(),
        alt: String::new(),
        skip_alt: false,
        in_link: false,
        html: String::new(),
        code: None,
        lists: Vec::new(),
        marker: None,
        table: None,
        headings: Vec::new(),
    };
    for (event, range) in events {
        b.event(event, range);
    }
    b.flush("p");
    // Blocks that render nothing (e.g. an HTML comment) shouldn't add a gap.
    block.set_visible(block.first_child().is_some());
    CachedBlock { widget: block.upcast(), headings: b.headings, start: b.start }
}

struct Table {
    grid: gtk::Grid,
    aligns: Vec<Alignment>,
    row: i32,
    col: usize,
}

/// Turns one block's events into widgets.
struct Builder<'a> {
    env: &'a Env,
    start: Rc<Cell<usize>>,
    /// Source byte where the block started when built; task offsets are relative to it.
    base: usize,
    textures: &'a mut HashMap<u64, gdk::Texture>,
    /// Containers; the last one receives new widgets.
    stack: Vec<gtk::Box>,
    /// Pending inline Pango markup and its plain text.
    markup: String,
    plain: String,
    /// Local images, appended after the pending text so the markup stays balanced.
    pictures: Vec<gtk::Picture>,
    alt: String,
    skip_alt: bool,
    in_link: bool,
    html: String,
    /// (info string, code) while inside a code or metadata block.
    code: Option<(String, String)>,
    /// Next number per open list; None for bullets.
    lists: Vec<Option<u64>>,
    /// The latest item's row and marker, swapped for a checkbox on a task marker.
    marker: Option<(gtk::Box, gtk::Label)>,
    table: Option<Table>,
    headings: Vec<(u8, String, gtk::Widget)>,
}

impl Builder<'_> {
    fn event(&mut self, event: &Event, range: &Range<usize>) {
        if self.skip_alt && !matches!(event, Event::End(TagEnd::Image)) {
            if let Event::Text(t) = event {
                self.alt.push_str(t);
            }
            return;
        }
        if let Some((_, code)) = &mut self.code
            && let Event::Text(t) = event
        {
            code.push_str(t);
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(end) => self.end(end),
            Event::Text(t) => self.text(t),
            Event::Code(t) => {
                self.markup.push_str(&format!(
                    "<span font_family=\"monospace\" bgcolor=\"#818b98\" bgalpha=\"20%\">{}</span>",
                    glib::markup_escape_text(t)
                ));
                self.plain.push_str(t);
            }
            Event::Html(t) => self.html.push_str(t),
            Event::InlineHtml(t) => {
                if is_br(t) {
                    self.text("\n");
                }
            }
            Event::FootnoteReference(l) => {
                self.markup.push_str("<sup>");
                self.text(&format!("[{l}]"));
                self.markup.push_str("</sup>");
            }
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                let hr = gtk::Separator::new(gtk::Orientation::Horizontal);
                hr.add_css_class("hr");
                self.append(&hr);
            }
            Event::TaskListMarker(checked) => {
                if let Some((row, marker)) = self.marker.take() {
                    let check = task_check(*checked, &self.start, range.start - self.base, self.env);
                    check.set_valign(gtk::Align::Start);
                    row.remove(&marker);
                    row.prepend(&check);
                }
            }
            Event::InlineMath(_) | Event::DisplayMath(_) => {} // math isn't enabled
        }
    }

    fn start(&mut self, tag: &Tag) {
        let inline = matches!(
            tag,
            Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Superscript
                | Tag::Subscript
                | Tag::Link { .. }
                | Tag::Image { .. }
        );
        // Tight list items hold bare text, so close it before any nested block.
        if !inline {
            self.flush("p");
        }
        match tag {
            Tag::Emphasis => self.markup.push_str("<i>"),
            Tag::Strong => self.markup.push_str("<b>"),
            Tag::Strikethrough => self.markup.push_str("<s>"),
            Tag::Superscript => self.markup.push_str("<sup>"),
            Tag::Subscript => self.markup.push_str("<sub>"),
            Tag::Link { link_type, dest_url, .. } => {
                let href = match link_type {
                    LinkType::Email => format!("mailto:{dest_url}"),
                    _ => dest_url.to_string(),
                };
                self.open_link(&href);
                self.in_link = true;
            }
            Tag::Image { dest_url, .. } => {
                match local_picture(self.env, dest_url, None) {
                    Some(picture) => {
                        picture.set_halign(gtk::Align::Start);
                        self.pictures.push(picture);
                        self.skip_alt = true;
                    }
                    // Links can't nest: inside one, the alt text just joins it.
                    None if !self.in_link => self.open_link(dest_url),
                    None => {}
                }
            }
            Tag::BlockQuote(None) => self.push(vbox("blockquote", 8)),
            Tag::BlockQuote(Some(kind)) => {
                let (name, title) = match kind {
                    BlockQuoteKind::Note => ("note", "Note"),
                    BlockQuoteKind::Tip => ("tip", "Tip"),
                    BlockQuoteKind::Important => ("important", "Important"),
                    BlockQuoteKind::Warning => ("warning", "Warning"),
                    BlockQuoteKind::Caution => ("caution", "Caution"),
                };
                let alert = vbox(&format!("alert alert-{name}"), 8);
                let label = gtk::Label::new(Some(title));
                label.add_css_class("alert-title");
                label.set_xalign(0.0);
                alert.append(&label);
                self.push(alert);
            }
            Tag::CodeBlock(kind) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((info, String::new()));
            }
            Tag::MetadataBlock(_) => self.code = Some(("yaml".into(), String::new())),
            Tag::List(start) => {
                self.lists.push(*start);
                self.push(vbox("list", 4));
            }
            Tag::Item => {
                let text = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "•".into(),
                };
                let marker = gtk::Label::new(Some(&text));
                marker.add_css_class("marker");
                marker.set_xalign(0.0);
                marker.set_valign(gtk::Align::Start);
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                row.append(&marker);
                let content = vbox("", 4);
                content.set_hexpand(true);
                row.append(&content);
                self.append(&row);
                self.stack.push(content);
                self.marker = Some((row, marker));
            }
            Tag::FootnoteDefinition(label) => {
                self.push(vbox("footnote", 8));
                self.text(&format!("[{label}]"));
                self.flush("");
            }
            Tag::Table(aligns) => {
                let grid = gtk::Grid::builder().halign(gtk::Align::Start).build();
                grid.add_css_class("md-table");
                let scroll = scroller(&grid);
                scroll.set_propagate_natural_width(true);
                self.append(&scroll);
                self.table = Some(Table { grid, aligns: aligns.clone(), row: 0, col: 0 });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.col = 0;
                }
            }
            Tag::Paragraph | Tag::Heading { .. } | Tag::HtmlBlock | Tag::TableCell => {}
            Tag::DefinitionList | Tag::DefinitionListTitle | Tag::DefinitionListDefinition => {}
        }
    }

    fn end(&mut self, end: &TagEnd) {
        match end {
            TagEnd::Emphasis => self.markup.push_str("</i>"),
            TagEnd::Strong => self.markup.push_str("</b>"),
            TagEnd::Strikethrough => self.markup.push_str("</s>"),
            TagEnd::Superscript => self.markup.push_str("</sup>"),
            TagEnd::Subscript => self.markup.push_str("</sub>"),
            TagEnd::Link => {
                self.markup.push_str("</a>");
                self.in_link = false;
            }
            TagEnd::Image => {
                if std::mem::take(&mut self.skip_alt) {
                    let alt = std::mem::take(&mut self.alt);
                    if let Some(p) = self.pictures.last() {
                        p.set_alternative_text(Some(&alt));
                    }
                } else if !self.in_link {
                    self.markup.push_str("</a>");
                }
            }
            TagEnd::Paragraph => {
                self.flush("p");
            }
            TagEnd::Heading(level) => {
                let level = *level as u8;
                let text = self.plain.trim().to_string();
                if let Some(label) = self.flush(&format!("heading h{level}")) {
                    self.headings.push((level, text, label.upcast()));
                }
            }
            TagEnd::Item => {
                self.flush("p");
                self.stack.pop();
            }
            TagEnd::List(_) => {
                self.lists.pop();
                self.stack.pop();
            }
            TagEnd::BlockQuote(_) | TagEnd::FootnoteDefinition => {
                self.stack.pop();
            }
            TagEnd::CodeBlock | TagEnd::MetadataBlock(_) => {
                if let Some((info, code)) = self.code.take() {
                    self.code_block(&info, &code);
                }
            }
            TagEnd::HtmlBlock => {
                // shortcut: only README idioms of raw HTML are drawn (see Html); other tags show as text.
                let html = parse_html(&std::mem::take(&mut self.html));
                let align = if html.center { gtk::Align::Center } else { gtk::Align::Start };
                for (src, width) in &html.images {
                    if let Some(picture) = local_picture(self.env, src, *width) {
                        picture.set_halign(align);
                        self.append(&picture);
                    }
                }
                self.text(&html.text);
                let class = html.heading.map_or("p".to_string(), |l| format!("heading h{l}"));
                if let Some(label) = self.flush(&class) {
                    if html.center {
                        label.set_xalign(0.5);
                        label.set_justify(gtk::Justification::Center);
                    }
                    if let Some(level) = html.heading {
                        self.headings.push((level, html.text.clone(), label.upcast()));
                    }
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(t) = &mut self.table {
                    t.row += 1;
                }
            }
            TagEnd::TableCell => {
                let markup = std::mem::take(&mut self.markup);
                self.plain.clear();
                if let Some(t) = &mut self.table {
                    let class = match t.row {
                        0 => "cell th",
                        r if r % 2 == 0 => "cell td odd",
                        _ => "cell td",
                    };
                    let cell = label(&markup, class, &self.env.on_link);
                    // Wrapping inside a horizontal scroller makes GTK size rows for the narrowest
                    // width (very tall); wide tables scroll instead.
                    cell.set_wrap(false);
                    cell.set_xalign(match t.aligns.get(t.col) {
                        Some(Alignment::Center) => 0.5,
                        Some(Alignment::Right) => 1.0,
                        _ => 0.0,
                    });
                    t.grid.attach(&cell, t.col as i32, t.row, 1, 1);
                    t.col += 1;
                }
            }
            TagEnd::Table => self.table = None,
            TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition => {}
        }
    }

    fn text(&mut self, t: &str) {
        self.markup.push_str(&glib::markup_escape_text(t));
        self.plain.push_str(t);
    }

    fn open_link(&mut self, href: &str) {
        self.markup.push_str(&format!("<a href=\"{}\">", glib::markup_escape_text(href)));
    }

    fn append(&self, widget: &impl IsA<gtk::Widget>) {
        self.stack.last().expect("block box").append(widget);
    }

    fn push(&mut self, container: gtk::Box) {
        self.append(&container);
        self.stack.push(container);
    }

    /// Turns pending inline markup into a Label, then appends pending images.
    fn flush(&mut self, class: &str) -> Option<gtk::Label> {
        let markup = std::mem::take(&mut self.markup);
        let visible = !std::mem::take(&mut self.plain).trim().is_empty();
        let label = visible.then(|| label(&markup, class, &self.env.on_link));
        if let Some(l) = &label {
            self.append(l);
        }
        for p in std::mem::take(&mut self.pictures) {
            self.append(&p);
        }
        label
    }

    fn code_block(&mut self, info: &str, code: &str) {
        let lang = info.split_whitespace().next().unwrap_or("");
        let code = code.strip_suffix('\n').unwrap_or(code);
        let error = match lang {
            "mermaid" => match self.mermaid(code) {
                Ok(diagram) => return self.append(&diagram),
                Err(e) => Some(e),
            },
            _ => None,
        };
        self.append(&code_view(lang, code, self.env));
        if let Some(e) = error {
            self.append(&label(&glib::markup_escape_text(&e), "error", &self.env.on_link));
        }
    }

    fn mermaid(&mut self, code: &str) -> Result<adw::Clamp, String> {
        let scale = self.env.scale.max(1);
        let key = hash(code);
        let texture = match self.textures.get(&key) {
            Some(t) => t.clone(),
            None => {
                let (w, h, px) = crate::mermaid::render_rgba(code, self.env.dark, scale as f32)?;
                let t = gdk::MemoryTexture::new(
                    w as i32,
                    h as i32,
                    gdk::MemoryFormat::R8g8b8a8Premultiplied,
                    &glib::Bytes::from_owned(px),
                    w as usize * 4,
                )
                .upcast::<gdk::Texture>();
                self.textures.insert(key, t.clone());
                t
            }
        };
        let picture = gtk::Picture::builder()
            .paintable(&texture)
            .can_shrink(true)
            .content_fit(gtk::ContentFit::ScaleDown)
            .build();
        // The raster is `scale`× too big: cap it at its logical width, still shrinking when narrow.
        let width = texture.width() / scale;
        let clamp = adw::Clamp::builder()
            .maximum_size(width)
            .tightening_threshold(width)
            .child(&picture)
            .build();
        clamp.add_css_class("mermaid");
        Ok(clamp)
    }
}

fn vbox(class: &str, spacing: i32) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, spacing);
    class.split_whitespace().for_each(|c| b.add_css_class(c));
    b
}

/// A task list checkbox; a click asks the window to flip the marker `rel` bytes into the
/// block, which starts at `start` in the current source.
pub(crate) fn task_check(done: bool, start: &Rc<Cell<usize>>, rel: usize, env: &Env) -> gtk::CheckButton {
    // No focus on click: the toggle re-renders the block, and a focused widget that is
    // removed leaves GTK holding a stale focus pointer.
    let check = gtk::CheckButton::builder().active(done).focus_on_click(false).build();
    check.add_css_class("task");
    let (start, on_task) = (start.clone(), env.on_task.clone());
    check.connect_toggled(move |_| on_task(start.get() + rel));
    check
}

fn label(markup: &str, class: &str, on_link: &Rc<dyn Fn(&str)>) -> gtk::Label {
    let l = gtk::Label::builder()
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.0)
        .selectable(true)
        .build();
    l.set_markup(markup);
    class.split_whitespace().for_each(|c| l.add_css_class(c));
    let on_link = on_link.clone();
    l.connect_activate_link(move |_, uri| {
        on_link(uri);
        glib::Propagation::Stop
    });
    l
}

fn scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(child)
        .build()
}

fn code_view(lang: &str, code: &str, env: &Env) -> gtk::Overlay {
    let buffer = sourceview5::Buffer::new(None);
    buffer.set_text(code);
    let languages = sourceview5::LanguageManager::default();
    let id = lang_id(lang);
    let language = languages
        .language(&id)
        .or_else(|| languages.guess_language(Some(format!("x.{id}")), None));
    buffer.set_language(language.as_ref());
    let scheme = crate::theme::current().palette(env.dark).code.clone();
    buffer.set_style_scheme(sourceview5::StyleSchemeManager::default().scheme(&scheme).as_ref());
    let view = sourceview5::View::builder()
        .buffer(&buffer)
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::None)
        .left_margin(16)
        .right_margin(16)
        .top_margin(12)
        .bottom_margin(12)
        .build();
    let overlay = gtk::Overlay::builder().child(&scroller(&view)).build();
    overlay.add_css_class("code-block");
    if matches!(lang.to_ascii_lowercase().as_str(), "bash" | "sh" | "shell" | "zsh") {
        let run = gtk::Button::builder()
            .icon_name("media-playback-start-symbolic")
            .tooltip_text("Run in terminal")
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(8)
            .margin_end(8)
            .build();
        run.add_css_class("run-button");
        run.add_css_class("circular");
        let (on_run, code) = (env.on_run.clone(), code.to_string());
        run.connect_clicked(move |_| on_run(&code));
        overlay.add_overlay(&run);
    }
    overlay
}

/// Fence info word → GtkSourceView language id.
pub(crate) fn lang_id(lang: &str) -> String {
    let lang = lang.to_ascii_lowercase();
    match lang.as_str() {
        "py" | "python" => "python3",
        "sh" | "bash" | "shell" | "zsh" | "console" => "sh",
        "js" | "javascript" => "js",
        "ts" => "typescript",
        "yml" => "yaml",
        "rs" => "rust",
        "c++" => "cpp",
        "md" => "markdown",
        _ => return lang,
    }
    .into()
}

pub(crate) fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

pub(crate) fn is_br(tag: &str) -> bool {
    tag.trim_start_matches('<').trim_end_matches(['>', '/']).trim().eq_ignore_ascii_case("br")
}

/// What the rich view draws of a raw HTML block: the GitHub README idioms (`align="center"`,
/// `<h1>`…`<h6>`, `<img src width>`) and the text. Other markup is dropped.
#[derive(Debug, PartialEq)]
pub(crate) struct Html {
    pub center: bool,
    pub heading: Option<u8>,
    /// (src, width in px) of each image.
    pub images: Vec<(String, Option<i32>)>,
    pub text: String,
}

pub(crate) fn parse_html(html: &str) -> Html {
    let mut out = Html { center: false, heading: None, images: Vec::new(), text: strip_html(html) };
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        let Some(len) = rest[open..].find('>') else { break };
        let tag = &rest[open + 1..open + len];
        rest = &rest[open + len + 1..];
        let name = tag.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("").to_ascii_lowercase();
        out.center |= attr(tag, "align").is_some_and(|a| a.eq_ignore_ascii_case("center"));
        if name == "img"
            && let Some(src) = attr(tag, "src")
        {
            out.images.push((src, attr(tag, "width").and_then(|w| w.trim_end_matches("px").parse().ok())));
        } else if out.heading.is_none() && name.len() == 2 && name.starts_with('h') {
            out.heading = name[1..].parse().ok().filter(|l| (1..=6).contains(l));
        }
    }
    out
}

/// The value of attribute `name` inside a tag (`img src="a.png" width=128`).
fn attr(tag: &str, name: &str) -> Option<String> {
    // ASCII lowercasing keeps byte offsets, so positions found in `lower` index `tag`.
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let after = lower[from..].trim_start();
        if !lower[..at].ends_with(char::is_whitespace) || !after.starts_with('=') {
            continue;
        }
        let value = tag[tag.len() - after.len() + 1..].trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or("").to_string(),
            _ => value.split_whitespace().next().unwrap_or("").trim_end_matches('/').to_string(),
        });
    }
    None
}

/// A local image, `src` relative to the document; `width` (px) fixes its size.
pub(crate) fn local_picture(env: &Env, src: &str, width: Option<i32>) -> Option<gtk::Picture> {
    let path = env.base_dir.as_ref()?.join(src);
    if has_scheme(src) || !path.is_file() {
        return None;
    }
    let picture = gtk::Picture::for_filename(&path);
    picture.set_can_shrink(true);
    picture.set_content_fit(gtk::ContentFit::ScaleDown);
    let ratio = picture.paintable().map_or(0.0, |p| p.intrinsic_aspect_ratio());
    if let Some(w) = width
        && ratio > 0.0
    {
        picture.set_size_request(w, (f64::from(w) / ratio).round() as i32);
    }
    Some(picture)
}

/// Raw HTML block → its text: `<br>` becomes a newline, other tags go, blank lines go.
pub(crate) fn strip_html(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else { break };
        text.push_str(&rest[..open]);
        if is_br(&rest[open..=open + close]) {
            text.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(src: &str) -> Vec<&str> {
        let events: Vec<_> = Parser::new_ext(src, options()).into_offset_iter().collect();
        split_blocks(&events).into_iter().map(|(_, r)| src[r].trim_end()).collect()
    }

    #[test]
    fn reads_readme_html() {
        let logo = parse_html("<p align=\"center\">\n  <img src=\"assets/logo.svg\" width=\"128\" alt=\"Logo\">\n</p>\n");
        assert_eq!(
            logo,
            Html { center: true, heading: None, images: vec![("assets/logo.svg".into(), Some(128))], text: String::new() }
        );
        let title = parse_html("<h1 ALIGN=center>Inkdown</h1>");
        assert_eq!((title.center, title.heading, title.text.as_str()), (true, Some(1), "Inkdown"));
        // Unquoted values, `px`, and attribute names inside other words.
        let img = parse_html("<img data-src=x.png src=a/b.png width=64px/>");
        assert_eq!(img.images, vec![("a/b.png".into(), Some(64))]);
        let plain = parse_html("<details><summary>More</summary>text</details>");
        assert_eq!((plain.center, plain.heading, plain.images.len()), (false, None, 0));
    }

    #[test]
    fn splits_top_level_blocks() {
        let src = "# Title\n\nOne\nstill one\n\n- a\n  - nested\n\n    more\n- b\n\n---\n\n> q\n\n```sh\nls\n```\n";
        assert_eq!(
            blocks(src),
            ["# Title", "One\nstill one", "- a\n  - nested\n\n    more\n- b", "---", "> q", "```sh\nls\n```"]
        );
        assert_eq!(blocks("---\n"), ["---"]);
    }

    #[test]
    fn event_ranges_cover_each_block() {
        let src = "a\n\n***\n\nb\n";
        let events: Vec<_> = Parser::new_ext(src, options()).into_offset_iter().collect();
        let split = split_blocks(&events);
        assert_eq!(split.len(), 3);
        assert_eq!(split.last().unwrap().0.end, events.len());
        assert!(matches!(events[split[1].0.start].0, Event::Rule));
    }

    #[test]
    fn slugs_like_github() {
        assert_eq!(slug("Hello, World!"), "hello-world");
        assert_eq!(slug("Step 2: `cargo build`"), "step-2-cargo-build");
        assert_eq!(slug("snake_case & kebab-case"), "snake_case--kebab-case");
        assert_eq!(slug("Été"), "été");
        let mut seen = HashSet::new();
        let got: Vec<_> = ["a", "a", "a-1", "a"].iter().map(|s| unique(&mut seen, slug(s))).collect();
        assert_eq!(got, ["a", "a-1", "a-1-1", "a-2"]);
    }

    #[test]
    fn language_aliases() {
        assert_eq!(lang_id("py"), "python3");
        assert_eq!(lang_id("Bash"), "sh");
        assert_eq!(lang_id("console"), "sh");
        assert_eq!(lang_id("c++"), "cpp");
        assert_eq!(lang_id("yml"), "yaml");
        assert_eq!(lang_id("go"), "go");
    }

    #[test]
    fn html_is_stripped_to_text() {
        assert_eq!(strip_html("<p align=\"center\">\n  <img src=\"x.png\">\n</p>\n"), "");
        assert_eq!(strip_html("<details>\n<summary>More</summary>\n"), "More");
        assert_eq!(strip_html("one<br>two<BR/>three<br />four"), "one\ntwo\nthree\nfour");
        assert_eq!(strip_html("a < b"), "a < b");
        assert!(is_br("<br>") && is_br("<br/>") && !is_br("<b>") && !is_br("<!-- br -->"));
    }
}
