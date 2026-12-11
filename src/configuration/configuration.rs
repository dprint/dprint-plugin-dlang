use dprint_core::configuration::NewLineKind;
use dprint_core::configuration::ParseConfigurationError;
use dprint_core::generate_str_to_from;
use serde::Deserialize;
use serde::Serialize;

/// Where the opening brace of a block goes.
#[derive(Clone, PartialEq, Eq, Debug, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BraceStyle {
  /// On its own line, which is the style of the D style guide and Phobos.
  Allman,
  /// At the end of the line before it, with `else`, `catch` and `finally` on the same line as the
  /// closing brace before them (the "one true brace style").
  Otbs,
  /// At the end of the line before it, with `else`, `catch` and `finally` on the line after the
  /// closing brace before them.
  Stroustrup,
}

generate_str_to_from![
  BraceStyle,
  [Allman, "allman"],
  [Otbs, "otbs"],
  [Stroustrup, "stroustrup"]
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Configuration {
  pub line_width: u32,
  pub use_tabs: bool,
  pub indent_width: u8,
  pub new_line_kind: NewLineKind,
  pub brace_style: BraceStyle,
  pub space_after_cast: bool,
  pub indent_case_labels: bool,
}
