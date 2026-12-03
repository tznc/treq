//! A Markdown file's preview, drawn block by block so a click on a block
//! comments on its source lines, as the send lightbox's preview does. Find
//! searches the blocks' rendered text in order.

use super::*;
use crate::gpui_shell::screen::terminal_send::{block_at_or_before, markdown_blocks};

impl FileBrowserView {
  /// The open file's Markdown blocks, as 1-based inclusive line ranges.
  pub(super) fn sync_blocks(&mut self) {
    let blocks = self
      .opened
      .as_ref()
      .filter(|_| self.selected.as_deref().is_some_and(is_markdown))
      .map(|o| markdown_blocks(&o.lines.iter().map(String::as_str).collect::<Vec<_>>()))
      .unwrap_or_default();
    self.blocks_list.reset(blocks.len());
    self.blocks = Rc::new(blocks);
  }

  /// Gives each block of the preview its text, made on first use.
  pub(super) fn sync_preview(&mut self, cx: &mut Context<Self>) {
    let Some(opened) = self.opened.clone().filter(|_| self.previewing()) else {
      return;
    };
    let blocks = self.blocks.clone();
    self.preview_doc.truncate(blocks.len());
    for (b, &(start, end)) in blocks.iter().enumerate() {
      let source = opened
        .lines
        .get(start - 1..end.min(opened.lines.len()))
        .map(|lines| lines.join("\n"))
        .unwrap_or_default();
      let text = super::super::code::prepared_markdown(&source);
      match self.preview_doc.get_mut(b) {
        Some(doc) if doc.text == text => {}
        Some(doc) => {
          doc.text = text.clone();
          doc.state.update(cx, |state, cx| state.set_text(&text, cx));
        }
        None => {
          let state = cx.new(|cx| TextViewState::markdown(&text, cx));
          // A parse that lands changes the text the matches index.
          let parsed = cx.observe(&state, move |view: &mut Self, state, cx| {
            let text = state.read(cx).rendered_text();
            let stale = view
              .preview_doc
              .get(b)
              .is_some_and(|doc| doc.searched.as_ref() != Some(&text));
            if stale && view.previewing() {
              view.index_matches(cx);
            }
          });
          self.preview_doc.push(PreviewDoc {
            state,
            text,
            searched: None,
            matches: Vec::new(),
            _parsed: parsed,
          });
        }
      }
    }
  }

  /// Every find match in the preview's blocks, in order.
  pub(super) fn index_preview(&mut self, cx: &mut Context<Self>) {
    self.sync_preview(cx);
    let query = self.search.applied.clone();
    let mut total = 0;
    for doc in &mut self.preview_doc {
      let text = doc.state.read(cx).rendered_text();
      doc.matches = if query.is_empty() {
        Vec::new()
      } else {
        match_ranges(text.as_str(), &query)
      };
      doc.searched = Some(text);
      total += doc.matches.len();
    }
    self.search.set_total(total);
    self.paint_preview(cx);
  }

  /// Marks the preview's matches, the current one stronger.
  fn paint_preview(&self, cx: &mut Context<Self>) {
    let primary = theme::palette(self.dark).primary;
    let current = self.search.current;
    let mut i = 0;
    for doc in &self.preview_doc {
      let marks: Vec<_> = doc
        .matches
        .iter()
        .map(|r| {
          let alpha = if i == current { 0.6 } else { 0.3 };
          i += 1;
          RangeHighlight::new(r.clone(), primary.opacity(alpha))
        })
        .collect();
      doc
        .state
        .update(cx, |state, cx| state.set_range_highlights(marks, cx))
        .warn_on_err("mark preview matches");
    }
  }

  /// Scrolls the current match's block into view.
  pub(super) fn reveal_preview(&mut self, cx: &mut Context<Self>) {
    self.paint_preview(cx);
    let mut left = self.search.current;
    for (b, doc) in self.preview_doc.iter().enumerate() {
      if let Some(range) = doc.matches.get(left).cloned() {
        self.blocks_list.scroll_to_reveal_item(b);
        doc
          .state
          .update(cx, |state, cx| state.reveal_range(range, cx))
          .warn_on_err("reveal preview match");
        return;
      }
      left -= doc.matches.len();
    }
  }

  fn block_range(&self, b: usize) -> Option<(u32, u32)> {
    let &(start, end) = self.blocks.get(b)?;
    Some((start as u32, end as u32))
  }

  /// A click picks the block's lines; Shift+click grows the selection to it.
  fn press_block(&mut self, b: usize, e: &MouseDownEvent, cx: &mut Context<Self>) {
    let Some((start, end)) = self.block_range(b) else {
      return;
    };
    let picked = match self.selection.filter(|_| e.modifiers.shift) {
      Some((s, t)) => (s.min(start), t.max(end)),
      None => (start, end),
    };
    self.selection = Some(picked);
    self.block_anchor = Some(picked);
    self.selecting = true;
    self.draft_open = false;
    self.draft_input = None;
    cx.stop_propagation();
    cx.notify();
  }

  fn drag_block(&mut self, b: usize, cx: &mut Context<Self>) {
    let (true, Some(anchor), Some((start, end))) =
      (self.selecting, self.block_anchor, self.block_range(b))
    else {
      return;
    };
    let next = Some((anchor.0.min(start), anchor.1.max(end)));
    if self.selection != next {
      self.selection = next;
      cx.notify();
    }
  }

  /// Letting go over blocks opens the comment box for what they cover.
  pub(super) fn end_block_drag(&mut self, cx: &mut Context<Self>) {
    if self.block_anchor.take().is_some() {
      self.add_comment(None, cx);
    }
  }

  /// A rendered block, tinted while picked or commented, with the comments
  /// that end in it and the comment box under it.
  pub(super) fn preview_block(&mut self, b: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
    let p = theme::palette(self.dark);
    let Some((start, end)) = self.block_range(b) else {
      return div().into_any_element();
    };
    let overlaps = |s: u32, e: u32| s <= end && start <= e;
    let comments = self.file_comments.clone();
    let commented = comments.iter().any(|c| overlaps(c.start_line, c.end_line));
    let selected = self.selection.is_some_and(|(s, e)| overlaps(s, e));
    let bg = line_fill(selected, commented, false, &p);
    let block = div()
      .selector(SharedString::from(format!("markdown-block-{b}")))
      .role(gpui::Role::Button)
      .aria_label(format!("Block {}", b + 1))
      .px_8()
      .py_1p5()
      .cursor_pointer()
      .when_some(bg, |this, bg| this.bg(bg))
      .when(bg.is_none(), |this| this.hover(move |s| s.bg(p.hover())))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, e: &MouseDownEvent, _, cx| view.press_block(b, e, cx)),
      )
      .on_mouse_move(cx.listener(move |view, _, _, cx| view.drag_block(b, cx)))
      .children(
        self
          .preview_doc
          .get(b)
          .map(|doc| super::super::code::markdown_from_state(&doc.state, self.dark)),
      )
      .test_support();
    let blocks = self.blocks.clone();
    let here = |line: u32| block_at_or_before(&blocks, line as usize) == Some(b);
    let under: Vec<&LineComment> = comments.iter().filter(|c| here(c.end_line)).collect();
    let input_here = self.draft_open && self.draft.as_ref().is_some_and(|d| here(d.end));
    if under.is_empty() && !input_here {
      return block.into_any_element();
    }
    div()
      .child(block)
      .child(self.comment_section(&under, input_here, &p, cx))
      .into_any_element()
  }
}
