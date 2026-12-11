use std::path::Path;

use bumpalo::Bump;
use dprint_core::configuration::resolve_new_line_kind;
use dprint_core::formatting::Arena;
use dprint_core::formatting::PrintOptions;

use crate::FormatError;
use crate::ParseError;
use crate::configuration::Configuration;
use crate::generation::generate;
use crate::lexer::lex;
use crate::lexer::line_and_column;
use crate::parser::parse;
use crate::verify::has_same_tokens;
use crate::verify::same_text;

/// Formats the text of a D file.
///
/// Returns `None` when the text is already formatted. A declaration or statement that can't be
/// parsed is left as it is, and the rest of the file is formatted.
pub fn format_text(_file_path: &Path, text: &str, config: &Configuration) -> Result<Option<String>, FormatError> {
  let (bom, body) = match text.strip_prefix('\u{FEFF}') {
    Some(rest) => ("\u{FEFF}", rest),
    None => ("", text),
  };
  // a file that starts with `Ddoc` is documentation rather than code, as dmd decides it
  if body.starts_with("Ddoc") || has_ignore_file_comment(body) {
    return Ok(None);
  }
  let tokens = lex(body).map_err(|err| {
    let (line, column) = line_and_column(body, err.offset);
    ParseError::new(format!("{} ({}:{})", err.message, line, column))
  })?;
  let tree_arena = Bump::new();
  let parsed = parse(&tokens, &tree_arena);
  let arena = Arena::new();
  let items = generate(&arena, body, &tokens, &parsed, config);
  let formatted = dprint_core::formatting::print(
    items,
    PrintOptions {
      max_width: config.line_width,
      indent_width: config.indent_width,
      use_tabs: config.use_tabs,
      new_line_text: resolve_new_line_kind(body, config.new_line_kind),
      output_capacity: body.len() + body.len() / 16,
    },
  );
  if !has_same_tokens(body, &tokens, &formatted) {
    return Err(FormatError::WouldChangeCode);
  }
  if same_text(&formatted, body) {
    Ok(None)
  } else if bom.is_empty() {
    Ok(Some(formatted))
  } else {
    Ok(Some(format!("{bom}{formatted}")))
  }
}

/// Whether the comments at the start of the file have a `dprint-ignore-file` comment, which is
/// checked before lexing so it also works for a file that can't be lexed.
fn has_ignore_file_comment(text: &str) -> bool {
  let mut rest = text.trim_start();
  if rest.starts_with("#!") {
    rest = rest.split_once('\n').map(|(_, r)| r).unwrap_or("").trim_start();
  }
  loop {
    let comment = if rest.starts_with("//") {
      rest.split_once('\n').map(|(c, _)| c).unwrap_or(rest)
    } else if rest.starts_with("/*") {
      rest.find("*/").map(|i| &rest[..i + 2]).unwrap_or(rest)
    } else if rest.starts_with("/+") {
      rest.find("+/").map(|i| &rest[..i + 2]).unwrap_or(rest)
    } else {
      return false;
    };
    if comment.contains("dprint-ignore-file") {
      return true;
    }
    rest = rest[comment.len()..].trim_start();
  }
}
