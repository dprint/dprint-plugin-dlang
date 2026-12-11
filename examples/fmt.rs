//! Formats a D file and prints the result, for trying the formatter out.
//!
//! cargo run --example fmt -- <file.d> [config json]

use std::path::Path;

use dprint_core::configuration::ConfigKeyMap;
use dprint_core::configuration::GlobalConfiguration;
use dprint_plugin_dlang::configuration::resolve_config;

fn main() {
  let args: Vec<String> = std::env::args().collect();
  let path = Path::new(&args[1]);
  let text = std::fs::read_to_string(path).unwrap();
  let config_map: ConfigKeyMap = match args.get(2) {
    Some(json) => serde_json::from_str(json).unwrap(),
    None => ConfigKeyMap::new(),
  };
  let result = resolve_config(config_map, &GlobalConfiguration::default());
  assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
  match dprint_plugin_dlang::format_text(path, &text, &result.config) {
    Ok(Some(formatted)) => print!("{formatted}"),
    Ok(None) => print!("{text}"),
    Err(err) => {
      eprintln!("error: {err}");
      std::process::exit(1);
    }
  }
}
