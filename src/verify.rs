//! Checks that formatting changed nothing but whitespace.

use crate::lexer::Token;
use crate::lexer::TokenKind;
use crate::lexer::tokens;

/// Whether the formatted text has the same tokens as the original, ignoring the whitespace
/// between them, line endings, and trailing whitespace in comments.
///
/// Most of the formatted text is the same as the original, so rather than lexing it, it checks
/// the formatted text has the same bytes as the original where the tokens are, and that lexing
/// would end each token in the same place. Only the tokens that changed or can't be checked that
/// way are lexed.
pub fn has_same_tokens(text: &str, original: &[Token], formatted: &str) -> bool {
  let (text_bytes, formatted_bytes) = (text.as_bytes(), formatted.as_bytes());
  let mut formatted_tokens = tokens(formatted);
  let mut index = 0;
  while let Some(token) = original.get(index) {
    if let Some(start) = formatted_tokens.next_start() {
      // where the formatted text has the same bytes as the original from a token on, lexing it
      // gives the same tokens, as long as the lexer doesn't look past those bytes, which it doesn't
      // do by more than 3 bytes after a token (ex. `1.e+5`)
      let same_len = common_prefix_len(&formatted_bytes[start..], &text_bytes[token.start..]);
      let same_to_end = same_len == formatted.len() - start && same_len == text.len() - token.start;
      let same_end = token.start + same_len;
      let mut next = index;
      while let Some(token) = original.get(next)
        && !matches!(token.kind, TokenKind::LineDirective | TokenKind::EndOfFile)
        && (same_to_end || token.start + token.text.len() + 4 <= same_end)
      {
        next += 1;
      }
      if next > index {
        let last = &original[next - 1];
        formatted_tokens.skip_to(start + last.start + last.text.len() - token.start);
        index = next;
        continue;
      }
      // otherwise the whitespace before the next token is different, so check the token on its own
      let end = start + token.text.len();
      if formatted_bytes
        .get(start..end)
        .is_some_and(|formatted_text| same_bytes(formatted_text, token.text.as_bytes()))
        && ends_the_same(token, text_bytes, formatted_bytes, end)
      {
        formatted_tokens.skip_to(end);
        index += 1;
        continue;
      }
    }
    match formatted_tokens.next() {
      Some(Ok(formatted_token)) if same_token(token, &formatted_token) => {}
      _ => return false,
    }
    index += 1;
  }
  formatted_tokens.next().is_none()
}

/// Gets how many bytes at the start of the slices are the same, comparing 16 at a time.
fn common_prefix_len(a: &[u8], b: &[u8]) -> usize {
  let len = a.len().min(b.len());
  let (a, b) = (&a[..len], &b[..len]);
  let mut i = 0;
  while let (Some(a_chunk), Some(b_chunk)) = (a[i..].first_chunk::<16>(), b[i..].first_chunk::<16>()) {
    if a_chunk != b_chunk {
      break;
    }
    i += 16;
  }
  while i < len && a[i] == b[i] {
    i += 1;
  }
  i
}

/// Whether two texts are the same. It compares 16 bytes at a time, since comparing slices calls
/// `memcmp`, which compares a byte at a time in wasm.
pub fn same_text(a: &str, b: &str) -> bool {
  same_bytes(a.as_bytes(), b.as_bytes())
}

#[inline]
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
  if a.len() != b.len() {
    return false;
  }
  let (a_chunks, a_rest) = a.as_chunks::<16>();
  let (b_chunks, b_rest) = b.as_chunks::<16>();
  a_chunks.iter().zip(b_chunks).all(|(x, y)| x == y) && a_rest.iter().zip(b_rest).all(|(x, y)| x == y)
}

/// Whether lexing the formatted text where it has the text of a token, which ends at `end`, ends
/// the token there too.
fn ends_the_same(token: &Token, text: &[u8], formatted: &[u8], end: usize) -> bool {
  match token.kind {
    // it ends at its first `*/` or `+/` that closes it, which is in its text
    TokenKind::BlockComment => true,
    // it ends at the end of the line
    TokenKind::LineComment => {
      matches!(formatted.get(end), None | Some(b'\n' | b'\r'))
        || matches!(formatted.get(end..end + 3), Some([0xE2, 0x80, 0xA8 | 0xA9]))
    }
    // a shebang is only one at the start of the file, and the end of the file is the rest of it
    TokenKind::LineDirective | TokenKind::EndOfFile => false,
    // ASCII whitespace ends any of the others. Otherwise, the lexer doesn't look more than 3 bytes
    // past the end of a token to decide where it ends (ex. `1.e+5`), so the token ends in the same
    // place when the 4 bytes after it are the same as in the original text
    _ => {
      if matches!(
        formatted.get(end),
        None | Some(b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
      ) {
        return true;
      }
      let original_end = token.start + token.text.len();
      let (after, original_after) = (&formatted[end..], &text[original_end..]);
      match (after.first_chunk::<4>(), original_after.first_chunk::<4>()) {
        // compared as arrays, which is a single comparison rather than a call
        (Some(after), Some(original_after)) => after == original_after,
        _ => same_bytes(
          &after[..after.len().min(4)],
          &original_after[..original_after.len().min(4)],
        ),
      }
    }
  }
}

fn same_token(a: &Token, b: &Token) -> bool {
  if a.kind != b.kind {
    return false;
  }
  if same_text(a.text, b.text) {
    return true;
  }
  match a.kind {
    // the indentation of the lines of a block comment changes with the comment's
    TokenKind::BlockComment => a.text.lines().map(str::trim).eq(b.text.lines().map(str::trim)),
    TokenKind::LineComment | TokenKind::LineDirective => a.text.trim_end() == b.text.trim_end(),
    TokenKind::EndOfFile => a.text.lines().map(str::trim_end).eq(b.text.lines().map(str::trim_end)),
    _ => a.text.lines().eq(b.text.lines()) && a.text.ends_with('\n') == b.text.ends_with('\n'),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::lexer::lex;

  /// How verifying worked before, by lexing all the formatted text.
  fn lex_and_compare(original: &[Token], formatted: &str) -> bool {
    let Ok(formatted) = lex(formatted) else {
      return false;
    };
    original.len() == formatted.len() && original.iter().zip(&formatted).all(|(a, b)| same_token(a, b))
  }

  fn check(text: &str, formatted: &str) -> bool {
    let original = lex(text).unwrap();
    let result = has_same_tokens(text, &original, formatted);
    assert_eq!(
      result,
      lex_and_compare(&original, formatted),
      "{text:?} formatted as {formatted:?}"
    );
    result
  }

  #[test]
  fn accepts_whitespace_changes() {
    assert!(check("a  +b;", "a + b;\n"));
    assert!(check("void f(){x=1;}", "void f()\n{\n    x = 1;\n}\n"));
    assert!(check("/* a\n     b */ x", "/* a\n b */\nx\n"));
    assert!(check("// c   \nx", "// c\nx\n"));
    assert!(check("auto s = \"a\r\nb\";", "auto s = \"a\nb\";\n"));
    assert!(check("#!/bin/rdmd\nx", "#!/bin/rdmd\nx\n"));
    assert!(check("x;\n__EOF__\n  junk  \n", "x;\n__EOF__\n  junk\n"));
  }

  #[test]
  fn rejects_changed_tokens() {
    // tokens that merge
    assert!(!check("a - -x", "a --x"));
    assert!(!check("a > >= b", "a >>= b"));
    assert!(!check("a / / b", "a // b"));
    assert!(!check("a / * b", "a /* b"));
    assert!(!check("int x", "intx"));
    assert!(!check("1 .5", "1.5"));
    assert!(!check("1 . max", "1. max"));
    assert!(!check("1 e5", "1e5"));
    assert!(!check("\"a\" c", "\"a\"c"));
    assert!(!check("r \"a\"", "r\"a\""));
    assert!(!check(". 5", ".5"));
    assert!(!check("// c\nx", "// c x"));
    // tokens that split
    assert!(!check("a--x", "a- -x"));
    assert!(!check("intx", "int x"));
    assert!(!check("1.5", "1. 5"));
    // text that changes in a string or comment
    assert!(!check("\"a b\"", "\"a  b\""));
    assert!(!check("// a b", "// a  b"));
    assert!(!check("/* a b */", "/* a  b */"));
    assert!(!check("q{ a  b }", "q{ a b }"));
    // tokens that are added or removed
    assert!(!check("a b", "a"));
    assert!(!check("a", "a b"));
    assert!(!check("a;", "a;\n#"));
  }

  /// Corrupts formatted text in every way a byte can be deleted, added or replaced, and checks the
  /// result is the same as lexing all of it.
  #[test]
  fn same_as_lexing_for_corrupted_output() {
    let samples = [
      (
        "void f( int a ){ x  = a - -b ; y=1.e5+ .5 ; s = \"a\"c ~ r\"b\" ~ q{ c } ~ 'd' ; }",
        "void f(int a)\n{\n    x = a - -b;\n    y = 1.e5 + .5;\n    s = \"a\"c ~ r\"b\" ~ q{ c } ~ 'd';\n}\n",
      ),
      (
        "/* a\n   b */ int x ;// c  \n/+ d /+ e +/ +/ a>>>=b ; c!=d ; e..f ; 1..2 ; x.max",
        "/* a\n b */\nint x; // c\n/+ d /+ e +/ +/\na >>>= b;\nc != d;\ne .. f;\n1 .. 2;\nx.max\n",
      ),
    ];
    let bytes: &[u8] = b" \n-+./*=>e1\"'cxq{}r";
    for (text, formatted) in samples {
      assert!(check(text, formatted));
      for i in 0..=formatted.len() {
        if !formatted.is_char_boundary(i) {
          continue;
        }
        if i < formatted.len() {
          let mut deleted = formatted.to_string();
          deleted.remove(i);
          check(text, &deleted);
        }
        for b in bytes {
          let mut inserted = formatted.to_string();
          inserted.insert(i, *b as char);
          check(text, &inserted);
          if i < formatted.len() {
            let mut replaced = formatted.to_string();
            replaced.replace_range(i..i + 1, &(*b as char).to_string());
            check(text, &replaced);
          }
        }
      }
    }
  }
}
