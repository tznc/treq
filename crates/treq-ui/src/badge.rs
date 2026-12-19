//! Badges, counts and status dots. Color means state: a count is neutral
//! unless its things share one, and a problem shows once, as a dot.

use gpui::{div, prelude::*, App, Hsla, SharedString, Window};
use gpui_kit::base::TestSupportExt as _;

use crate::{text, theme::Palette, zpx, TextSize};

/// What a [`Badge`] or [`Dot`] says about its object.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tone {
  #[default]
  Neutral,
  Primary,
  Success,
  Warning,
  Danger,
  /// An open pull request.
  GitOpen,
  GitMerged,
  /// A closed pull request.
  GitClosed,
  /// Added lines, files and counts in a diff.
  DiffAdded,
  /// Removed lines, files and counts in a diff.
  DiffRemoved,
}

impl Tone {
  pub fn color(self, p: &Palette) -> Hsla {
    match self {
      Tone::Neutral => p.muted_foreground,
      Tone::Primary => p.primary,
      Tone::Success => p.success,
      Tone::Warning => p.warning,
      Tone::Danger => p.destructive,
      Tone::GitOpen => p.pr_open,
      Tone::GitMerged => p.pr_merged,
      Tone::GitClosed => p.pr_closed,
      Tone::DiffAdded => p.diff_added(),
      Tone::DiffRemoved => p.diff_removed(),
    }
  }

  /// The tone as text on the window background: the 400 shade in dark
  /// mode and the 700 shade in light, where the solid color is too faint.
  pub fn text(self, p: &Palette) -> Hsla {
    use crate::theme::tw;
    let (dark, light) = match self {
      Tone::Neutral => return p.muted_foreground,
      Tone::Primary => return p.primary,
      Tone::GitOpen | Tone::GitMerged | Tone::GitClosed | Tone::DiffAdded | Tone::DiffRemoved => {
        return self.color(p)
      }
      Tone::Success => (tw::GREEN_400, tw::GREEN_700),
      Tone::Warning => (tw::YELLOW_400, tw::YELLOW_700),
      Tone::Danger => (tw::RED_400, tw::RED_700),
    };
    tw::color(if p.dark { dark } else { light })
  }

  /// The fill behind a badge, an alert or a highlighted line.
  pub fn tint(self, p: &Palette) -> Hsla {
    self.color(p).opacity(if p.dark { 0.15 } else { 0.1 })
  }

  /// The border around a tinted area.
  pub fn border(self, p: &Palette) -> Hsla {
    self.color(p).opacity(0.4)
  }
}

/// A [`Badge`]'s icon size and its gap to the label.
pub const BADGE_ICON_SIZE: f32 = 12.;
pub const BADGE_ICON_GAP: f32 = 4.;

/// A short label in a pill, such as `Draft` or `PRO`: 20 tall, caption
/// text, the tone's color over its tint.
#[derive(IntoElement)]
pub struct Badge {
  label: SharedString,
  tone: Tone,
  /// A 12px icon before the label, in the label's colour.
  icon: Option<&'static str>,
  palette: Palette,
}

impl Badge {
  pub fn new(label: impl Into<SharedString>, palette: &Palette) -> Self {
    Self {
      label: label.into(),
      tone: Tone::Neutral,
      icon: None,
      palette: *palette,
    }
  }

  pub fn tone(mut self, tone: Tone) -> Self {
    self.tone = tone;
    self
  }

  pub fn icon(mut self, path: &'static str) -> Self {
    self.icon = Some(path);
    self
  }

  /// The pill's fill and label colours: the tone's text shade on its tint.
  fn colors(&self) -> (Hsla, Hsla) {
    let p = &self.palette;
    match self.tone {
      Tone::Neutral => (p.muted, p.foreground),
      tone => (tone.tint(p), tone.text(p)),
    }
  }
}

impl RenderOnce for Badge {
  fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
    let (bg, fg) = self.colors();
    pill(cx)
      .px(zpx(6.))
      .gap(zpx(BADGE_ICON_GAP))
      .bg(bg)
      .text_color(fg)
      .when_some(self.icon, |this, path| {
        this.child(crate::icon(path, BADGE_ICON_SIZE, fg))
      })
      .child(self.label)
  }
}

/// A number of things, such as changed files on a tab: a neutral pill
/// in the UI font, or its tone's tint where the things share a state,
/// such as uncommitted changes.
#[derive(IntoElement)]
pub struct Count {
  count: usize,
  tone: Tone,
  palette: Palette,
  /// On a selected fill: no pill, the number in this (the label's) colour.
  on_selected: Option<Hsla>,
}

impl Count {
  pub fn new(count: usize, palette: &Palette) -> Self {
    Self {
      count,
      tone: Tone::Neutral,
      palette: *palette,
      on_selected: None,
    }
  }

  pub fn tone(mut self, tone: Tone) -> Self {
    self.tone = tone;
    self
  }

  /// The pill's fill and text colours.
  fn colors(&self) -> (Hsla, Hsla) {
    let p = &self.palette;
    match (self.on_selected, self.tone) {
      (Some(label), Tone::Neutral) => (gpui::transparent_black(), label.opacity(0.75)),
      (_, Tone::Neutral) => (p.muted, p.muted_foreground),
      (_, tone) => (tone.tint(p), tone.text(p)),
    }
  }

  /// Sits on a selected fill: drops the pill and takes the label's colour,
  /// so a neutral pill doesn't muddy the fill.
  pub fn on_selected(mut self, label: Hsla) -> Self {
    self.on_selected = Some(label);
    self
  }

  /// The count as shown, capped so the pill keeps its width.
  pub fn label(&self) -> SharedString {
    if self.count > 999 {
      "999+".into()
    } else {
      self.count.to_string().into()
    }
  }
}

impl RenderOnce for Count {
  fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
    let (bg, fg) = self.colors();
    pill(cx)
      .min_w(zpx(20.))
      .px(zpx(6.))
      .justify_center()
      .bg(bg)
      .text_color(fg)
      .child(self.label())
  }
}

/// A 6px status dot, one per object, after its name. `label` names the
/// state ("Conflict", "Uncommitted changes"): hovering the dot shows it as
/// a tooltip, and screen readers read it, since a color alone says nothing.
#[derive(IntoElement)]
pub struct Dot {
  tone: Tone,
  label: SharedString,
  palette: Palette,
  word: bool,
}

impl Dot {
  pub fn new(tone: Tone, label: impl Into<SharedString>, palette: &Palette) -> Self {
    Self {
      tone,
      label: label.into(),
      palette: *palette,
      word: false,
    }
  }

  /// Shows the label as a word after the dot, where nothing can hover
  /// (a phone).
  pub fn with_word(mut self) -> Self {
    self.word = true;
    self
  }
}

impl RenderOnce for Dot {
  fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
    let label = self.label.clone();
    let word = self.word.then(|| {
      caption(div(), cx)
        .text_color(self.tone.text(&self.palette))
        .whitespace_nowrap()
        .child(self.label.clone())
    });
    let dot = div()
      .id(gpui::ElementId::Name(format!("dot-{}", self.label).into()))
      .role(gpui::Role::Image)
      .aria_label(self.label)
      .flex_none()
      .size(zpx(6.))
      .rounded_full()
      .bg(self.tone.color(&self.palette))
      .tooltip(move |window, cx| {
        gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx)
      })
      .test_support();
    match word {
      Some(word) => div()
        .flex()
        .flex_none()
        .items_center()
        .gap(zpx(4.))
        .child(dot)
        .child(word)
        .into_any_element(),
      None => dot.into_any_element(),
    }
  }
}

/// `el` at caption size for the app's density.
pub(crate) fn caption<E: Styled>(el: E, cx: &App) -> E {
  match cx
    .try_global::<crate::theme::Density>()
    .copied()
    .unwrap_or_default()
  {
    // Short label (['badge']): 11px is fine.
    // ast-grep-ignore: gpui-text-xs-short-label-only
    crate::theme::Density::Desktop => text(el, TextSize::Xs),
    density => {
      let size = density.caption();
      el.text_size(zpx(size)).line_height(zpx(size + 5.))
    }
  }
}

fn pill(cx: &App) -> gpui::Div {
  caption(div(), cx)
    .flex()
    .flex_none()
    .items_center()
    .h(zpx(20.))
    .rounded_full()
    .font_weight(gpui::FontWeight::MEDIUM)
    .whitespace_nowrap()
}

#[cfg(test)]
mod tests {
  /// Diff tones paint with the diff tokens, never the state green or red.
  #[test]
  fn diff_tones_use_the_diff_tokens() {
    for dark in [false, true] {
      let p = crate::theme::palette(dark);
      assert_eq!(super::Tone::DiffAdded.color(&p), p.diff_added());
      assert_eq!(super::Tone::DiffRemoved.color(&p), p.diff_removed());
      assert_eq!(super::Tone::DiffAdded.text(&p), p.diff_added());
    }
  }
  use super::*;
  use crate::theme;

  #[test]
  fn test_badge_builder() {
    let p = theme::palette(true);
    let badge = Badge::new("Draft", &p).tone(Tone::GitMerged);
    assert_eq!(badge.tone, Tone::GitMerged);
    assert_eq!(badge.icon, None);
    let badge = badge.icon(theme::ICON_MERGE);
    assert_eq!(badge.icon, Some(theme::ICON_MERGE));
    assert_eq!(Tone::GitMerged.color(&p), p.pr_merged);
    assert_eq!(Tone::default().color(&p), p.muted_foreground);
    assert_eq!(Tone::Danger.text(&p), theme::tw::color(theme::tw::RED_400));
    assert_eq!(
      Tone::Danger.text(&theme::palette(false)),
      theme::tw::color(theme::tw::RED_700)
    );
  }

  #[test]
  fn test_dot_builder() {
    let p = theme::palette(false);
    let dot = Dot::new(Tone::Danger, "Conflict", &p);
    assert_eq!(dot.tone, Tone::Danger);
    assert_eq!(dot.label.as_ref(), "Conflict");
    assert!(!dot.word);
    // A dot on a phone shows its label as a word beside it.
    assert!(Dot::new(Tone::Danger, "Conflicts", &p).with_word().word);
  }

  /// A toned badge's label is the tone's text shade, readable on its tint,
  /// as a count's is.
  #[test]
  fn badge_label_uses_the_tone_text_shade() {
    for dark in [false, true] {
      let p = theme::palette(dark);
      for tone in [Tone::Warning, Tone::Success, Tone::Danger, Tone::GitMerged] {
        assert_eq!(
          Badge::new("x", &p).tone(tone).colors(),
          (tone.tint(&p), tone.text(&p))
        );
      }
      assert_eq!(Badge::new("x", &p).colors(), (p.muted, p.foreground));
    }
  }

  #[test]
  fn counts_cap_at_three_digits() {
    let p = theme::palette(false);
    assert_eq!(Count::new(7, &p).label().as_ref(), "7");
    assert_eq!(Count::new(999, &p).label().as_ref(), "999");
    assert_eq!(Count::new(1000, &p).label().as_ref(), "999+");
  }
}
