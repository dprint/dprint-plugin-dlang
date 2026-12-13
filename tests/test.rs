use std::path::PathBuf;

use dprint_core::configuration::GlobalConfiguration;
use dprint_core::configuration::NewLineKind;
use dprint_plugin_dlang::configuration::Configuration;
use dprint_plugin_dlang::configuration::ConfigurationBuilder;
use dprint_plugin_dlang::configuration::resolve_config;
use dprint_plugin_dlang::*;

fn format(text: &str) -> Option<String> {
  format_text(&PathBuf::from("file.d"), text, &ConfigurationBuilder::new().build()).unwrap()
}

#[test]
fn should_handle_windows_newlines() {
  assert_eq!(format("int  x;\r\nint y;\r\n").unwrap(), "int x;\nint y;\n");
}

#[test]
fn should_keep_windows_newlines_in_auto_mode() {
  let config = ConfigurationBuilder::new().new_line_kind(NewLineKind::Auto).build();
  let result = format_text(&PathBuf::from("file.d"), "int  x;\r\nint y;\r\n", &config).unwrap();
  assert_eq!(result.unwrap(), "int x;\r\nint y;\r\n");
}

#[test]
fn should_write_crlf_newlines() {
  let config = ConfigurationBuilder::new()
    .new_line_kind(NewLineKind::CarriageReturnLineFeed)
    .build();
  let result = format_text(&PathBuf::from("file.d"), "void f() { x(); }\n", &config).unwrap();
  assert_eq!(result.unwrap(), "void f()\r\n{\r\n    x();\r\n}\r\n");
}

#[test]
fn should_format_empty_file() {
  assert_eq!(format(""), None);
  assert_eq!(format("\n\n").as_deref(), Some(""));
}

#[test]
fn should_keep_byte_order_mark() {
  assert_eq!(format("\u{FEFF}int  x;\n").unwrap(), "\u{FEFF}int x;\n");
}

#[test]
fn should_leave_file_with_ignore_file_comment() {
  assert_eq!(format("// dprint-ignore-file\nint   x;\n"), None);
}

#[test]
fn should_error_for_text_that_cant_be_split_into_tokens() {
  let error = format_text(
    &PathBuf::from("file.d"),
    "void f() {\n  auto s = \"unterminated;\n}\n",
    &ConfigurationBuilder::new().build(),
  )
  .unwrap_err()
  .to_string();
  assert_eq!(error, "unterminated string literal (2:12)");
}

#[test]
fn should_leave_ddoc_files() {
  assert_eq!(format("Ddoc\n\nSome   $(B documentation); with (text\n"), None);
}

#[test]
fn should_leave_files_with_ignore_file_comment_that_cant_be_lexed() {
  assert_eq!(format("// dprint-ignore-file\n# not D\n"), None);
  assert_eq!(format("Ddoc$(B text)\n"), None);
}

#[test]
fn should_not_panic_at_the_end_of_an_incomplete_file() {
  for text in [
    "version =",
    "debug =",
    "void f() { version =",
    "auto x = a!",
    "import",
    "enum E {",
  ] {
    assert!(
      format_text(&PathBuf::from("file.d"), text, &ConfigurationBuilder::new().build()).is_ok(),
      "{text}"
    );
  }
}

#[test]
fn should_error_for_deeply_nested_token_strings() {
  let text = format!("enum x = {}{};\n", "q{".repeat(20000), "}".repeat(20000));
  let error = format_text(&PathBuf::from("file.d"), &text, &ConfigurationBuilder::new().build())
    .unwrap_err()
    .to_string();
  assert!(error.starts_with("token strings are nested too deeply"), "{error}");
}

#[test]
fn should_error_for_dtrace_scripts() {
  // DTrace scripts use the `.d` extension too
  let text = "#!/usr/sbin/dtrace -s\n# a comment; with a semicolon\nsyscall::open:entry { trace(1); }\n";
  let error = format_text(&PathBuf::from("file.d"), text, &ConfigurationBuilder::new().build())
    .unwrap_err()
    .to_string();
  assert_eq!(error, "unexpected character '#' (2:1)");
}

/// Running out of stack aborts the process rather than raising an error, so the parser gives up
/// well before that and leaves the code as it is.
#[test]
fn should_not_overflow_the_stack_on_deeply_nested_code() {
  let expr = format!("{}1{}", "(".repeat(2000), ")".repeat(2000));
  let text = format!("int x = {expr};\nint  y;\n");
  assert_eq!(format(&text).unwrap(), format!("int x = {expr};\nint y;\n"));

  // the blocks past the limit are left as they are
  let blocks = format!("void f() {{ {} x(); {} }}\n", "{".repeat(1000), "}".repeat(1000));
  assert!(format_text(&PathBuf::from("file.d"), &blocks, &ConfigurationBuilder::new().build()).is_ok());

  // code that's parsed again at each level of nesting doesn't take exponential time past the limit
  let lambdas = format!(
    "void f() {{\n{}x();\n{}}}\n",
    "a.each!((a) {\n".repeat(100),
    "});\n".repeat(100)
  );
  let start = std::time::Instant::now();
  assert!(format_text(&PathBuf::from("file.d"), &lambdas, &ConfigurationBuilder::new().build()).is_ok());
  assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());

  // the depth guard covers initializers, qualifier chains and ternaries too
  for text in [
    format!("int x = {}1{};\n", "[".repeat(20000), "]".repeat(20000)),
    format!("S x = {}1{};\n", "{".repeat(20000), "}".repeat(20000)),
    format!("auto x = {}S(1);\n", "const ".repeat(20000)),
    format!("auto x = {}0;\n", "a ? 1 : ".repeat(20000)),
  ] {
    assert!(format_text(&PathBuf::from("file.d"), &text, &ConfigurationBuilder::new().build()).is_ok());
  }
}

/// A long chain of binary operators isn't deeply nested code, so it's formatted rather than left as
/// it is, without running out of stack.
#[test]
fn should_not_overflow_the_stack_on_long_operator_chains() {
  // the operands are written without spaces, so the output shows the chain was formatted, and the
  // chains of operators that long lines break before are wrapped
  for (operand, formatted_operand, wraps) in [
    ("\"a\"~", "\"a\" ~ ", true),
    ("a||", "a || ", true),
    ("a*b+", "a * b + ", true),
    ("a==", "a == ", false),
    ("a  !is  ", "a !is ", false),
  ] {
    let text = format!("enum x = {}a;\nint  y;\n", operand.repeat(20000));
    let formatted = format(&text).unwrap();
    assert!(
      formatted.starts_with(&format!("enum x = {}", formatted_operand.repeat(5))),
      "{operand}"
    );
    assert!(formatted.ends_with("a;\nint y;\n"), "{operand}");
    if wraps {
      assert!(formatted.lines().count() > 100, "{operand}");
    }
    assert_eq!(format(&formatted), None, "{operand}");
  }
}

#[test]
fn should_format_twice_without_changes() {
  let text = "module a;\nimport std.stdio;\n\nvoid main()\n{\n    writeln(\"hi\");\n}\n";
  assert_eq!(format(text), None);
}

#[test]
fn should_have_schema_defaults_matching_resolved_config() {
  let schema: serde_json::Value = serde_json::from_str(include_str!("../deployment/schema.json")).unwrap();
  let properties = schema["properties"].as_object().unwrap();
  let config = serde_json::to_value(default_config()).unwrap();
  let config = config.as_object().unwrap();
  assert_eq!(properties.len(), config.len());
  for (key, value) in config {
    assert_eq!(&properties[key]["default"], value, "default of {key}");
  }
}

fn default_config() -> Configuration {
  resolve_config(Default::default(), &GlobalConfiguration::default()).config
}
