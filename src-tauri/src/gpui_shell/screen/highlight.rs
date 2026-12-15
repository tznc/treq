//! Syntax highlighting for diff lines, in the colors React gets from Prism:
//! `prism-vs` in light mode and `prism-vsc-dark-plus` in dark mode.
//!
//! React highlights each diff line on its own (`HighlightedLine`), so this
//! does too: a line is parsed from a fresh state, and its spans are cached
//! by language and text because a diff redraws on every hover.

use crate::result_ext::ResultExt;
use std::{
  cell::RefCell,
  collections::HashMap,
  hash::{BuildHasher, BuildHasherDefault, Hasher, RandomState},
  ops::Range,
  rc::Rc,
  sync::LazyLock,
};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};
use tauri_plugin_gpui::gpui::{
  rgb, FontStyle, FontWeight, HighlightStyle, Hsla, SharedString, StyledText,
};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// The cache holds at most about this many bytes of lines and spans, which
/// a long review session reaches without holding much memory. A count
/// would let a few thousand minified lines hold gigabytes.
const CACHE_MAX_BYTES: usize = 16 << 20;

/// Lines longer than this (minified code) are drawn plain: syntect takes
/// 23 ms on 5,000 characters of JavaScript and 92 ms on 20,000, on the
/// main thread, and a line this long is not read for its colors.
const LONG_LINE: usize = 2_000;

/// What Prism would call a span, reduced to what the two themes color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Token {
  Comment,
  String,
  Number,
  Boolean,
  Constant,
  Keyword,
  /// `if`, `return`, `import`: purple in vsc-dark-plus for JavaScript.
  ControlFlow,
  Function,
  ClassName,
  Property,
  Tag,
  AttrName,
  Regex,
  Escape,
  /// A Markdown heading's text: Prism's `title important`.
  Title,
  /// Markdown inline code, which Prism aliases to `keyword`.
  Code,
  Bold,
  Italic,
  /// Text an enclosing scope would color, which Prism leaves plain (a
  /// heading's `#`).
  Plain,
}

pub(super) type Spans = Rc<Vec<(Range<usize>, Token)>>;

/// A highlighted line: its text, which [`styled`] draws without copying
/// it again, and its spans.
#[derive(Clone)]
struct Line {
  language: &'static str,
  text: SharedString,
  spans: Spans,
}

impl Line {
  /// What the cache holds for the line: its text, its spans and the map's
  /// entry.
  fn weight(&self) -> usize {
    const ENTRY: usize = 64;
    ENTRY + self.text.len() + self.spans.len() * std::mem::size_of::<(Range<usize>, Token)>()
  }

  fn is(&self, language: &str, text: &str) -> bool {
    self.language == language && self.text.as_ref() == text
  }
}

/// The map's keys are already hashes, and are used as they are.
#[derive(Default)]
struct Prehashed(u64);

impl Hasher for Prehashed {
  fn finish(&self) -> u64 {
    self.0
  }

  fn write(&mut self, bytes: &[u8]) {
    for b in bytes {
      self.0 = self.0.rotate_left(8) ^ u64::from(*b);
    }
  }

  fn write_u64(&mut self, n: u64) {
    self.0 = n;
  }
}

type Lines = HashMap<u64, Line, BuildHasherDefault<Prehashed>>;

/// Lines by a hash of their language and text, so a hit allocates nothing.
/// Lines go into `current`; once it weighs half of [`CACHE_MAX_BYTES`] it
/// becomes `previous`, and a line found there moves back. A full cache so
/// drops only lines not drawn for a while, never the ones on screen.
#[derive(Default)]
struct Cache {
  current: Lines,
  /// The bytes `current` holds, by [`Line::weight`].
  weight: usize,
  previous: Lines,
  hasher: RandomState,
}

impl Cache {
  fn get<R>(
    &mut self,
    key: u64,
    language: &str,
    text: &str,
    read: impl FnOnce(&Line) -> R,
  ) -> Option<R> {
    if let Some(line) = self.current.get(&key) {
      // Another line with the same hash is a miss, and is replaced.
      return line.is(language, text).then(|| read(line));
    }
    let line = self.previous.remove(&key)?;
    if !line.is(language, text) {
      return None;
    }
    let out = read(&line);
    self.insert(key, line);
    Some(out)
  }

  fn insert(&mut self, key: u64, line: Line) {
    if self.weight >= CACHE_MAX_BYTES / 2 {
      self.previous = std::mem::take(&mut self.current);
      self.weight = 0;
    }
    self.weight += line.weight();
    if let Some(replaced) = self.current.insert(key, line) {
      self.weight -= replaced.weight();
    }
  }
}

thread_local! {
  static HUNKS: RefCell<HunkCache> = RefCell::new(HunkCache::default());
  static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
  /// What each scope maps to, by whether the file is JavaScript: a scope's
  /// name is built and matched once.
  static TOKENS: RefCell<HashMap<(Scope, bool), Option<Token>>> = RefCell::new(HashMap::new());
}

/// The language React's `getLanguageFromPath` picks for a file, as the
/// syntect token that finds its grammar; `None` leaves the file plain.
pub(super) fn language(path: &str) -> Option<&'static str> {
  let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
  Some(match ext.as_str() {
    "bash" | "sh" | "zsh" => "sh",
    "c" | "h" => "c",
    "cc" | "cpp" | "hpp" => "cpp",
    "css" => "css",
    "erl" | "hrl" => "erl",
    "ex" | "exs" => "ex",
    "go" => "go",
    "htm" | "html" => "html",
    "java" => "java",
    "js" | "mjs" => "js",
    "json" => "json",
    "jsx" => "js",
    "md" => "md",
    "py" => "py",
    "rb" => "rb",
    "rs" => "rs",
    "scss" => "scss",
    "sql" => "sql",
    "svg" | "xml" => "xml",
    "ts" => "ts",
    "tsx" => "tsx",
    "yaml" | "yml" => "yaml",
    _ => return None,
  })
}

fn syntax(language: &str) -> Option<&'static SyntaxReference> {
  SYNTAXES
    .find_syntax_by_extension(language)
    .or_else(|| SYNTAXES.find_syntax_by_token(language))
}

/// Every [`language`]'s token, for [`warm`].
const LANGUAGES: &[&str] = &[
  "sh", "c", "cpp", "css", "erl", "ex", "go", "html", "java", "js", "json", "md", "py", "rb", "rs",
  "scss", "sql", "xml", "ts", "tsx", "yaml",
];

/// Loads the grammars and compiles the regexes a first line of each
/// language needs, so the first diff drawn doesn't do it on the main
/// thread. Grammars compile their patterns lazily and keep them in the
/// shared [`SYNTAXES`], so parsing on any thread warms them for all.
pub fn warm() {
  const LINE: &str = "let x = f(\"a\", 1); // b";
  for language in LANGUAGES {
    if let Some(syntax) = syntax(language) {
      parse(language, syntax, LINE);
    }
  }
}

/// Token spans of one line, byte ranges into `line`.
pub(super) fn spans(language: &'static str, line: &str) -> Spans {
  highlighted(language, line, |l| l.spans.clone())
}

/// One file's hunk spans, each worked out the first time a row asks for
/// it. A row reading [`hunk_spans`] itself would hash its whole hunk to
/// find the cached spans, on every frame.
pub(super) struct FileSpans {
  language: Option<&'static str>,
  hunks: Vec<std::cell::OnceCell<Rc<Vec<Spans>>>>,
}

impl FileSpans {
  pub(super) fn new(path: &str, hunks: usize) -> Self {
    Self {
      language: language(path),
      hunks: (0..hunks).map(|_| std::cell::OnceCell::new()).collect(),
    }
  }

  /// Hunk `h`'s spans, from `lines` the first time; `None` for a language
  /// with no highlighting.
  pub(super) fn hunk(&self, h: usize, lines: &[String]) -> Option<Rc<Vec<Spans>>> {
    let language = self.language?;
    let cell = self.hunks.get(h)?;
    Some(cell.get_or_init(|| hunk_spans(language, lines)).clone())
  }
}

#[cfg(test)]
thread_local! {
  static HUNK_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times [`hunk_spans`] was asked for a hunk's spans on this
/// thread. Each ask hashes every line of the hunk.
#[cfg(test)]
pub(super) fn hunk_lookups() -> usize {
  HUNK_LOOKUPS.with(std::cell::Cell::get)
}

/// Hunks longer than this are highlighted line by line, so the first draw
/// of a huge hunk doesn't parse all of it on the main thread at once.
const HUNK_MAX_LINES: usize = 2_000;

/// Token spans of each hunk line, past its `+`/`-`/` ` marker. Removed
/// lines continue the old side and added lines the new one, so a heredoc,
/// docstring or block comment opened above a line still colors it.
pub(super) fn hunk_spans(language: &'static str, lines: &[String]) -> Rc<Vec<Spans>> {
  #[cfg(test)]
  HUNK_LOOKUPS.with(|n| n.set(n.get() + 1));
  let per_line = || {
    Rc::new(
      lines
        .iter()
        .map(|l| spans(language, l.get(1..).unwrap_or("")))
        .collect(),
    )
  };
  let Some(syntax) = syntax(language).filter(|_| lines.len() <= HUNK_MAX_LINES) else {
    return per_line();
  };
  let key = HUNKS.with(|c| {
    let c = c.borrow();
    let key = c.hasher.hash_one((language, lines));
    c.hunks.get(&key).cloned().ok_or(key)
  });
  let key = match key {
    Ok(hit) => return hit,
    Err(key) => key,
  };
  // `\ No newline at end of file` is on neither side, and stays plain.
  let mut out: Vec<Spans> = vec![Rc::default(); lines.len()];
  // Context lines are on both sides, and keep the new side's spans.
  for side in *b"-+" {
    let on_side: Vec<usize> = (0..lines.len())
      .filter(|&i| {
        let marker = lines[i].bytes().next().unwrap_or(b' ');
        marker == b' ' || marker == side
      })
      .collect();
    let texts: Vec<&str> = on_side
      .iter()
      .map(|&i| lines[i].get(1..).unwrap_or(""))
      .collect();
    for (i, spans) in on_side
      .into_iter()
      .zip(side_spans(language, syntax, &texts))
    {
      out[i] = Rc::new(spans);
    }
  }
  let out = Rc::new(out);
  HUNKS.with(|c| c.borrow_mut().insert(key, lines, out.clone()));
  out
}

/// One side's lines, each continuing the state the line above left.
///
/// A hunk can start inside a heredoc or block comment, and its closing
/// `"""` then reads as an opener and the code after it as text. So when
/// the side ends inside a string or comment that a line without letters
/// or digits opened, that line is taken as the closer and the lines after
/// it are read again from the state before it.
fn side_spans(
  language: &str,
  syntax: &SyntaxReference,
  lines: &[&str],
) -> Vec<Vec<(Range<usize>, Token)>> {
  let mut side = Side::new(syntax);
  let mut opened: Option<(usize, Side)> = None;
  let mut out = Vec::with_capacity(lines.len());
  for (i, text) in lines.iter().enumerate() {
    let before = (opened.is_none() && !side.in_text()).then(|| side.clone());
    out.push(side.parse(language, text));
    if let Some(before) = before.filter(|_| side.in_text()) {
      opened = Some((i, before));
    }
  }
  let closer = opened.filter(|(i, _)| side.in_text() && !lines[*i].contains(char::is_alphanumeric));
  if let Some((i, mut side)) = closer {
    for (spans, text) in out.iter_mut().zip(lines).skip(i + 1) {
      *spans = side.parse(language, text);
    }
  }
  out
}

/// Hunks' spans by a hash of their language and lines, cleared once they
/// hold about half of [`CACHE_MAX_BYTES`].
#[derive(Default)]
struct HunkCache {
  hunks: HashMap<u64, Rc<Vec<Spans>>, BuildHasherDefault<Prehashed>>,
  weight: usize,
  hasher: RandomState,
}

impl HunkCache {
  fn insert(&mut self, key: u64, lines: &[String], spans: Rc<Vec<Spans>>) {
    if self.weight >= CACHE_MAX_BYTES / 2 {
      self.hunks.clear();
      self.weight = 0;
    }
    let token = std::mem::size_of::<(Range<usize>, Token)>();
    self.weight += 64 + spans.iter().map(|s| 16 + s.len() * token).sum::<usize>() + lines.len() * 8;
    self.hunks.insert(key, spans);
  }
}

/// `read` of `line`'s cache entry, highlighting it first on a miss.
fn highlighted<R>(language: &'static str, line: &str, read: impl Fn(&Line) -> R) -> R {
  if line.len() > LONG_LINE {
    return read(&Line {
      language,
      text: SharedString::from(line.to_string()),
      spans: Rc::default(),
    });
  }
  let key = CACHE.with(|c| {
    let mut c = c.borrow_mut();
    let key = c.hasher.hash_one((language, line));
    c.get(key, language, line, &read).ok_or(key)
  });
  let key = match key {
    Ok(hit) => return hit,
    Err(key) => key,
  };
  let entry = Line {
    language,
    text: SharedString::from(line.to_string()),
    spans: Rc::new(
      syntax(language)
        .map(|s| parse(language, s, line))
        .unwrap_or_default(),
    ),
  };
  let out = read(&entry);
  CACHE.with(|c| c.borrow_mut().insert(key, entry));
  out
}

fn parse(language: &str, syntax: &SyntaxReference, line: &str) -> Vec<(Range<usize>, Token)> {
  let mut side = Side::new(syntax);
  side.parse(language, line)
}

/// One side of a diff: the parser's state after the lines read so far.
#[derive(Clone)]
struct Side {
  state: ParseState,
  scopes: ScopeStack,
}

impl Side {
  fn new(syntax: &SyntaxReference) -> Self {
    Side {
      state: ParseState::new(syntax),
      scopes: ScopeStack::new(),
    }
  }

  /// `line`'s spans. A long line is left plain, and the state as it was.
  fn parse(&mut self, language: &str, line: &str) -> Vec<(Range<usize>, Token)> {
    if line.len() > LONG_LINE {
      return Vec::new();
    }
    parse_from(&mut self.state, &mut self.scopes, language, line)
  }

  /// Whether the lines read so far left a string or comment open.
  fn in_text(&self) -> bool {
    self
      .scopes
      .scopes
      .iter()
      .any(|s| matches!(token(*s, false), Some(Token::String | Token::Comment)))
  }
}

fn parse_from(
  state: &mut ParseState,
  scopes: &mut ScopeStack,
  language: &str,
  line: &str,
) -> Vec<(Range<usize>, Token)> {
  let mut out: Vec<(Range<usize>, Token)> = Vec::new();
  let text = format!("{line}\n");
  let Ok(ops) = state.parse_line(&text, &SYNTAXES) else {
    return out;
  };
  let js = matches!(language, "js" | "ts" | "tsx");
  let mut push = |range: Range<usize>, scopes: &ScopeStack| {
    let range = range.start.min(line.len())..range.end.min(line.len());
    if range.is_empty() {
      return;
    }
    let Some(token) = scopes.scopes.iter().rev().find_map(|s| token(*s, js)) else {
      return;
    };
    match out.last_mut() {
      Some((last, t)) if last.end == range.start && *t == token => last.end = range.end,
      _ => out.push((range, token)),
    }
  };
  let mut cursor = 0;
  for (index, op) in ops {
    push(cursor..index, scopes);
    scopes.apply(&op).best_effort();
    cursor = index;
  }
  push(cursor..text.len(), scopes);
  out
}

/// [`token_of`], remembered.
fn token(scope: Scope, js: bool) -> Option<Token> {
  TOKENS.with(|t| {
    *t.borrow_mut()
      .entry((scope, js))
      .or_insert_with(|| token_of(scope, js))
  })
}

/// Maps a TextMate scope onto the Prism token that colors the same thing.
fn token_of(scope: Scope, js: bool) -> Option<Token> {
  let scope = scope.build_string();
  let is = |prefix: &str| {
    scope == prefix
      || scope
        .strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('.'))
  };
  Some(if is("punctuation.definition.heading") {
    Token::Plain
  } else if is("comment") || is("punctuation.definition.comment") {
    Token::Comment
  } else if is("constant.character.escape") {
    Token::Escape
  } else if is("string.regexp") {
    Token::Regex
  } else if is("string") || is("punctuation.definition.string") {
    Token::String
  } else if is("constant.numeric") {
    Token::Number
  } else if is("constant.language.boolean") {
    Token::Boolean
  } else if is("constant.language") {
    // `null`, `undefined`, `None`: Prism lexes these as keywords.
    Token::Keyword
  } else if is("constant.other") || is("entity.name.constant") || is("support.constant") {
    Token::Constant
  } else if is("markup.heading") || is("entity.name.section") {
    Token::Title
  } else if is("markup.raw.inline") {
    Token::Code
  } else if is("markup.bold") {
    Token::Bold
  } else if is("markup.italic") {
    Token::Italic
  } else if is("keyword.operator") || is("punctuation") {
    return None;
  } else if js && (is("keyword.control") || is("keyword.import") || is("keyword.export")) {
    Token::ControlFlow
  } else if is("keyword") || is("storage") {
    Token::Keyword
  } else if is("entity.name.function") || is("support.function") || is("variable.function") {
    Token::Function
  } else if is("entity.name.type")
    || is("entity.name.class")
    || is("entity.name.struct")
    || is("entity.name.enum")
    || is("entity.name.trait")
    || is("entity.other.inherited-class")
    || is("support.class")
    || is("support.type") && !is("support.type.property-name")
  {
    Token::ClassName
  } else if is("support.type.property-name") || is("entity.name.tag.yaml") {
    Token::Property
  } else if is("entity.name.tag") {
    Token::Tag
  } else if is("entity.other.attribute-name") {
    Token::AttrName
  } else {
    return None;
  })
}

/// The token's color in the Prism theme for `dark`; `None` keeps the text
/// color, as Prism does for punctuation and operators.
pub(super) fn color(token: Token, dark: bool) -> Option<Hsla> {
  let hex = if dark {
    match token {
      Token::Comment => 0x6a9955,
      Token::String => 0xce9178,
      Token::Number => 0xb5cea8,
      Token::Boolean | Token::Keyword | Token::Tag => 0x569cd6,
      Token::ControlFlow => 0xc586c0,
      Token::Function => 0xdcdcaa,
      Token::ClassName => 0x4ec9b0,
      Token::Constant | Token::Property | Token::AttrName => 0x9cdcfe,
      Token::Regex => 0xd16969,
      Token::Escape => 0xd7ba7d,
      Token::Title | Token::Code => 0x569cd6,
      Token::Bold | Token::Italic | Token::Plain => return None,
    }
  } else {
    match token {
      Token::Comment => 0x008000,
      Token::String | Token::Escape => 0xa31515,
      Token::Number | Token::Boolean | Token::Constant => 0x36acaa,
      Token::Keyword | Token::ControlFlow => 0x0000ff,
      Token::Function => return None,
      Token::ClassName => 0x2b91af,
      Token::Tag => 0x800000,
      Token::Property | Token::AttrName | Token::Regex => 0xff0000,
      Token::Title => 0xee9900,
      Token::Code => 0x0000ff,
      Token::Bold | Token::Italic | Token::Plain => return None,
    }
  };
  Some(rgb(hex).into())
}

/// `line` drawn with its highlights; plain when the file has no language.
pub(super) fn styled(line: &str, language: Option<&'static str>, dark: bool) -> StyledText {
  let (text, styles) = text_and_styles(line, language, dark);
  StyledText::new(text).with_highlights(styles)
}

/// [`styled`] with `marks` painted behind the text (search matches).
pub(super) fn styled_marked(
  line: &str,
  language: Option<&'static str>,
  dark: bool,
  marks: &[(Range<usize>, Hsla)],
) -> StyledText {
  let (text, styles) = text_and_styles(line, language, dark);
  StyledText::new(text).with_highlights(overlay(styles, marks))
}

/// `line` as drawn, from the cache when it has a language, and its styles.
fn text_and_styles(
  line: &str,
  language: Option<&'static str>,
  dark: bool,
) -> (SharedString, Vec<(Range<usize>, HighlightStyle)>) {
  let Some(language) = language else {
    return (SharedString::from(line.to_string()), Vec::new());
  };
  let (text, spans) = highlighted(language, line, |l| (l.text.clone(), l.spans.clone()));
  (text, styles(&spans, dark))
}

/// [`styled_marked`] with spans from [`hunk_spans`], which know the lines
/// above; plain when there are none.
pub(super) fn styled_spans_marked(
  line: &str,
  spans: Option<&Spans>,
  dark: bool,
  marks: &[(Range<usize>, Hsla)],
) -> StyledText {
  let styles = spans
    .map(|s| {
      // A line drawn as " " for an empty one has no spans past its end.
      let s: Vec<_> = s
        .iter()
        .filter(|(r, _)| r.end <= line.len())
        .cloned()
        .collect();
      styles(&s, dark)
    })
    .unwrap_or_default();
  StyledText::new(SharedString::from(line.to_string())).with_highlights(overlay(styles, marks))
}

fn styles(spans: &[(Range<usize>, Token)], dark: bool) -> Vec<(Range<usize>, HighlightStyle)> {
  spans
    .iter()
    .filter_map(|(range, token)| {
      let italic = *token == Token::Italic || *token == Token::Comment && !dark;
      // Only prism-vs makes these bold.
      let bold = matches!(token, Token::Title | Token::Bold) && !dark;
      let color = color(*token, dark);
      (color.is_some() || italic || bold).then(|| {
        (
          range.clone(),
          HighlightStyle {
            color,
            font_style: italic.then_some(FontStyle::Italic),
            font_weight: bold.then_some(FontWeight::BOLD),
            ..Default::default()
          },
        )
      })
    })
    .collect()
}

/// Splits sorted, disjoint `styles` at the `marks`' edges so each piece
/// carries both: `StyledText` takes no overlapping ranges.
fn overlay(
  styles: Vec<(Range<usize>, HighlightStyle)>,
  marks: &[(Range<usize>, Hsla)],
) -> Vec<(Range<usize>, HighlightStyle)> {
  if marks.is_empty() {
    return styles;
  }
  let mut edges: Vec<usize> = styles
    .iter()
    .flat_map(|(r, _)| [r.start, r.end])
    .chain(marks.iter().flat_map(|(r, _)| [r.start, r.end]))
    .collect();
  edges.sort_unstable();
  edges.dedup();
  let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
  for pair in edges.windows(2) {
    let piece = pair[0]..pair[1];
    let token = styles
      .iter()
      .find(|(r, _)| r.start <= piece.start && piece.end <= r.end)
      .map(|(_, s)| *s);
    let mark = marks
      .iter()
      .find(|(r, _)| r.start <= piece.start && piece.end <= r.end)
      .map(|(_, c)| *c);
    if token.is_none() && mark.is_none() {
      continue;
    }
    let mut style = token.unwrap_or_default();
    style.background_color = mark;
    out.push((piece, style));
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tokens<'a>(language: &'static str, line: &'a str) -> Vec<(&'a str, Token)> {
    spans(language, line)
      .iter()
      .map(|(r, t)| (&line[r.clone()], *t))
      .collect()
  }

  #[test]
  fn marks_split_the_tokens_they_cross() {
    let bold = HighlightStyle {
      font_weight: Some(FontWeight::BOLD),
      ..Default::default()
    };
    let red: Hsla = rgb(0xff0000).into();
    let out = overlay(vec![(0..4, bold)], &[(2..6, red)]);
    let ranges: Vec<_> = out.iter().map(|(r, _)| r.clone()).collect();
    assert_eq!(ranges, vec![0..2, 2..4, 4..6]);
    assert_eq!(out[0].1.background_color, None);
    assert_eq!(out[1].1.background_color, Some(red));
    assert_eq!(out[1].1.font_weight, Some(FontWeight::BOLD));
    assert_eq!(out[2].1.font_weight, None);
  }

  #[test]
  fn a_full_cache_keeps_the_lines_read_since() {
    let mut cache = Cache::default();
    let line = |text: &str| Line {
      language: "rs",
      text: text.to_string().into(),
      spans: Rc::default(),
    };
    cache.insert(0, line("kept"));
    cache.insert(1, line("dropped"));
    let count = 2 * CACHE_MAX_BYTES as u64 / line("other").weight() as u64;
    for i in 2..count {
      cache.insert(i, line("other"));
      if i % 1000 == 0 {
        assert!(cache.get(0, "rs", "kept", |_| ()).is_some());
      }
    }
    assert!(cache.get(0, "rs", "kept", |_| ()).is_some());
    assert!(cache.get(1, "rs", "dropped", |_| ()).is_none());
    // Another text or language with the same hash is not taken for the line.
    assert!(cache.get(0, "rs", "collides", |_| ()).is_none());
    assert!(cache.get(0, "ts", "kept", |_| ()).is_none());
    let held: usize = [&cache.current, &cache.previous]
      .into_iter()
      .flat_map(|lines| lines.values())
      .map(Line::weight)
      .sum();
    assert!(held <= CACHE_MAX_BYTES, "{held} bytes held");
  }

  #[test]
  fn long_lines_weigh_what_they_hold() {
    let mut cache = Cache::default();
    let spans: Spans = Rc::new(vec![(0..1, Token::Keyword); 3_000]);
    let line = Line {
      language: "js",
      text: "x".repeat(LONG_LINE).into(),
      spans,
    };
    let weight = line.weight();
    assert!(weight > 3_000 * 24 + LONG_LINE);
    for key in 0..(CACHE_MAX_BYTES / weight * 4) as u64 {
      cache.insert(key, line.clone());
    }
    assert!(cache.current.len() + cache.previous.len() < CACHE_MAX_BYTES / weight + 2);
  }

  /// `cargo test highlight::tests::first_draw_of_a_long_line -- --ignored --nocapture`
  #[test]
  #[ignore = "measurement"]
  fn first_draw_of_a_long_line_cost() {
    for chars in [1_000usize, 1_900, 2_100, 5_000, 20_000] {
      let line: String = "var a=function(b){return b+1},c=\"s\";".repeat(chars / 35 + 1);
      let line = &line[..chars];
      let started = std::time::Instant::now();
      let n = spans("js", line).len();
      println!("{chars} chars: {:?}, {n} spans", started.elapsed());
    }
  }

  #[test]
  fn long_lines_are_left_plain() {
    let long = format!("let s = \"{}\";", "a".repeat(LONG_LINE));
    assert!(spans("rs", &long).is_empty());
    assert!(!spans("rs", "let s = 1;").is_empty());
  }

  #[test]
  fn picks_the_language_react_does() {
    assert_eq!(language("src/a.tsx"), Some("tsx"));
    assert_eq!(language("x.YML"), Some("yaml"));
    assert_eq!(language("Makefile"), None);
    assert_eq!(language("notes.txt"), None);
  }

  #[test]
  fn every_language_has_a_grammar() {
    for ext in [
      "a.sh", "a.c", "a.cpp", "a.css", "a.erl", "a.ex", "a.go", "a.html", "a.java", "a.js",
      "a.json", "a.jsx", "a.md", "a.py", "a.rb", "a.rs", "a.scss", "a.sql", "a.xml", "a.ts",
      "a.tsx", "a.yaml",
    ] {
      let lang = language(ext).unwrap();
      assert!(syntax(lang).is_some(), "{ext} has no grammar");
    }
  }

  #[test]
  fn highlights_rust_keywords_strings_and_comments() {
    let t = tokens("rs", "let s = \"hi\"; // note");
    assert!(t.contains(&("let", Token::Keyword)), "{t:?}");
    assert!(t.contains(&("\"hi\"", Token::String)), "{t:?}");
    assert!(t.contains(&("// note", Token::Comment)), "{t:?}");
  }

  #[test]
  fn javascript_control_flow_is_its_own_token() {
    let t = tokens("ts", "return 42;");
    assert!(t.contains(&("return", Token::ControlFlow)), "{t:?}");
    assert!(t.contains(&("42", Token::Number)), "{t:?}");
  }

  #[test]
  fn markdown_headings_and_inline_code() {
    let t = tokens("md", "# Logout");
    assert!(t.contains(&(" Logout", Token::Title)), "{t:?}");
    assert!(
      !t.iter().any(|(s, k)| s.contains('#') && *k == Token::Title),
      "{t:?}"
    );
    let t = tokens("md", "Call `logout()` now");
    assert!(t.contains(&("`logout()`", Token::Code)), "{t:?}");
  }

  /// Each hunk line's tokens, with the `+`/`-`/` ` marker dropped.
  fn hunk_tokens(language: &'static str, lines: &[&str]) -> Vec<Vec<(String, Token)>> {
    let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let spans = hunk_spans(language, &lines);
    lines
      .iter()
      .zip(spans.iter())
      .map(|(line, spans)| {
        let text = line.get(1..).unwrap_or("");
        spans
          .iter()
          .map(|(r, t)| (text[r.clone()].to_string(), *t))
          .collect()
      })
      .collect()
  }

  #[test]
  fn a_heredoc_spans_the_hunk_lines() {
    let t = hunk_tokens(
      "ex",
      &[
        "+  @doc \"\"\"",
        "+  Compares the reconciled tables.",
        "+  \"\"\"",
        "+  def compare(repo), do: repo",
      ],
    );
    let body = &t[1];
    assert_eq!(body.len(), 1, "{body:?}");
    assert!(body[0].0.contains("Compares"), "{body:?}");
    let doc = body[0].1;
    assert!(matches!(doc, Token::String | Token::Comment), "{body:?}");
    assert!(t[2].iter().all(|(_, k)| *k == doc), "{:?}", t[2]);
    assert!(t[3].contains(&("def".into(), Token::Keyword)), "{:?}", t[3]);
  }

  #[test]
  fn a_hunk_starting_on_a_closing_heredoc_reads_on_as_code() {
    let t = hunk_tokens(
      "ex",
      &[
        "   \"\"\"",
        "   def delete(%User{id: id}) do",
        "-    from(sb in \"sources_backends\")",
        "+    from(u in User, lock: \"FOR UPDATE\")",
      ],
    );
    assert!(t[1].contains(&("def".into(), Token::Keyword)), "{:?}", t[1]);
    let quoted = |s: &str| (format!("\"{s}\""), Token::String);
    assert!(t[2].contains(&quoted("sources_backends")), "{:?}", t[2]);
    assert!(t[3].contains(&quoted("FOR UPDATE")), "{:?}", t[3]);
  }

  #[test]
  fn a_heredoc_opened_in_the_hunk_runs_past_its_end() {
    let t = hunk_tokens(
      "ex",
      &[
        "-  @moduledoc \"\"\"",
        "+  @moduledoc \"\"\"",
        "   Deletes a user's backends",
      ],
    );
    assert_eq!(t[2].len(), 1, "{:?}", t[2]);
    assert!(
      matches!(t[2][0].1, Token::String | Token::Comment),
      "{:?}",
      t[2]
    );
  }

  #[test]
  fn each_side_keeps_its_own_state() {
    let t = hunk_tokens(
      "js",
      &[" /* a", "-b", "+c", " */ x", "-/* gone", "+let y = 1;"],
    );
    assert_eq!(t[1], vec![("b".into(), Token::Comment)]);
    assert_eq!(t[2], vec![("c".into(), Token::Comment)]);
    assert!(t[3].contains(&("*/".into(), Token::Comment)), "{:?}", t[3]);
    assert!(t[5].contains(&("let".into(), Token::Keyword)), "{:?}", t[5]);
  }

  #[test]
  fn colors_follow_the_prism_themes() {
    assert_eq!(color(Token::Keyword, false), Some(rgb(0x0000ff).into()));
    assert_eq!(color(Token::Keyword, true), Some(rgb(0x569cd6).into()));
    assert_eq!(color(Token::Function, false), None);
  }

  #[test]
  fn warm_covers_every_language() {
    let extensions = [
      "sh", "c", "cpp", "css", "erl", "ex", "go", "html", "java", "js", "json", "md", "py", "rb",
      "rs", "scss", "sql", "xml", "ts", "tsx", "yaml",
    ];
    for ext in extensions {
      let language = language(&format!("a.{ext}")).expect("a language");
      assert!(LANGUAGES.contains(&language), "{language}");
      assert!(syntax(language).is_some(), "{language}");
    }
  }

  /// What the first diff line of each language costs the main thread
  /// after [`warm`] ran elsewhere (`COLD=1`: without it). Run alone, so
  /// nothing else warmed the syntax set:
  /// `cargo test --features gpui-shell --lib highlight_warm_perf -- --ignored --nocapture`
  #[test]
  #[ignore]
  fn highlight_warm_perf() {
    let started = std::time::Instant::now();
    if std::env::var_os("COLD").is_none() {
      std::thread::spawn(warm).join().expect("warm");
    }
    let warm_took = started.elapsed();
    let started = std::time::Instant::now();
    for language in LANGUAGES {
      spans(language, "const y = g('c', 2); # d");
    }
    println!(
      "warm (background): {warm_took:?}; first line of {} languages after: {:?}",
      LANGUAGES.len(),
      started.elapsed()
    );
  }
}
