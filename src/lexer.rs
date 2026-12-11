//! Splits D source text into tokens.
//!
//! The lexer is lossless apart from whitespace: every token keeps its exact text, and each token
//! records how many newlines were in the whitespace before it.

use crate::token_id::Id;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenKind {
  /// An identifier or keyword.
  Word,
  /// An integer or floating point literal.
  Number,
  /// Any kind of string literal, including token strings (`q{...}`).
  String,
  /// A character literal.
  Char,
  /// An operator or punctuation.
  Punct,
  /// A `//` comment, which goes to the end of the line.
  LineComment,
  /// A `/* */` or `/+ +/` comment.
  BlockComment,
  /// A special token sequence (`#line ...`) or a shebang line, which goes to the end of the line.
  LineDirective,
  /// `__EOF__` and the rest of the file after it, which the compiler ignores.
  EndOfFile,
}

#[derive(Clone, Copy, Debug)]
pub struct Token<'a> {
  pub kind: TokenKind,
  /// Which keyword, operator or punctuation it is, if it's one.
  pub id: Id,
  pub text: &'a str,
  /// The byte offset of the token in the text.
  pub start: usize,
  /// The number of newlines in the whitespace before the token.
  pub newlines_before: u32,
}

impl Token<'_> {
  pub fn is_comment(&self) -> bool {
    matches!(self.kind, TokenKind::LineComment | TokenKind::BlockComment)
  }

  /// Whether the token is trivia, which the parser skips.
  pub fn is_trivia(&self) -> bool {
    matches!(
      self.kind,
      TokenKind::LineComment | TokenKind::BlockComment | TokenKind::LineDirective | TokenKind::EndOfFile
    )
  }

  /// Whether a newline must follow the token.
  pub fn ends_line(&self) -> bool {
    matches!(self.kind, TokenKind::LineComment | TokenKind::LineDirective)
  }
}

#[derive(Debug)]
pub struct LexError {
  pub offset: usize,
  pub message: String,
}

/// That lexing failed, with the error in `Lexer::error`.
struct Failed;

type LexResult<T> = Result<T, Failed>;

pub fn lex(text: &str) -> Result<Vec<Token<'_>>, LexError> {
  // real code has about one token for every 8 bytes (and tables of numbers one for every 4), so
  // this rarely grows
  let mut result = Vec::with_capacity(text.len() / 6);
  for token in tokens(text) {
    result.push(token?);
  }
  Ok(result)
}

/// Lexes the text one token at a time, which stops after the first error.
pub fn tokens(text: &str) -> Tokens<'_> {
  Tokens {
    lexer: Lexer {
      text,
      bytes: text.as_bytes(),
      pos: 0,
      error: None,
      operator: Id::End,
      nesting: 0,
    },
    done: false,
  }
}

pub struct Tokens<'a> {
  lexer: Lexer<'a>,
  done: bool,
}

impl Tokens<'_> {
  /// Skips the whitespace before the next token and gets where the next token starts, or `None`
  /// when there are no more tokens.
  #[inline(always)]
  pub fn next_start(&mut self) -> Option<usize> {
    if self.done {
      return None;
    }
    self.lexer.skip_whitespace();
    Some(self.lexer.pos)
  }

  /// Moves past a token that ends at `end`, which the caller checked lexing would give.
  #[inline(always)]
  pub fn skip_to(&mut self, end: usize) {
    self.lexer.pos = end;
  }
}

impl<'a> Iterator for Tokens<'a> {
  type Item = Result<Token<'a>, LexError>;

  fn next(&mut self) -> Option<Self::Item> {
    if self.done {
      return None;
    }
    let lexer = &mut self.lexer;
    let text = lexer.text;
    if lexer.pos == 0 && text.starts_with("#!") {
      let end = lexer.line_end(0);
      lexer.pos = end;
      return Some(Ok(Token {
        kind: TokenKind::LineDirective,
        id: Id::Other,
        text: &text[..end],
        start: 0,
        newlines_before: 0,
      }));
    }
    let newlines = lexer.skip_whitespace();
    if lexer.pos >= lexer.bytes.len() {
      self.done = true;
      return None;
    }
    let start = lexer.pos;
    // the end of file characters end the file, like `__EOF__`
    let kind = if matches!(lexer.bytes[start], 0 | 0x1A) {
      lexer.pos = start + 1;
      TokenKind::EndOfFile
    } else {
      match lexer.next_token() {
        Ok(kind) => kind,
        Err(Failed) => {
          self.done = true;
          return lexer.error.take().map(Err);
        }
      }
    };
    let token_text = &text[start..lexer.pos];
    if kind == TokenKind::EndOfFile || (kind == TokenKind::Word && token_text == "__EOF__") {
      self.done = true;
      return Some(Ok(Token {
        kind: TokenKind::EndOfFile,
        id: Id::Other,
        text: text[start..].trim_end(),
        start,
        newlines_before: newlines,
      }));
    }
    let id = match kind {
      TokenKind::Word => Id::word(token_text),
      TokenKind::Punct => lexer.operator,
      _ => Id::Other,
    };
    Some(Ok(Token {
      kind,
      id,
      text: token_text,
      start,
      newlines_before: newlines,
    }))
  }
}

/// Gets the line and column (both 1-based) of a byte offset.
pub fn line_and_column(text: &str, offset: usize) -> (usize, usize) {
  let before = &text[..offset.min(text.len())];
  let line = before.matches('\n').count() + 1;
  let column = before.rfind('\n').map(|i| before.len() - i).unwrap_or(before.len() + 1);
  (line, column)
}

struct Lexer<'a> {
  text: &'a str,
  bytes: &'a [u8],
  pos: usize,
  error: Option<LexError>,
  /// The id of the last operator lexed.
  operator: Id,
  /// How deeply token strings and the expressions of interpolated strings are nested, which are
  /// lexed recursively.
  nesting: u32,
}

/// How deeply token strings may be nested before the lexer gives up, which keeps it from running
/// out of stack.
const MAX_NESTING: u32 = 500;

impl Lexer<'_> {
  /// Skips whitespace and returns the number of newlines skipped.
  // this and `next_token` are inlined into `Tokens::next`, which saves two calls for every token
  // (about a tenth of the time formatting took in wasm)
  #[inline(always)]
  fn skip_whitespace(&mut self) -> u32 {
    // the position is kept in a local, which Cranelift keeps in a register rather than storing it
    // to memory for every byte
    let bytes = self.bytes;
    let mut pos = self.pos;
    let mut newlines = 0;
    while let Some(&c) = bytes.get(pos) {
      match c {
        b' ' | b'\t' | 0x0B | 0x0C => pos += 1,
        b'\n' => {
          newlines += 1;
          pos += 1;
        }
        b'\r' => {
          if bytes.get(pos + 1) != Some(&b'\n') {
            newlines += 1;
          }
          pos += 1;
        }
        0xE2 if matches!(bytes.get(pos + 1..pos + 3), Some([0x80, 0xA8 | 0xA9])) => {
          // U+2028 or U+2029
          newlines += 1;
          pos += 3;
        }
        // a byte order mark or no-break space
        0xEF if bytes.get(pos + 1..pos + 3) == Some(&[0xBB, 0xBF]) => pos += 3,
        0xC2 if bytes.get(pos + 1) == Some(&0xA0) => pos += 2,
        _ => break,
      }
    }
    self.pos = pos;
    newlines
  }

  #[inline(always)]
  fn next_token(&mut self) -> LexResult<TokenKind> {
    let start = self.pos;
    let c = self.bytes[self.pos];
    match c {
      b'/' if self.peek(1) == Some(b'/') => {
        self.pos = self.line_end(self.pos);
        Ok(TokenKind::LineComment)
      }
      b'/' if self.peek(1) == Some(b'*') => {
        // the comment ends at the first `/` after a `*` in it
        let body = self.pos + 2;
        let mut from = body;
        loop {
          match memchr::memchr(b'/', &self.bytes[from..]) {
            Some(i) if from + i > body && self.bytes[from + i - 1] == b'*' => {
              self.pos = from + i + 1;
              return Ok(TokenKind::BlockComment);
            }
            Some(i) => from += i + 1,
            None => return Err(self.fail(start, "unterminated block comment")),
          }
        }
      }
      b'/' if self.peek(1) == Some(b'+') => {
        self.nesting_comment(start)?;
        Ok(TokenKind::BlockComment)
      }
      b'#'
        if self.text[self.pos + 1..]
          .trim_start_matches([' ', '\t'])
          .starts_with("line") =>
      {
        self.pos = self.line_end(self.pos);
        Ok(TokenKind::LineDirective)
      }
      b'"' => {
        self.pos += 1;
        self.escaped_string_body(start, b'"')?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'`' => {
        self.pos += 1;
        self.wysiwyg_body(start, b'`')?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'\'' => {
        self.pos += 1;
        self.escaped_string_body(start, b'\'')?;
        Ok(TokenKind::Char)
      }
      b'r' if self.peek(1) == Some(b'"') => {
        self.pos += 2;
        self.wysiwyg_body(start, b'"')?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'x' if self.peek(1) == Some(b'"') => {
        self.pos += 2;
        self.wysiwyg_body(start, b'"')?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'q' if self.peek(1) == Some(b'"') => {
        self.pos += 2;
        self.delimited_string(start)?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'q' if self.peek(1) == Some(b'{') => {
        self.pos += 1;
        self.token_string(start)?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'i' if self.peek(1) == Some(b'"') => {
        self.pos += 2;
        self.interpolated_body(start, b'"', true)?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'i' if self.peek(1) == Some(b'`') => {
        self.pos += 2;
        self.interpolated_body(start, b'`', false)?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'i' if self.peek(1) == Some(b'q') && self.peek(2) == Some(b'{') => {
        self.pos += 2;
        self.token_string(start)?;
        self.string_postfix();
        Ok(TokenKind::String)
      }
      b'0'..=b'9' => {
        self.number();
        Ok(TokenKind::Number)
      }
      b'.' if matches!(self.peek(1), Some(b'0'..=b'9')) => {
        self.number();
        Ok(TokenKind::Number)
      }
      c if is_ident_start(c) => {
        self.pos += 1;
        self.ident_rest();
        Ok(TokenKind::Word)
      }
      // only `#line` and a shebang use `#`, so a file with other `#`s isn't D (ex. a DTrace script,
      // which uses the same extension)
      b'#' => Err(self.fail(start, "unexpected character '#'")),
      _ => match Id::operator(|i| self.peek(i).unwrap_or(0)) {
        Id::End => Err(self.fail_unexpected_character(start)),
        id => {
          self.operator = id;
          self.pos += id.text().len();
          Ok(TokenKind::Punct)
        }
      },
    }
  }

  fn nesting_comment(&mut self, start: usize) -> LexResult<()> {
    self.pos += 2;
    let mut depth = 1;
    while self.pos < self.bytes.len() {
      // skip to the next byte that can start `/+` or `+/`
      match memchr::memchr2(b'/', b'+', &self.bytes[self.pos..]) {
        Some(i) => self.pos += i,
        None => break,
      }
      if self.bytes[self.pos] == b'/' && self.peek(1) == Some(b'+') {
        depth += 1;
        self.pos += 2;
      } else if self.bytes[self.pos] == b'+' && self.peek(1) == Some(b'/') {
        depth -= 1;
        self.pos += 2;
        if depth == 0 {
          return Ok(());
        }
      } else {
        self.pos += 1;
      }
    }
    Err(self.fail(start, "unterminated nesting comment"))
  }

  /// Reads the rest of a string or character literal that has escape sequences.
  fn escaped_string_body(&mut self, start: usize, quote: u8) -> LexResult<()> {
    while self.pos < self.bytes.len() {
      let Some(i) = memchr::memchr2(quote, b'\\', &self.bytes[self.pos..]) else {
        break;
      };
      self.pos += i;
      if self.bytes[self.pos] == b'\\' {
        self.pos += 2;
      } else {
        self.pos += 1;
        return Ok(());
      }
    }
    Err(self.fail(start, "unterminated string literal"))
  }

  /// Reads the rest of an interpolated string, where the expressions in `$( ... )` are tokens,
  /// so a quote in them doesn't end the string.
  fn interpolated_body(&mut self, start: usize, quote: u8, has_escapes: bool) -> LexResult<()> {
    self.nest(start)?;
    let result = self.interpolated_body_inner(start, quote, has_escapes);
    self.nesting -= 1;
    result
  }

  fn interpolated_body_inner(&mut self, start: usize, quote: u8, has_escapes: bool) -> LexResult<()> {
    while self.pos < self.bytes.len() {
      let c = self.bytes[self.pos];
      if has_escapes && c == b'\\' {
        self.pos += 2;
      } else if c == b'$' && self.peek(1) == Some(b'(') {
        self.pos += 1;
        let mut depth = 0;
        loop {
          self.skip_whitespace();
          if self.pos >= self.bytes.len() {
            return Err(self.fail(start, "unterminated string literal"));
          }
          let token_start = self.pos;
          self.next_token()?;
          match &self.text[token_start..self.pos] {
            "(" => depth += 1,
            ")" => {
              depth -= 1;
              if depth == 0 {
                break;
              }
            }
            _ => {}
          }
        }
      } else {
        self.pos += 1;
        if c == quote {
          return Ok(());
        }
      }
    }
    Err(self.fail(start, "unterminated string literal"))
  }

  fn wysiwyg_body(&mut self, start: usize, quote: u8) -> LexResult<()> {
    match memchr::memchr(quote, &self.bytes[self.pos..]) {
      Some(i) => {
        self.pos += i + 1;
        Ok(())
      }
      None => Err(self.fail(start, "unterminated string literal")),
    }
  }

  /// Reads the rest of a delimited string (`q"(...)"`, `q"/.../"`, `q"EOS ... EOS"`) after `q"`.
  fn delimited_string(&mut self, start: usize) -> LexResult<()> {
    let Some(open) = self.text[self.pos..].chars().next() else {
      return Err(self.fail(start, "unterminated delimited string"));
    };
    let close = match open {
      '(' => Some(')'),
      '[' => Some(']'),
      '{' => Some('}'),
      '<' => Some('>'),
      _ => None,
    };
    if let Some(close) = close {
      self.pos += 1;
      let mut depth = 1;
      for (i, ch) in self.text[self.pos..].char_indices() {
        if ch == open {
          depth += 1;
        } else if ch == close {
          depth -= 1;
          if depth == 0 {
            self.pos += i + 1;
            return self.expect_byte(start, b'"');
          }
        }
      }
      return Err(self.fail(start, "unterminated delimited string"));
    }
    if open.is_alphabetic() || open == '_' {
      // a heredoc string, which ends with the identifier at the start of a line
      let ident_start = self.pos;
      self.ident_rest();
      let ident = &self.text[ident_start..self.pos];
      let Some(line_end) = self.text[self.pos..].find('\n') else {
        return Err(self.fail(start, "unterminated heredoc string"));
      };
      self.pos += line_end + 1;
      loop {
        let line = &self.text[self.pos..];
        if let Some(rest) = line.strip_prefix(ident)
          && rest.starts_with('"')
        {
          self.pos += ident.len() + 1;
          return Ok(());
        }
        match line.find('\n') {
          Some(i) => self.pos += i + 1,
          None => return Err(self.fail(start, "unterminated heredoc string")),
        }
      }
    }
    self.pos += open.len_utf8();
    match self.text[self.pos..].find(open) {
      Some(i) => {
        self.pos += i + open.len_utf8();
        self.expect_byte(start, b'"')
      }
      None => Err(self.fail(start, "unterminated delimited string")),
    }
  }

  /// Reads a token string (`q{...}`) starting at the `{`.
  fn token_string(&mut self, start: usize) -> LexResult<()> {
    self.nest(start)?;
    let result = self.token_string_inner(start);
    self.nesting -= 1;
    result
  }

  fn nest(&mut self, start: usize) -> LexResult<()> {
    if self.nesting >= MAX_NESTING {
      return Err(self.fail(start, "token strings are nested too deeply"));
    }
    self.nesting += 1;
    Ok(())
  }

  fn token_string_inner(&mut self, start: usize) -> LexResult<()> {
    let mut depth = 0;
    loop {
      self.skip_whitespace();
      if self.pos >= self.bytes.len() {
        return Err(self.fail(start, "unterminated token string"));
      }
      let token_start = self.pos;
      // dmd allows a `#` in a token string, though it isn't a token anywhere else
      if self.bytes[self.pos] == b'#' {
        self.pos += 1;
        continue;
      }
      self.next_token()?;
      match &self.text[token_start..self.pos] {
        "{" => depth += 1,
        "}" => {
          depth -= 1;
          if depth == 0 {
            return Ok(());
          }
        }
        _ => {}
      }
    }
  }

  fn string_postfix(&mut self) {
    if matches!(self.peek(0), Some(b'c' | b'w' | b'd')) && !self.peek(1).is_some_and(is_ident_continue) {
      self.pos += 1;
    }
  }

  fn number(&mut self) {
    let is_hex = self.bytes[self.pos] == b'0' && matches!(self.peek(1), Some(b'x' | b'X'));
    let is_binary = self.bytes[self.pos] == b'0' && matches!(self.peek(1), Some(b'b' | b'B'));
    if is_hex || is_binary {
      self.pos += 2;
    }
    let is_digit = |c: u8| {
      if is_hex {
        c.is_ascii_hexdigit() || c == b'_'
      } else {
        c.is_ascii_digit() || c == b'_'
      }
    };
    while self.peek(0).is_some_and(is_digit) {
      self.pos += 1;
    }
    if !is_binary && self.peek(0) == Some(b'.') {
      // `1..2` is a range and `1.max` is a property, but `1.` and `1.5` are floats
      let next = self.peek(1);
      let is_float = match next {
        Some(b'.') => false,
        Some(c) if is_hex && c.is_ascii_hexdigit() => true,
        Some(c) if c.is_ascii_digit() => true,
        Some(c) if is_ident_start(c) => false,
        _ => true,
      };
      if is_float {
        self.pos += 1;
        while self.peek(0).is_some_and(is_digit) {
          self.pos += 1;
        }
      }
    }
    let is_exponent = |c: u8| {
      if is_hex {
        matches!(c, b'p' | b'P')
      } else {
        !is_binary && matches!(c, b'e' | b'E')
      }
    };
    if self.peek(0).is_some_and(is_exponent) {
      let mut offset = 1;
      if matches!(self.peek(1), Some(b'+' | b'-')) {
        offset += 1;
      }
      if self.peek(offset).is_some_and(|c| c.is_ascii_digit() || c == b'_') {
        self.pos += offset;
        while self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == b'_') {
          self.pos += 1;
        }
      }
    }
    while matches!(self.peek(0), Some(b'L' | b'u' | b'U' | b'f' | b'F' | b'i')) {
      self.pos += 1;
    }
  }

  fn ident_rest(&mut self) {
    self.pos += self.bytes[self.pos..]
      .iter()
      .take_while(|c| is_ident_continue(**c))
      .count();
  }

  fn expect_byte(&mut self, start: usize, byte: u8) -> LexResult<()> {
    if self.peek(0) == Some(byte) {
      self.pos += 1;
      Ok(())
    } else {
      Err(self.fail(start, "unterminated delimited string"))
    }
  }

  /// Gets the index of the line break (`\n`, `\r`, U+2028 or U+2029) at or after `from`.
  fn line_end(&self, from: usize) -> usize {
    let mut from = from;
    while let Some(i) = memchr::memchr3(b'\n', b'\r', 0xE2, &self.bytes[from..]) {
      let at = from + i;
      // U+2028 and U+2029 are E2 80 A8 and E2 80 A9
      if self.bytes[at] != 0xE2 || matches!(self.bytes.get(at + 1..at + 3), Some([0x80, 0xA8 | 0xA9])) {
        return at;
      }
      from = at + 1;
    }
    self.bytes.len()
  }

  fn peek(&self, offset: usize) -> Option<u8> {
    self.bytes.get(self.pos + offset).copied()
  }

  // the error is kept in the lexer rather than returned, which keeps the results of the functions
  // that lex small, and is made out of line, which keeps them from formatting messages
  #[cold]
  #[inline(never)]
  fn fail(&mut self, offset: usize, message: &str) -> Failed {
    self.error = Some(LexError {
      offset,
      message: message.to_string(),
    });
    Failed
  }

  #[cold]
  #[inline(never)]
  fn fail_unexpected_character(&mut self, offset: usize) -> Failed {
    let ch = self.text[offset..].chars().next().unwrap_or_default();
    self.fail(offset, &format!("unexpected character '{ch}'"))
  }
}

/// Whether two operators written together would lex as a longer operator (ex. `-` and `-`).
pub fn joins_operator(first: &str, second: &str) -> bool {
  let (first, second) = (first.as_bytes(), second.as_bytes());
  let at = |i: usize| match first.get(i) {
    Some(b) => *b,
    None => second.get(i - first.len()).copied().unwrap_or(0),
  };
  Id::operator(at).text().len() > first.len()
}

fn is_ident_start(c: u8) -> bool {
  c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

fn is_ident_continue(c: u8) -> bool {
  IDENT_CONTINUE[c as usize]
}

/// Whether each byte can continue an identifier, as a table, which is one load in wasm rather than
/// several comparisons.
static IDENT_CONTINUE: [bool; 256] = {
  let mut table = [false; 256];
  let mut c = 0;
  while c < 256 {
    let b = c as u8;
    table[c] = b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
    c += 1;
  }
  table
};

#[cfg(test)]
mod tests {
  use super::*;

  fn texts(text: &str) -> Vec<&str> {
    lex(text).unwrap().iter().map(|t| t.text).collect()
  }

  #[test]
  fn numbers() {
    assert_eq!(texts("1..2"), ["1", "..", "2"]);
    assert_eq!(texts("1.5 1. 1.max .5"), ["1.5", "1.", "1", ".", "max", ".5"]);
    assert_eq!(
      texts("0x1F_ab 0b1010 1e10 1.5e-3f 10uL 0x1p3"),
      ["0x1F_ab", "0b1010", "1e10", "1.5e-3f", "10uL", "0x1p3"]
    );
  }

  #[test]
  fn strings() {
    assert_eq!(
      texts(r#""a\"b"c r"a\" `b` x"0A""#),
      [r#""a\"b"c"#, r#"r"a\""#, "`b`", r#"x"0A""#]
    );
    assert_eq!(
      texts(r#"q"(a(b)c)" q"/x/" q{ a { "}" } b }"#),
      [r#"q"(a(b)c)""#, r#"q"/x/""#, r#"q{ a { "}" } b }"#]
    );
    assert_eq!(texts("q\"EOS\nline\nEOS\" x"), ["q\"EOS\nline\nEOS\"", "x"]);
    assert_eq!(texts(r#"'a' '\'' i"$(x)""#), ["'a'", r"'\''", r#"i"$(x)""#]);
    assert_eq!(texts(r#"i"$("$" ~ ')' ~ `"`)" x"#), [r#"i"$("$" ~ ')' ~ `"`)""#, "x"]);
    assert_eq!(texts(r"i`\$('$')` x"), [r"i`\$('$')`", "x"]);
  }

  #[test]
  fn comments() {
    let tokens = lex("a // c\n/* b */ /+ /+ n +/ +/\n\n\nb").unwrap();
    let kinds: Vec<_> = tokens.iter().map(|t| (t.kind, t.newlines_before)).collect();
    assert_eq!(
      kinds,
      [
        (TokenKind::Word, 0),
        (TokenKind::LineComment, 0),
        (TokenKind::BlockComment, 1),
        (TokenKind::BlockComment, 0),
        (TokenKind::Word, 3),
      ]
    );
  }

  #[test]
  fn end_of_file_characters() {
    for c in ["\x1A", "\0"] {
      let text = format!("int x;{c}int  y;\n");
      let tokens = lex(&text).unwrap();
      assert_eq!(tokens.last().unwrap().kind, TokenKind::EndOfFile);
      assert_eq!(tokens.last().unwrap().text, format!("{c}int  y;"));
    }
  }

  #[test]
  fn line_directives() {
    assert_eq!(
      texts("#line 5\n# line 6 \"a.d\"\nx"),
      ["#line 5", "# line 6 \"a.d\"", "x"]
    );
    assert_eq!(texts("q{ # }"), ["q{ # }"]);
    assert_eq!(texts("a // c\rb"), ["a", "// c", "b"]);
  }

  #[test]
  fn end_of_file() {
    let tokens = lex("int x;\n__EOF__\nanything ` goes\n").unwrap();
    assert_eq!(tokens.last().unwrap().kind, TokenKind::EndOfFile);
    assert_eq!(tokens.last().unwrap().text, "__EOF__\nanything ` goes");
  }

  /// The operators, longest first so the first match is the longest.
  const OPERATORS: &[&str] = &[
    ">>>=", ">>>", ">>=", "<<=", "^^=", "...", "..", "&&", "||", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=",
    "^=", "~=", "==", "!=", "<=", ">=", "<<", ">>", "^^", "=>", "/", ".", "&", "|", "-", "+", "<", ">", "!", "(", ")",
    "[", "]", "{", "}", "?", ",", ";", ":", "$", "=", "*", "%", "^", "~", "@",
  ];

  #[test]
  fn operator_lengths() {
    // every string of up to four operator characters
    let chars: Vec<u8> = OPERATORS
      .iter()
      .flat_map(|op| op.bytes())
      .collect::<std::collections::BTreeSet<_>>()
      .into_iter()
      .collect();
    let mut strings = vec![Vec::new()];
    for _ in 0..4 {
      let longer: Vec<Vec<u8>> = strings
        .iter()
        .filter(|s| s.len() == strings.last().unwrap().len())
        .flat_map(|s| chars.iter().map(move |c| [s.as_slice(), &[*c]].concat()))
        .collect();
      strings.extend(longer);
    }
    for s in &strings {
      let expected = OPERATORS
        .iter()
        .find(|op| s.starts_with(op.as_bytes()))
        .map_or("", |op| *op);
      assert_eq!(
        Id::operator(|i| s.get(i).copied().unwrap_or(0)).text(),
        expected,
        "{}",
        String::from_utf8_lossy(s)
      );
    }
    for first in OPERATORS {
      for second in OPERATORS {
        let expected = OPERATORS
          .iter()
          .any(|op| op.len() > first.len() && op.starts_with(first) && second.starts_with(&op[first.len()..]));
        assert_eq!(joins_operator(first, second), expected, "{first} {second}");
      }
    }
  }

  #[test]
  fn operators() {
    assert_eq!(
      texts("a>>>=b!is c^^=d=>e...f"),
      ["a", ">>>=", "b", "!", "is", "c", "^^=", "d", "=>", "e", "...", "f"]
    );
  }
}
