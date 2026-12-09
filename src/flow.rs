//! Continuous rich view: the whole document in one read-only TextView, so a selection runs
//! freely across paragraphs, headings and code, and Ctrl+C copies the Markdown source of
//! exactly what's selected. Tables, diagrams and images are embedded widgets.
//!
//! Only blocks whose source changed are re-inserted (common prefix/suffix of block hashes),
//! so typing in a long file stays cheap.
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use pulldown_cmark::{BlockQuoteKind, CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};
use sourceview5::prelude::*;

use crate::render::{self, Env, Heading};
use crate::theme::{self, Palette};

/// Page padding and widest text column, like GitHub's article.
const PAD: i32 = 32;
const MAX_TEXT: i32 = 896;
/// Space between blocks.
const GAP: i32 = 16;
/// Indent added by a list item and by a quote.
const LIST: i32 = 32;
const QUOTE: i32 = 20;
/// Padding inside a code block's background.
const CODE_PAD: i32 = 16;
const BAR: f32 = 4.0;

type CopyFn = Box<dyn Fn() -> Option<String>>;
type LinkFn = Rc<dyn Fn(&str)>;

/// One TextTag each, made on first use.
#[derive(Clone, PartialEq, Eq, Hash)]
enum T {
    Gap,
    PadTop,
    PadBottom,
    Para,
    H(u8),
    Muted,
    Small,
    Mono,
    Bold,
    Italic,
    Strike,
    Sup,
    Sub,
    AlertTitle(&'static str),
    InlineCode,
    Link,
    /// Left indent (px from the text column) of normal text.
    Margin(i32),
    /// First line of a list item whose content is at this indent; the marker hangs left of it.
    Item(i32),
    /// Code lines at this indent, drawn on a rounded background.
    Code(i32),
    /// Quote bar at this indent, in this theme colour.
    Bar(i32, &'static str),
    Rule(i32),
    Underline(i32),
    Right,
    Center,
    /// Syntax colour copied from GtkSourceView: (foreground, weight, italic).
    Syntax(String, i32, bool),
}

/// Created first, lowest priority first, so later ones win (a link in a quote stays blue).
fn fixed() -> Vec<T> {
    let mut v = vec![T::Gap, T::PadTop, T::PadBottom, T::Para];
    v.extend((1..=6).map(T::H));
    v.extend([T::Muted, T::Small, T::Mono, T::Bold, T::Italic, T::Strike, T::Sup, T::Sub]);
    v.extend(["note", "tip", "important", "warning", "caution"].map(T::AlertTitle));
    v.extend([T::InlineCode, T::Link]);
    v
}

/// Drawn below the text over every run of its tag.
#[derive(Clone, Copy)]
enum Deco {
    Code(i32),
    Bar(i32, &'static str),
    Rule(i32),
    Underline(i32),
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FlowView {
        pub(super) decos: RefCell<Vec<(gtk::TextTag, Deco)>>,
        /// Tags holding a margin, with their extra (left, right) px; re-margined on resize
        /// because a tag's margin replaces the view's instead of adding to it.
        pub(super) margins: RefCell<Vec<(gtk::TextTag, i32, i32)>>,
        /// Wrappers of embedded widgets and their indent; see `fit`.
        pub(super) fits: RefCell<Vec<(glib::WeakRef<gtk::Box>, i32)>>,
        /// Text column in buffer coordinates: left edge, width; and the right page margin.
        pub(super) left: Cell<i32>,
        pub(super) width: Cell<i32>,
        pub(super) right: Cell<i32>,
        pub(super) palette: RefCell<Option<Palette>>,
        /// Markdown for the current selection; None falls back to the rendered text.
        pub(super) copy: RefCell<Option<CopyFn>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FlowView {
        const NAME: &'static str = "InkdownFlowView";
        type Type = super::FlowView;
        type ParentType = gtk::TextView;
    }

    impl ObjectImpl for FlowView {}

    impl WidgetImpl for FlowView {
        // The parent counts the centring margins and the widest embedded widget as its
        // minimum width, which stops a sidebar or split from shrinking the page. fit_width
        // re-fits both to any width.
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (min, nat, min_base, nat_base) = self.parent_measure(orientation, for_size);
            match orientation {
                gtk::Orientation::Horizontal => (min.min(2 * PAD + 120), nat, min_base, nat_base),
                _ => (min, nat, min_base, nat_base),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.obj().fit_width(width);
            self.parent_size_allocate(width, height, baseline);
        }
    }

    impl TextViewImpl for FlowView {
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            if matches!(layer, gtk::TextViewLayer::BelowText) {
                self.obj().draw_decos(&snapshot);
            }
        }

        fn copy_clipboard(&self) {
            let text = self.copy.borrow().as_ref().and_then(|f| f());
            match text {
                Some(t) => self.obj().clipboard().set_text(&t),
                None => self.parent_copy_clipboard(),
            }
        }
    }
}

glib::wrapper! {
    pub struct FlowView(ObjectSubclass<imp::FlowView>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl FlowView {
    /// Centre a text column of at most MAX_TEXT px, like the page of a web article.
    fn fit_width(&self, width: i32) {
        let imp = self.imp();
        let text = (width - 2 * PAD).clamp(1, MAX_TEXT);
        let left = (width - text).max(0) / 2;
        let right = (width - text - left).max(0);
        if imp.width.get() == text && imp.left.get() == left {
            return;
        }
        imp.left.set(left);
        imp.width.set(text);
        imp.right.set(right);
        self.set_left_margin(left);
        self.set_right_margin(right);
        for (tag, l, r) in imp.margins.borrow().iter() {
            tag.set_left_margin(left + l);
            tag.set_right_margin(right + r);
        }
        imp.fits.borrow_mut().retain(|(wrapper, indent)| {
            let Some(wrapper) = wrapper.upgrade() else { return false };
            fit(&wrapper, text - indent);
            true
        });
    }

    /// Code backgrounds, quote bars, rules and heading lines for the visible runs.
    fn draw_decos(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let palette = imp.palette.borrow();
        let Some(p) = palette.as_ref() else { return };
        let buffer = self.buffer();
        let visible = self.visible_rect();
        let mut top = self.iter_at_location(0, visible.y()).unwrap_or(buffer.start_iter());
        top.set_line_offset(0);
        let bottom = self.iter_at_location(0, visible.y() + visible.height()).unwrap_or(buffer.end_iter());
        let (left, width) = (imp.left.get() as f32, imp.width.get() as f32);
        for (tag, deco) in imp.decos.borrow().iter() {
            let mut it = top;
            if !it.has_tag(tag) && !it.forward_to_tag_toggle(Some(tag)) {
                continue;
            }
            while it <= bottom {
                let mut start = it;
                if !start.starts_tag(Some(tag)) {
                    start.backward_to_tag_toggle(Some(tag));
                }
                let mut end = start;
                end.forward_to_tag_toggle(Some(tag));
                let mut last = end;
                last.backward_char();
                let (y0, _) = self.line_yrange(&start);
                let (y1, h1) = self.line_yrange(&last);
                let (y, h) = (y0 as f32, (y1 + h1 - y0) as f32);
                let from = |n: i32| (left + n as f32, width - n as f32);
                match *deco {
                    Deco::Code(n) => {
                        let (x, w) = from(n);
                        let r = graphene::Rect::new(x, y, w, h);
                        snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 6.0));
                        snapshot.append_color(&p.color("code-bg"), &r);
                        snapshot.pop();
                    }
                    Deco::Bar(n, key) => {
                        snapshot.append_color(&p.color(key), &graphene::Rect::new(from(n).0, y, BAR, h));
                    }
                    Deco::Rule(n) => {
                        let (x, w) = from(n);
                        snapshot.append_color(&p.color("border"), &graphene::Rect::new(x, y + h / 2.0 - 2.0, w, 4.0));
                    }
                    Deco::Underline(n) => {
                        let (x, w) = from(n);
                        snapshot.append_color(&p.color("border"), &graphene::Rect::new(x, y + h - 1.0, w, 1.0));
                    }
                }
                it = end;
                if !it.forward_to_tag_toggle(Some(tag)) {
                    break;
                }
            }
        }
    }
}

/// Size `wrapper` to its child's natural size, at most `max` px wide. A TextView gives an
/// embedded widget only its minimum size, which is ~0 for shrinkable pictures and tables.
fn fit(wrapper: &gtk::Box, max: i32) {
    let Some(child) = wrapper.first_child() else { return };
    let (min, width, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
    let width = width.min(max).max(min);
    let (min, height, _, _) = child.measure(gtk::Orientation::Vertical, width);
    wrapper.set_size_request(width, height.max(min));
}

/// A rendered char range (from the block start) and the source bytes it came from
/// (from the block's source start). Verbatim spans are the very same text, char for char.
#[derive(Debug, Clone)]
struct Span {
    at: Range<i32>,
    src: Range<usize>,
    verbatim: bool,
}

/// How one block's rendered text maps back to its Markdown.
#[derive(Default, Debug)]
struct Map {
    /// The block's source bytes; refreshed each render since edits above move it.
    src: Range<usize>,
    spans: Vec<Span>,
    /// Rendered offset where the content starts (after a code block's "bash ▶" row).
    first: i32,
    /// Rendered offset of the content's last newline; only the trailing gap follows.
    end: i32,
}

impl Map {
    /// Source position of rendered offset `rel` inside span `s` (`after`: of the char's end).
    fn inside(&self, s: &Span, rel: i32, src: &str, after: bool) -> usize {
        let abs = self.src.start + s.src.start..self.src.start + s.src.end;
        if !s.verbatim {
            return if after { abs.end } else { abs.start };
        }
        let text = src.get(abs.clone()).unwrap_or("");
        let k = (rel - s.at.start).max(0) as usize;
        abs.start + text.char_indices().nth(k).map_or(text.len(), |(b, _)| b)
    }

    /// Where a selection starting at rendered offset `rel` starts in the source; None when
    /// `rel` is past the content (the next block starts it). The very start takes the whole
    /// block's syntax along (`#`, fences, `>`).
    fn start(&self, rel: i32, src: &str) -> Option<usize> {
        if rel <= self.first {
            return Some(self.src.start);
        }
        if rel >= self.end {
            return None;
        }
        let i = self.spans.partition_point(|s| s.at.start <= rel);
        Some(match i.checked_sub(1).map(|j| &self.spans[j]).filter(|s| rel < s.at.end) {
            Some(s) => self.inside(s, rel, src, false),
            None => self.spans.get(i).map_or(self.src.end, |s| self.src.start + s.src.start),
        })
    }

    /// Where a selection ending at rendered offset `rel` ends in the source.
    fn finish(&self, rel: i32, src: &str) -> usize {
        if rel >= self.end {
            return self.src.end;
        }
        let i = self.spans.partition_point(|s| s.at.start < rel);
        match i.checked_sub(1).map(|j| &self.spans[j]) {
            Some(s) if rel <= s.at.end => self.inside(s, rel, src, true),
            Some(s) => self.src.start + s.src.end,
            None => self.src.start,
        }
    }

    /// Exact source range of rendered `rel` range, if it lies inside one verbatim span.
    fn exact(&self, rel: Range<i32>, src: &str) -> Option<Range<usize>> {
        let i = self.spans.partition_point(|s| s.at.start <= rel.start).checked_sub(1)?;
        let s = &self.spans[i];
        (s.verbatim && rel.end <= s.at.end)
            .then(|| self.inside(s, rel.start, src, false)..self.inside(s, rel.end, src, false))
    }
}

/// True when `s`, the start of a line up to a selection, is only Markdown syntax:
/// indentation, quote markers, a list marker, a task box, heading #s, opening emphasis.
fn only_markup(s: &str) -> bool {
    let mut s = s.trim_start();
    while let Some(r) = s.strip_prefix('>') {
        s = r.trim_start();
    }
    if let Some(r) = ["- ", "* ", "+ "].iter().find_map(|m| s.strip_prefix(m)) {
        s = r.trim_start();
    }
    let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0
        && let Some(r) = s[digits..].strip_prefix(". ").or_else(|| s[digits..].strip_prefix(") "))
    {
        s = r.trim_start();
    }
    if let Some(r) = ["[ ] ", "[x] ", "[X] "].iter().find_map(|m| s.strip_prefix(m)) {
        s = r.trim_start();
    }
    let hashes = s.len() - s.trim_start_matches('#').len();
    if hashes > 0 && s[hashes..].starts_with(' ') {
        s = s[hashes..].trim_start();
    }
    s.chars().all(|c| "*_~`".contains(c))
}

/// Grow a source range over the syntax around it, so a selection of rendered text copies
/// as whole Markdown: emphasis markers on both sides (`**bold**`), and the line's leading
/// syntax (`- `, `> `, `## `) or trailing markers when nothing else is there.
fn widen(src: &str, from: usize, to: usize) -> (usize, usize) {
    // Take a marker run along when it is matched: the same on both sides (inside **bold**),
    // or closed/opened within the selection (`bold**, *ital` → `**bold**, *italic*`).
    let is_mark = |c: char| "*_~`".contains(c);
    let before = &src[src[..from].trim_end_matches(is_mark).len()..from];
    let after = &src[to..to + (src[to..].len() - src[to..].trim_start_matches(is_mark).len())];
    let inner = &src[from..to];
    let (mut from, mut to) = (from, to);
    if !before.is_empty() && (before == after || inner.contains(before)) {
        from -= before.len();
    }
    if !after.is_empty() && (before == after || inner.contains(after)) {
        to += after.len();
    }
    let line_start = src[..from].rfind('\n').map_or(0, |i| i + 1);
    let from = if only_markup(&src[line_start..from]) { line_start } else { from };
    let line_end = src[to..].find('\n').map_or(src.len(), |i| to + i);
    let to = if src[to..line_end].chars().all(|c| c.is_whitespace() || "*_~`".contains(c)) { line_end } else { to };
    (from, to)
}

struct Block {
    hash: u64,
    /// Start of the block's text; right gravity, so text inserted before it pushes it on.
    mark: gtk::TextMark,
    map: Map,
    /// (level, text, rendered offset).
    headings: Vec<(u8, String, i32)>,
    links: Vec<(Range<i32>, String)>,
    /// Source byte where the block starts now, read by its task checkboxes.
    start: Rc<Cell<usize>>,
    /// Widgets embedded at anchors in the block.
    children: Vec<gtk::Widget>,
}

impl Block {
    /// Unparent the embedded widgets before their text is deleted: deleting a widget under
    /// the pointer makes GTK read the half-deleted buffer and crash.
    fn remove_children(&self, view: &FlowView) {
        for w in &self.children {
            view.remove(w);
        }
    }
}

pub struct Flow {
    pub view: FlowView,
    buffer: gtk::TextBuffer,
    blocks: RefCell<Vec<Block>>,
    tags: RefCell<HashMap<T, gtk::TextTag>>,
    /// Mermaid rasters by source hash.
    textures: RefCell<HashMap<u64, gdk::Texture>>,
    /// One hidden GtkSourceView buffer per language: a new one recompiles the language's
    /// rules, ~10 ms per code block.
    highlighters: RefCell<HashMap<String, sourceview5::Buffer>>,
    /// Code blocks in a language not compiled yet: (code, language id, start, dark).
    pending: RefCell<Vec<(String, String, gtk::TextMark, bool)>>,
    /// The source last rendered, which copy reads from.
    src: RefCell<String>,
    /// Headings with their block index and rendered offset in it.
    headings: RefCell<Vec<(Heading, usize, i32)>>,
    on_link: RefCell<Option<LinkFn>>,
}

impl Flow {
    pub fn new() -> Rc<Self> {
        let buffer = gtk::TextBuffer::new(None);
        let view: FlowView = glib::Object::builder()
            .property("buffer", &buffer)
            .property("editable", false)
            .property("cursor-visible", false)
            .property("wrap-mode", gtk::WrapMode::WordChar)
            .property("top-margin", PAD)
            .property("bottom-margin", 2 * PAD)
            .build();
        view.add_css_class("flow");
        let flow = Rc::new(Flow {
            view,
            buffer,
            blocks: RefCell::default(),
            tags: RefCell::default(),
            textures: RefCell::default(),
            highlighters: RefCell::default(),
            pending: RefCell::default(),
            src: RefCell::default(),
            headings: RefCell::default(),
            on_link: RefCell::default(),
        });
        let weak = Rc::downgrade(&flow);
        *flow.view.imp().copy.borrow_mut() = Some(Box::new(move || weak.upgrade()?.copy_source()));

        let click = gtk::GestureClick::builder().button(1).build();
        click.connect_released(glib::clone!(
            #[weak] flow,
            move |_, n, x, y| {
                if n != 1 || flow.buffer.has_selection() {
                    return;
                }
                let href = flow.link_at(x, y);
                let on_link = flow.on_link.borrow().clone();
                if let (Some(href), Some(on_link)) = (href, on_link) {
                    on_link(&href);
                }
            }
        ));
        flow.view.add_controller(click);
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak] flow,
            move |_, x, y| {
                let cursor = if flow.link_at(x, y).is_some() { "pointer" } else { "text" };
                flow.view.set_cursor_from_name(Some(cursor));
            }
        ));
        flow.view.add_controller(motion);
        flow
    }

    /// Render `src`, re-inserting only the blocks whose source changed.
    pub fn render(self: &Rc<Self>, src: &str, env: &Env) {
        *self.view.imp().palette.borrow_mut() = Some(theme::current().palette(env.dark).clone());
        *self.on_link.borrow_mut() = Some(env.on_link.clone());
        if self.tags.borrow().is_empty() {
            for t in fixed() {
                self.tag(t);
            }
        }
        let events: Vec<_> = Parser::new_ext(src, render::options()).into_offset_iter().collect();
        let split = render::split_blocks(&events);
        let hashes: Vec<u64> = split.iter().map(|(_, r)| render::hash(&src[r.clone()])).collect();
        // shortcut: reference links and footnote numbers defined in another block don't refresh an unchanged block; reset() on open fixes it.
        let mut blocks = self.blocks.borrow_mut();
        let prefix = blocks.iter().zip(&hashes).take_while(|(b, h)| b.hash == **h).count();
        let suffix = blocks[prefix..]
            .iter()
            .rev()
            .zip(hashes[prefix..].iter().rev())
            .take_while(|(b, h)| b.hash == **h)
            .count();
        let old_end = blocks.len() - suffix;
        let at_mark = |i: usize| blocks.get(i).map_or(self.buffer.end_iter(), |b| self.buffer.iter_at_mark(&b.mark));
        let (mut start, mut end) = (at_mark(prefix), at_mark(old_end));
        for b in &blocks[prefix..old_end] {
            b.remove_children(&self.view);
        }
        self.buffer.delete(&mut start, &mut end);
        for b in blocks.drain(prefix..old_end) {
            self.buffer.delete_mark(&b.mark);
        }

        let mut iter = start;
        let mut fresh = Vec::new();
        for (k, hash) in hashes.iter().enumerate().take(hashes.len() - suffix).skip(prefix) {
            let (evs, range) = &split[k];
            let at = iter.offset();
            let mut b = Builder::new(self, env, src, &events[evs.clone()], range.start, iter);
            b.run();
            iter = b.iter;
            fresh.push((at, *hash, b.map, b.headings, b.links, b.task_start, b.children));
        }
        // Marks go in last: right gravity would push a mark made earlier past later inserts.
        let fresh: Vec<Block> = fresh
            .into_iter()
            .map(|(at, hash, map, headings, links, start, children)| Block {
                hash,
                mark: self.buffer.create_mark(None, &self.buffer.iter_at_offset(at), false),
                map,
                headings,
                links,
                start,
                children,
            })
            .collect();
        blocks.splice(prefix..prefix, fresh);
        for (b, (_, range)) in blocks.iter_mut().zip(&split) {
            b.map.src = range.clone();
            b.start.set(range.start);
        }

        let mut seen = HashSet::new();
        let mut headings = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            for (level, text, at) in &b.headings {
                let slug = render::unique(&mut seen, render::slug(text));
                let heading = Heading { level: *level, text: text.clone(), slug, offset: b.map.src.start, widget: None };
                headings.push((heading, i, *at));
            }
        }
        *self.headings.borrow_mut() = headings;
        *self.src.borrow_mut() = src.to_owned();
        if !self.pending.borrow().is_empty() {
            // Idle runs after the pending redraw, so the text shows first and the colours follow.
            let flow = Rc::downgrade(self);
            glib::idle_add_local_once(move || flow.upgrade().iter().for_each(|f| f.highlight_pending()));
        }
    }

    /// Forget everything (theme, scale or file changed); the next render rebuilds it all.
    pub fn reset(&self) {
        for b in self.blocks.borrow_mut().drain(..) {
            b.remove_children(&self.view);
            self.buffer.delete_mark(&b.mark);
        }
        for (_, _, mark, _) in self.pending.borrow_mut().drain(..) {
            self.buffer.delete_mark(&mark);
        }
        self.buffer.set_text("");
        let table = self.buffer.tag_table();
        for (_, tag) in self.tags.borrow_mut().drain() {
            table.remove(&tag);
        }
        let view = self.view.imp();
        view.decos.borrow_mut().clear();
        view.margins.borrow_mut().clear();
        view.fits.borrow_mut().clear();
        self.textures.borrow_mut().clear();
        self.highlighters.borrow_mut().clear();
        self.headings.borrow_mut().clear();
    }

    pub fn headings(&self) -> Vec<Heading> {
        self.headings.borrow().iter().map(|(h, _, _)| h.clone()).collect()
    }

    pub fn scroll_to(&self, index: usize) {
        let Some(&(_, block, rel)) = self.headings.borrow().get(index) else { return };
        let Some(start) = self.block_start(block) else { return };
        let iter = self.buffer.iter_at_offset(start + rel);
        let mark = match self.buffer.mark("inkdown-goto") {
            Some(m) => {
                self.buffer.move_mark(&m, &iter);
                m
            }
            None => self.buffer.create_mark(Some("inkdown-goto"), &iter, true),
        };
        // A mark, not an iter: it waits for the lines above to be laid out.
        self.view.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);
    }

    /// Exact source range of rendered chars `a..b`, when they are plain text in one run.
    pub fn source_range(&self, a: i32, b: i32) -> Option<Range<usize>> {
        let (i, start) = self.block_at(a)?;
        let src = self.src.borrow();
        self.blocks.borrow()[i].map.exact(a - start..b - start, &src)
    }

    fn block_start(&self, i: usize) -> Option<i32> {
        self.blocks.borrow().get(i).map(|b| self.buffer.iter_at_mark(&b.mark).offset())
    }

    /// Index and start offset of the block holding rendered char `offset`.
    fn block_at(&self, offset: i32) -> Option<(usize, i32)> {
        let blocks = self.blocks.borrow();
        let start = |b: &Block| self.buffer.iter_at_mark(&b.mark).offset();
        let i = blocks.partition_point(|b| start(b) <= offset).checked_sub(1)?;
        Some((i, start(&blocks[i])))
    }

    /// The href under widget point (x, y), if any.
    fn link_at(&self, x: f64, y: f64) -> Option<String> {
        let (bx, by) = self.view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let iter = self.view.iter_at_location(bx, by)?;
        if !iter.has_tag(&self.tags.borrow().get(&T::Link)?.clone()) {
            return None;
        }
        let (i, start) = self.block_at(iter.offset())?;
        let rel = iter.offset() - start;
        self.blocks.borrow()[i].links.iter().find(|(r, _)| r.contains(&rel)).map(|(_, h)| h.clone())
    }

    /// The Markdown behind the selection; None leaves copying the rendered text to GTK.
    fn copy_source(&self) -> Option<String> {
        let (s, e) = self.buffer.selection_bounds()?;
        let (a, b) = (s.offset(), e.offset());
        let (i, start_i) = self.block_at(a)?;
        let (j, start_j) = self.block_at(b - 1)?;
        let blocks = self.blocks.borrow();
        let src = self.src.borrow();
        let from = blocks[i]
            .map
            .start(a - start_i, &src)
            .or_else(|| blocks.get(i + 1).map(|b| b.map.src.start))?;
        let to = blocks[j].map.finish(b - start_j, &src);
        if from >= to || to > src.len() {
            return None;
        }
        let (from, to) = widen(&src, from, to);
        let text = src[from..to].trim_end();
        (!text.is_empty()).then(|| text.to_string())
    }

    fn tag(&self, t: T) -> gtk::TextTag {
        if let Some(tag) = self.tags.borrow().get(&t) {
            return tag.clone();
        }
        let view = self.view.imp();
        let p = view.palette.borrow().clone().unwrap_or_else(|| theme::current().palette(false).clone());
        let b = gtk::TextTag::builder();
        let (mut margin, mut deco) = (None, None);
        // GNOME's monospace font (what the editor uses), not fontconfig's generic one.
        let mono = pango::FontDescription::from_string(&adw::StyleManager::default().monospace_font_name())
            .family()
            .map_or_else(|| "monospace".to_string(), |f| f.to_string());
        let tag = match &t {
            T::Gap => b.size_points(1.0).pixels_above_lines(GAP - 2).build(),
            T::PadTop => b.pixels_above_lines(CODE_PAD).build(),
            T::PadBottom => b.pixels_below_lines(CODE_PAD).build(),
            T::Para => b.line_height(1.5).build(),
            T::H(level) => {
                let scale = [2.0, 1.5, 1.25, 1.0, 0.875, 0.85][usize::from(*level).clamp(1, 6) - 1];
                let b = b.scale(scale).weight(600).line_height(1.25).pixels_above_lines(8);
                let b = if *level <= 2 { b.pixels_below_lines(8) } else { b };
                if *level == 6 { b.foreground_rgba(&p.color("muted")) } else { b }.build()
            }
            T::Muted => b.foreground_rgba(&p.color("muted")).build(),
            T::Small => b.scale(0.875).build(),
            T::Mono => b.family(&mono).scale(0.9).wrap_mode(gtk::WrapMode::Char).build(),
            T::Bold => b.weight(600).build(),
            T::Italic => b.style(pango::Style::Italic).build(),
            T::Strike => b.strikethrough(true).build(),
            T::Sup => b.scale(0.75).rise(6 * pango::SCALE).build(),
            T::Sub => b.scale(0.75).rise(-3 * pango::SCALE).build(),
            T::AlertTitle(key) => b.weight(600).foreground_rgba(&p.color(key)).build(),
            T::InlineCode => b.family(&mono).scale(0.9).background_rgba(&p.color("inline-code")).build(),
            T::Link => b.foreground_rgba(&p.color("link")).build(),
            T::Margin(n) => {
                margin = Some((*n, 0));
                b.build()
            }
            T::Item(n) => {
                // The marker, then a tab to the content's indent; wrapped lines hang there too.
                let mut tabs = pango::TabArray::new(1, true);
                tabs.set_tab(0, pango::TabAlign::Left, LIST);
                margin = Some((n - LIST, 0));
                b.indent(-LIST).tabs(&tabs).pixels_above_lines(4).build()
            }
            T::Code(n) => {
                margin = Some((n + CODE_PAD, CODE_PAD));
                deco = Some(Deco::Code(*n));
                b.build()
            }
            T::Bar(n, key) => {
                deco = Some(Deco::Bar(*n, key));
                b.build()
            }
            T::Rule(n) => {
                deco = Some(Deco::Rule(*n));
                b.pixels_above_lines(8).pixels_below_lines(8).build()
            }
            T::Underline(n) => {
                deco = Some(Deco::Underline(*n));
                b.build()
            }
            T::Right => b.justification(gtk::Justification::Right).build(),
            T::Center => b.justification(gtk::Justification::Center).build(),
            T::Syntax(fg, weight, italic) => {
                let b = if fg.is_empty() { b } else { b.foreground(fg) };
                let b = if *weight != 400 { b.weight(*weight) } else { b };
                if *italic { b.style(pango::Style::Italic) } else { b }.build()
            }
        };
        self.buffer.tag_table().add(&tag);
        if let Some((l, r)) = margin {
            tag.set_left_margin(view.left.get() + l);
            tag.set_right_margin(view.right.get() + r);
            view.margins.borrow_mut().push((tag.clone(), l, r));
        }
        if let Some(d) = deco {
            view.decos.borrow_mut().push((tag.clone(), d));
        }
        self.tags.borrow_mut().insert(t, tag.clone());
        tag
    }
}

enum Ctx {
    Quote(Option<BlockQuoteKind>),
    List(Option<u64>),
    Item,
    Footnote,
}

enum Marker {
    Text(String),
    /// Done, and the marker's source offset in the block.
    Task(bool, usize),
}

fn alert(kind: BlockQuoteKind) -> (&'static str, &'static str) {
    match kind {
        BlockQuoteKind::Note => ("note", "Note"),
        BlockQuoteKind::Tip => ("tip", "Tip"),
        BlockQuoteKind::Important => ("important", "Important"),
        BlockQuoteKind::Warning => ("warning", "Warning"),
        BlockQuoteKind::Caution => ("caution", "Caution"),
    }
}

/// Index of the End matching the Start at `i`.
fn matching_end(events: &[(Event, Range<usize>)], i: usize) -> usize {
    let mut depth = 0;
    for (j, (e, _)) in events.iter().enumerate().skip(i) {
        match e {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return j;
        }
    }
    events.len() - 1
}

/// Inserts one top-level block's events at `iter`.
struct Builder<'a> {
    flow: &'a Flow,
    env: &'a Env,
    src: &'a str,
    events: &'a [(Event<'a>, Range<usize>)],
    /// Source byte where the block starts; spans are relative to it.
    base: usize,
    /// Buffer offset where the block starts.
    start: i32,
    /// Source byte where the block starts now, shared with its task checkboxes.
    task_start: Rc<Cell<usize>>,
    children: Vec<gtk::Widget>,
    iter: gtk::TextIter,
    map: Map,
    headings: Vec<(u8, String, i32)>,
    links: Vec<(Range<i32>, String)>,
    stack: Vec<Ctx>,
    /// Character styles (bold, link…) in effect.
    inline: Vec<gtk::TextTag>,
    /// Styles of the current line (a heading's size).
    line: Vec<gtk::TextTag>,
    /// The current line has content and needs a newline before the next block.
    open: bool,
    /// A gap is due before the next content.
    gap: bool,
    marker: Option<Marker>,
    link: Option<(i32, String)>,
    image_link: bool,
    skip_alt: bool,
    heading: Option<(u8, i32, String)>,
    html: String,
    /// (Start event index, info string) inside a code block.
    code: Option<(usize, String)>,
}

impl<'a> Builder<'a> {
    fn new(
        flow: &'a Flow,
        env: &'a Env,
        src: &'a str,
        events: &'a [(Event<'a>, Range<usize>)],
        base: usize,
        iter: gtk::TextIter,
    ) -> Self {
        Builder {
            flow,
            env,
            src,
            events,
            base,
            start: iter.offset(),
            task_start: Rc::new(Cell::new(base)),
            children: Vec::new(),
            iter,
            map: Map::default(),
            headings: Vec::new(),
            links: Vec::new(),
            stack: Vec::new(),
            inline: Vec::new(),
            line: Vec::new(),
            open: false,
            gap: false,
            marker: None,
            link: None,
            image_link: false,
            skip_alt: false,
            heading: None,
            html: String::new(),
            code: None,
        }
    }

    fn run(&mut self) {
        let mut i = 0;
        while i < self.events.len() {
            i = self.event(i) + 1;
        }
        self.end_line();
        self.map.end = (self.offset() - 1).max(0);
        // Every block ends with a gap line, so no block is empty and marks stay in order.
        self.insert("\n", &[self.tag(T::Gap)]);
    }

    fn tag(&self, t: T) -> gtk::TextTag {
        self.flow.tag(t)
    }

    fn offset(&self) -> i32 {
        self.iter.offset() - self.start
    }

    fn indent(&self) -> i32 {
        self.stack
            .iter()
            .map(|c| match c {
                Ctx::Quote(_) => QUOTE,
                Ctx::Item | Ctx::Footnote => LIST,
                Ctx::List(_) => 0,
            })
            .sum()
    }

    /// Tags every line inside the open containers carries: quote bars and text colour.
    fn ctx(&self) -> Vec<gtk::TextTag> {
        let (mut x, mut tags) = (0, Vec::new());
        for c in &self.stack {
            match c {
                Ctx::Quote(kind) => {
                    tags.push(self.tag(T::Bar(x, kind.map_or("border", |k| alert(k).0))));
                    if kind.is_none() {
                        tags.push(self.tag(T::Muted));
                    }
                    x += QUOTE;
                }
                Ctx::Item => x += LIST,
                Ctx::Footnote => {
                    tags.extend([self.tag(T::Small), self.tag(T::Muted)]);
                    x += LIST;
                }
                Ctx::List(_) => {}
            }
        }
        tags
    }

    fn text_tags(&self) -> Vec<gtk::TextTag> {
        let mut tags = self.ctx();
        tags.extend([self.tag(T::Margin(self.indent())), self.tag(T::Para)]);
        tags.extend(self.line.iter().cloned());
        tags.extend(self.inline.iter().cloned());
        tags
    }

    fn insert(&mut self, text: &str, tags: &[gtk::TextTag]) {
        let tags: Vec<&gtk::TextTag> = tags.iter().collect();
        self.flow.buffer.insert_with_tags(&mut self.iter, text, &tags);
    }

    fn span(&mut self, at: i32, range: &Range<usize>, verbatim: bool) {
        let rel = |b: usize| b.saturating_sub(self.base);
        let at = at..self.offset();
        self.map.spans.push(Span { at, src: rel(range.start)..rel(range.end), verbatim });
    }

    fn flush_gap(&mut self) {
        if std::mem::take(&mut self.gap) {
            let mut tags = self.ctx();
            tags.push(self.tag(T::Gap));
            self.insert("\n", &tags);
        }
    }

    /// Start a line for content: the pending gap first, then a list marker.
    fn open_line(&mut self) {
        if self.open {
            return;
        }
        self.flush_gap();
        self.open = true;
        let Some(marker) = self.marker.take() else { return };
        let mut tags = self.ctx();
        tags.extend([self.tag(T::Item(self.indent())), self.tag(T::Para)]);
        match marker {
            Marker::Text(m) => self.insert(&format!("{m}\t"), &tags),
            Marker::Task(done, rel) => {
                let check = render::task_check(done, &self.task_start, rel, self.env);
                self.anchor(check.upcast_ref(), &tags, false);
                self.insert("\t", &tags);
            }
        }
    }

    fn end_line(&mut self) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        let mut tags = self.ctx();
        tags.push(self.tag(T::Margin(self.indent())));
        tags.extend(self.line.iter().cloned());
        self.insert("\n", &tags);
    }

    fn block_end(&mut self) {
        self.end_line();
        self.gap = true;
    }

    /// Inline content at the end of the current line.
    fn put(&mut self, text: &str, range: &Range<usize>, verbatim: bool) {
        self.open_line();
        let at = self.offset();
        let tags = self.text_tags();
        self.insert(text, &tags);
        self.span(at, range, verbatim);
        if let Some((_, _, t)) = &mut self.heading {
            t.push_str(text);
        }
    }

    /// Embed `widget` at the cursor; `sized`: at its natural size, capped to the text column.
    fn anchor(&mut self, widget: &gtk::Widget, tags: &[gtk::TextTag], sized: bool) {
        let child = if sized {
            let indent = self.indent();
            let wrapper = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            wrapper.append(widget);
            let view = self.flow.view.imp();
            fit(&wrapper, view.width.get() - indent);
            view.fits.borrow_mut().push((wrapper.downgrade(), indent));
            wrapper.upcast()
        } else {
            widget.clone()
        };
        let buffer = &self.flow.buffer;
        let at = self.iter.offset();
        let anchor = buffer.create_child_anchor(&mut self.iter);
        let start = buffer.iter_at_offset(at);
        for t in tags {
            buffer.apply_tag(t, &start, &self.iter);
        }
        self.flow.view.add_child_at_anchor(&child, &anchor);
        self.children.push(child);
    }

    /// A table or diagram on its own line, built by the block renderer.
    fn embed(&mut self, events: &[(Event, Range<usize>)], range: &Range<usize>) {
        self.end_line();
        self.flush_gap();
        let widget = render::build_widget(events, self.env, &mut self.flow.textures.borrow_mut());
        let at = self.offset();
        let mut tags = self.ctx();
        tags.push(self.tag(T::Margin(self.indent())));
        self.anchor(&widget, &tags, true);
        self.insert("\n", &tags);
        self.span(at, range, false);
        self.gap = true;
    }

    fn close_link(&mut self) {
        if let Some((at, href)) = self.link.take() {
            self.links.push((at..self.offset(), href));
            self.inline.pop();
        }
    }

    /// Handle event `i`; returns the index of the last event it consumed.
    fn event(&mut self, i: usize) -> usize {
        let (event, range) = &self.events[i];
        if self.skip_alt {
            self.skip_alt = !matches!(event, Event::End(TagEnd::Image));
            return i;
        }
        if let Some((first, _)) = &self.code {
            if matches!(event, Event::End(TagEnd::CodeBlock | TagEnd::MetadataBlock(_))) {
                let first = *first;
                self.code_block(first, i);
            }
            return i;
        }
        match event {
            Event::Start(tag) => return self.start_tag(tag, range, i),
            Event::End(end) => self.end_tag(end, range),
            Event::Text(t) => {
                let verbatim = self.src.get(range.clone()) == Some(&**t);
                self.put(t, range, verbatim);
            }
            Event::Code(t) => {
                // The range includes the backticks: map just the code inside.
                let inner = self.src[range.clone()].find(&**t).map(|o| range.start + o..range.start + o + t.len());
                self.inline.push(self.tag(T::InlineCode));
                match inner {
                    Some(r) => self.put(t, &r, true),
                    None => self.put(t, range, false),
                }
                self.inline.pop();
            }
            Event::Html(t) => self.html.push_str(t),
            Event::InlineHtml(t) => {
                if render::is_br(t) {
                    self.put("\n", range, false);
                }
            }
            Event::FootnoteReference(label) => {
                self.inline.push(self.tag(T::Sup));
                self.put(&format!("[{label}]"), range, false);
                self.inline.pop();
            }
            Event::SoftBreak => self.put(" ", range, false),
            Event::HardBreak => self.put("\n", range, false),
            Event::Rule => {
                self.end_line();
                self.open_line();
                let at = self.offset();
                let mut tags = self.ctx();
                tags.push(self.tag(T::Rule(self.indent())));
                self.insert("\n", &tags);
                self.span(at, range, false);
                self.open = false;
                self.gap = true;
            }
            Event::TaskListMarker(done) => {
                if self.marker.is_some() {
                    self.marker = Some(Marker::Task(*done, range.start - self.base));
                }
            }
            Event::InlineMath(t) | Event::DisplayMath(t) => self.put(t, range, false),
        }
        i
    }

    fn start_tag(&mut self, tag: &Tag, range: &Range<usize>, i: usize) -> usize {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.end_line(),
            Tag::Heading { level, .. } => {
                self.end_line();
                let level = *level as u8;
                self.line.push(self.tag(T::H(level)));
                if level <= 2 {
                    self.line.push(self.tag(T::Underline(self.indent())));
                }
                self.open_line();
                self.heading = Some((level, self.offset(), String::new()));
            }
            Tag::BlockQuote(kind) => {
                self.end_line();
                // The gap above belongs outside the quote, without its bar.
                self.flush_gap();
                self.stack.push(Ctx::Quote(*kind));
                if let Some(kind) = kind {
                    let (key, title) = alert(*kind);
                    let first_line = self.src[range.clone()].find('\n').map_or(range.end, |n| range.start + n);
                    self.line.push(self.tag(T::AlertTitle(key)));
                    self.put(title, &(range.start..first_line), false);
                    self.line.pop();
                    self.end_line();
                }
            }
            Tag::CodeBlock(kind) => {
                self.end_line();
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((i, info));
            }
            Tag::MetadataBlock(_) => {
                self.end_line();
                self.code = Some((i, "yaml".into()));
            }
            Tag::List(start) => {
                self.end_line();
                self.stack.push(Ctx::List(*start));
            }
            Tag::Item => {
                self.end_line();
                let depth = self.stack.iter().filter(|c| matches!(c, Ctx::List(None))).count();
                let marker = match self.stack.last_mut() {
                    Some(Ctx::List(Some(n))) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => ["•", "◦", "▪"][depth.saturating_sub(1) % 3].to_string(),
                };
                self.stack.push(Ctx::Item);
                self.marker = Some(Marker::Text(marker));
            }
            Tag::FootnoteDefinition(label) => {
                self.end_line();
                self.flush_gap();
                self.stack.push(Ctx::Footnote);
                self.marker = Some(Marker::Text(format!("[{label}]")));
            }
            Tag::Table(_) => {
                let events = self.events;
                let end = matching_end(events, i);
                self.embed(&events[i..=end], range);
                return end;
            }
            Tag::Emphasis => self.inline.push(self.tag(T::Italic)),
            Tag::Strong => self.inline.push(self.tag(T::Bold)),
            Tag::Strikethrough => self.inline.push(self.tag(T::Strike)),
            Tag::Superscript => self.inline.push(self.tag(T::Sup)),
            Tag::Subscript => self.inline.push(self.tag(T::Sub)),
            Tag::Link { link_type, dest_url, .. } => {
                let href = match link_type {
                    LinkType::Email => format!("mailto:{dest_url}"),
                    _ => dest_url.to_string(),
                };
                self.open_line();
                self.link = Some((self.offset(), href));
                self.inline.push(self.tag(T::Link));
            }
            Tag::Image { dest_url, .. } => {
                match render::local_picture(self.env, dest_url, None) {
                    Some(picture) => {
                        self.open_line();
                        let at = self.offset();
                        let tags = self.text_tags();
                        self.anchor(picture.upcast_ref(), &tags, true);
                        self.span(at, range, false);
                        self.skip_alt = true;
                    }
                    // Remote image: its alt text, linking to it. Inside a link the alt joins it.
                    None if self.link.is_none() => {
                        self.open_line();
                        self.link = Some((self.offset(), dest_url.to_string()));
                        self.inline.push(self.tag(T::Link));
                        self.image_link = true;
                    }
                    None => {}
                }
            }
            Tag::TableHead | Tag::TableRow | Tag::TableCell => {}
            Tag::DefinitionList | Tag::DefinitionListTitle | Tag::DefinitionListDefinition => {}
        }
        i
    }

    fn end_tag(&mut self, end: &TagEnd, range: &Range<usize>) {
        match end {
            TagEnd::Paragraph => self.block_end(),
            TagEnd::Heading(_) => {
                self.end_line();
                self.line.clear();
                if let Some((level, at, text)) = self.heading.take() {
                    self.headings.push((level, text.trim().to_string(), at));
                }
                self.gap = true;
            }
            TagEnd::BlockQuote(_) | TagEnd::FootnoteDefinition => {
                self.end_line();
                self.stack.pop();
                self.gap = true;
            }
            TagEnd::List(_) => {
                self.end_line();
                self.stack.pop();
                // A nested list ends inside its item: no gap.
                if !self.stack.iter().any(|c| matches!(c, Ctx::Item)) {
                    self.gap = true;
                }
            }
            TagEnd::Item => {
                if self.marker.is_some() {
                    self.open_line(); // an empty item still shows its marker
                }
                self.end_line();
                self.stack.pop();
            }
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Superscript
            | TagEnd::Subscript => {
                self.inline.pop();
            }
            TagEnd::Link => self.close_link(),
            TagEnd::Image => {
                if std::mem::take(&mut self.image_link) {
                    self.close_link();
                }
            }
            TagEnd::HtmlBlock => {
                // shortcut: only README idioms of raw HTML are drawn (see render::Html); other tags show as text.
                let html = render::parse_html(&std::mem::take(&mut self.html));
                if html.center {
                    self.line.push(self.tag(T::Center));
                }
                for (src, width) in &html.images {
                    if let Some(picture) = render::local_picture(self.env, src, *width) {
                        self.open_line();
                        let at = self.offset();
                        let tags = self.text_tags();
                        // A set width keeps its size request; anchors get their minimum size.
                        self.anchor(picture.upcast_ref(), &tags, width.is_none());
                        self.span(at, range, false);
                        self.end_line();
                    }
                }
                if !html.text.is_empty() {
                    if let Some(level) = html.heading {
                        self.line.push(self.tag(T::H(level)));
                        if level <= 2 {
                            self.line.push(self.tag(T::Underline(self.indent())));
                        }
                        self.open_line();
                        self.headings.push((level, html.text.clone(), self.offset()));
                    }
                    self.put(&html.text, range, false);
                }
                self.block_end();
                self.line.clear();
            }
            _ => {}
        }
    }

    /// A fenced or indented code block (events `first..=last`) as highlighted text.
    fn code_block(&mut self, first: usize, last: usize) {
        let Some((_, info)) = self.code.take() else { return };
        let events = self.events;
        let lang = info.split_whitespace().next().unwrap_or("").to_string();
        if lang.eq_ignore_ascii_case("mermaid") {
            return self.embed(&events[first..=last], &events[first].1.clone());
        }
        self.flush_gap();
        let mut tags = self.ctx();
        tags.extend([self.tag(T::Code(self.indent())), self.tag(T::Mono)]);
        let code: String = events[first + 1..last]
            .iter()
            .filter_map(|(e, _)| if let Event::Text(t) = e { Some(&**t) } else { None })
            .collect();
        let shell = matches!(lang.to_ascii_lowercase().as_str(), "bash" | "sh" | "shell" | "zsh");
        if shell {
            // "bash ▶" sits on its own line at the block's top right.
            let run = gtk::Button::builder()
                .icon_name("media-playback-start-symbolic")
                .tooltip_text("Run in terminal")
                .css_classes(["run-button", "flat", "circular"])
                .build();
            let (on_run, cmd) = (self.env.on_run.clone(), code.clone());
            run.connect_clicked(move |_| on_run(&cmd));
            let mut row = tags.clone();
            row.push(self.tag(T::Right));
            let at = self.offset();
            let mut label = row.clone();
            label.extend([self.tag(T::Small), self.tag(T::Muted)]);
            self.insert(&format!("{lang} "), &label);
            self.anchor(run.upcast_ref(), &row, false);
            self.insert("\n", &row);
            let fence = &events[first].1;
            self.span(at, &(fence.start..fence.start), false);
            if at == 0 {
                self.map.first = self.offset();
            }
        }
        let text_start = self.iter.offset();
        for (e, r) in &events[first + 1..last] {
            if let Event::Text(t) = e {
                let at = self.offset();
                self.insert(t, &tags);
                self.span(at, r, self.src.get(r.clone()) == Some(&**t));
            }
        }
        if !code.ends_with('\n') {
            self.insert("\n", &tags);
        }
        let buffer = &self.flow.buffer;
        let end = self.iter.offset();
        if !shell {
            buffer.apply_tag(&self.tag(T::PadTop), &buffer.iter_at_offset(text_start), &buffer.iter_at_offset(text_start + 1));
        }
        let mut last_line = buffer.iter_at_offset(end - 1);
        last_line.set_line_offset(0);
        buffer.apply_tag(&self.tag(T::PadBottom), &last_line, &buffer.iter_at_offset(end));
        self.highlight(&code, &lang, text_start);
        self.iter = buffer.iter_at_offset(end);
        self.gap = true;
    }

    /// Syntax colours for `code` at buffer offset `at`. A language's first use compiles its
    /// rules (5–40 ms each), so new languages are coloured after the first paint.
    fn highlight(&self, code: &str, lang: &str, at: i32) {
        if lang.is_empty() {
            return;
        }
        let id = render::lang_id(lang);
        if self.flow.highlighters.borrow().contains_key(&id) {
            return self.flow.highlight(code, &id, at, self.env.dark);
        }
        let mark = self.flow.buffer.create_mark(None, &self.flow.buffer.iter_at_offset(at), true);
        self.flow.pending.borrow_mut().push((code.to_string(), id, mark, self.env.dark));
    }
}

impl Flow {
    fn highlight_pending(&self) {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for (code, id, mark, dark) in pending {
            let start = self.buffer.iter_at_mark(&mark);
            let mut end = start;
            end.forward_chars(code.chars().count() as i32);
            // Skip a block re-rendered or removed since.
            if self.buffer.text(&start, &end, true) == code {
                self.highlight(&code, &id, start.offset(), dark);
            }
            self.buffer.delete_mark(&mark);
        }
    }

    /// Copy GtkSourceView's syntax colours for `code` onto the text at buffer offset `at`.
    fn highlight(&self, code: &str, id: &str, at: i32, dark: bool) {
        let mut highlighters = self.highlighters.borrow_mut();
        let source = match highlighters.get(id) {
            Some(b) => b.clone(),
            None => {
                let languages = sourceview5::LanguageManager::default();
                let Some(language) =
                    languages.language(id).or_else(|| languages.guess_language(Some(format!("x.{id}")), None))
                else {
                    return;
                };
                let scheme = theme::current().palette(dark).code.clone();
                let b = sourceview5::Buffer::new(None);
                b.set_language(Some(&language));
                b.set_style_scheme(sourceview5::StyleSchemeManager::default().scheme(&scheme).as_ref());
                highlighters.insert(id.to_string(), b.clone());
                b
            }
        };
        drop(highlighters);
        source.set_text(code);
        let (s, e) = source.bounds();
        source.ensure_highlight(&s, &e);
        let buffer = &self.buffer;
        let mut it = source.start_iter();
        while !it.is_end() {
            let mut next = it;
            if !next.forward_to_tag_toggle(None::<&gtk::TextTag>) {
                next = source.end_iter();
            }
            let (mut fg, mut weight, mut italic) = (String::new(), 400, false);
            for tag in it.tags() {
                if tag.property::<bool>("foreground-set")
                    && let Some(c) = tag.property::<Option<gdk::RGBA>>("foreground-rgba")
                {
                    fg = c.to_str().to_string();
                }
                if tag.property::<bool>("weight-set") {
                    weight = tag.property::<i32>("weight");
                }
                if tag.property::<bool>("style-set") {
                    italic = tag.property::<pango::Style>("style") == pango::Style::Italic;
                }
            }
            if !fg.is_empty() || weight != 400 || italic {
                let tag = self.tag(T::Syntax(fg, weight, italic));
                let (a, b) = (buffer.iter_at_offset(at + it.offset()), buffer.iter_at_offset(at + next.offset()));
                buffer.apply_tag(&tag, &a, &b);
            }
            it = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(at: Range<i32>, src: Range<usize>, verbatim: bool) -> Span {
        Span { at, src, verbatim }
    }

    #[test]
    fn maps_selection_ends_to_source() {
        // "# Title" renders "Title\n" + gap; then "Hi **bold** x" renders "Hi bold x\n".
        let src = "# Title\n\nHi **bold** x\n";
        let heading = Map { src: 0..8, spans: vec![span(0..5, 2..7, true)], first: 0, end: 5 };
        let para = Map {
            src: 9..23,
            spans: vec![span(0..3, 0..3, true), span(3..7, 5..9, true), span(7..9, 11..13, true)],
            first: 0,
            end: 9,
        };
        // From the heading's first char: the whole heading, '#' included.
        assert_eq!(heading.start(0, src), Some(0));
        // Mid-word, char-exact.
        assert_eq!(heading.start(2, src), Some(4));
        assert_eq!(para.finish(5, src), 9 + 7);
        // Past the content (in the gap): the next block starts it.
        assert_eq!(heading.start(5, src), None);
        // Through the end of the content: the block's whole source.
        assert_eq!(para.finish(9, src), 23);
        assert_eq!(para.exact(4..6, src), Some(15..17));
        assert_eq!(&src[para.exact(4..6, src).unwrap()], "ol");
        assert_eq!(para.exact(2..5, src), None, "crosses into bold");
    }

    #[test]
    fn non_ascii_maps_by_chars() {
        let src = "été €x";
        let m = Map { src: 0..src.len(), spans: vec![span(0..6, 0..src.len(), true)], first: 0, end: 6 };
        assert_eq!(m.start(4, src), Some("été ".len()));
        assert_eq!(m.finish(5, src), "été €".len());
    }

    #[test]
    fn widens_over_markdown_syntax() {
        let src = "- [ ] task one\n> **bold** end\nplain text";
        let w = |a: &str, b: &str| {
            let (from, to) = (src.find(a).unwrap(), src.find(b).unwrap() + b.len());
            let (f, t) = widen(src, from, to);
            &src[f..t]
        };
        assert_eq!(w("task", "one"), "- [ ] task one");
        assert_eq!(w("bold", "bold"), "> **bold**");
        assert_eq!(w("text", "text"), "text");
        let src = "Hi **bold** x";
        let (f, t) = widen(src, 5, 9);
        assert_eq!(&src[f..t], "**bold**");
        let src = "**bold**, *italic* x";
        let (f, t) = widen(src, 2, 17);
        assert_eq!(&src[f..t], "**bold**, *italic*");
        assert_eq!(w("ain", "ain"), "ain");
        assert!(only_markup("  12. ") && only_markup("### ") && !only_markup("x = "));
    }
}
