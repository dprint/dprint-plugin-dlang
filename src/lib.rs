pub mod configuration;
mod error;
mod format_text;
mod generation;
mod lexer;
mod parser;
mod token_id;
mod verify;

pub use error::FormatError;
pub use error::ParseError;
pub use format_text::format_text;

#[cfg(feature = "wasm")]
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod wasm_plugin;

/// Gets the line numbers and first lines of the declarations and statements that couldn't be
/// parsed, which are left as they are. For finding gaps in the parser.
#[doc(hidden)]
pub fn unparsed_regions(text: &str) -> Vec<(usize, String)> {
  let Ok(tokens) = lexer::lex(text) else {
    return Vec::new();
  };
  let arena = bumpalo::Bump::new();
  let parsed = parser::parse(&tokens, &arena);
  let mut regions = Vec::new();
  collect_unparsed(&parsed.module, text, &tokens, &mut regions);
  regions
}

fn collect_unparsed(node: &parser::Node, text: &str, tokens: &[lexer::Token], regions: &mut Vec<(usize, String)>) {
  if node.kind == parser::Kind::Verbatim {
    if let Some(first) = node.first_token()
      && tokens[first].text != "asm"
    {
      let start = tokens[first].start;
      let line = text[start..].lines().next().unwrap_or("").to_string();
      regions.push((lexer::line_and_column(text, start).0, line));
    }
    return;
  }
  for child in node.children {
    if let parser::Elem::Node(n) = child {
      collect_unparsed(n, text, tokens, regions);
    }
  }
}
