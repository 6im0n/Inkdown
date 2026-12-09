//! Search / replace bar, working in all three modes.
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use crate::Mode;
use crate::render::Renderer;

pub struct Search {
    /// Added by the window under the header bar.
    pub bar: gtk::SearchBar,
}

impl Search {
    pub fn new(
        _editor: &sourceview5::View,
        _preview: &gtk::Box,
        _preview_scroller: &gtk::ScrolledWindow,
        _renderer: Rc<RefCell<Renderer>>,
        _mode: Rc<Cell<Mode>>,
    ) -> Rc<Self> {
        todo!()
    }

    /// Ctrl+F (replace = false) / Ctrl+H (replace = true): show the bar, focus the entry.
    pub fn open(&self, _replace: bool) {
        todo!()
    }

    pub fn next(&self) {
        todo!()
    }

    pub fn prev(&self) {
        todo!()
    }

    /// Called by the window after every preview re-render and after a mode switch.
    pub fn refresh(&self) {
        todo!()
    }
}

/// Byte ranges of every non-overlapping match of `needle` in `hay`.
pub fn find_all(_hay: &str, _needle: &str, _case_sensitive: bool) -> Vec<Range<usize>> {
    todo!()
}
