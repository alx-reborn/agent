//! Text rebuilt from the active theme after every invalidation (upstream `themed-text.ts`), and
//! the expandable variant used by the startup header and loaded-resource sections.

use std::cell::Cell;
use std::rc::Rc;

use pi_tui::line_chunks::LineChunks;
use pi_tui::{Component, Text};

/// Builds the text; must return the same content each time apart from colors.
pub type TextBuilder = Box<dyn Fn() -> String>;

/// Text whose content applies theme colors. A theme change invalidates the UI, which rebuilds it.
pub struct ThemedText {
    text: Text,
    build: TextBuilder,
    stale: bool,
}

impl ThemedText {
    pub fn new(build: impl Fn() -> String + 'static, padding_x: usize, padding_y: usize) -> Self {
        Self { text: Text::new("", padding_x, padding_y), build: Box::new(build), stale: true }
    }
}

impl ThemedText {
    fn refresh(&mut self) {
        if self.stale {
            self.stale = false;
            self.text.set_text(&(self.build)());
        }
    }
}

impl Component for ThemedText {
    fn render(&mut self, width: usize) -> Vec<String> {
        self.refresh();
        self.text.render(width)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        self.refresh();
        self.text.render_chunks(width, out);
    }

    fn invalidate(&mut self) {
        self.text.invalidate();
        self.stale = true;
    }
}

/// Themed text with a collapsed and an expanded form, toggled by `Ctrl+O` (upstream `ExpandableText`).
pub struct ExpandableText {
    inner: ThemedText,
    expanded: Rc<Cell<bool>>,
}

impl ExpandableText {
    pub fn new(
        collapsed: impl Fn() -> String + 'static,
        expanded_text: impl Fn() -> String + 'static,
        expanded: bool,
        padding_x: usize,
        padding_y: usize,
    ) -> Self {
        let state = Rc::new(Cell::new(expanded));
        let flag = state.clone();
        let build = move || if flag.get() { expanded_text() } else { collapsed() };
        Self { inner: ThemedText::new(build, padding_x, padding_y), expanded: state }
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded.get()
    }

    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded.set(expanded);
        self.inner.invalidate();
    }
}

impl Component for ExpandableText {
    fn render(&mut self, width: usize) -> Vec<String> {
        self.inner.render(width)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        self.inner.render_chunks(width, out);
    }

    fn invalidate(&mut self) {
        self.inner.invalidate();
    }
}
