use std::path::PathBuf;
use std::sync::Arc;

use dprint_core::configuration::*;
use dprint_development::*;
use dprint_plugin_dlang::configuration::resolve_config;
use dprint_plugin_dlang::*;

fn main() {
  let global_config = GlobalConfiguration::default();

  run_specs(
    &PathBuf::from("./tests/specs"),
    &ParseSpecOptions {
      default_file_name: "file.d",
    },
    &RunSpecsOptions {
      fix_failures: std::env::var("FIX_SPECS").is_ok(),
      format_twice: true,
    },
    Arc::new(move |file_path, file_text, _range, spec_config| {
      let spec_config: ConfigKeyMap = serde_json::from_value(spec_config.clone().into()).unwrap();
      let config_result = resolve_config(spec_config, &global_config);
      ensure_no_diagnostics(&config_result.diagnostics);
      Ok(format_text(file_path, file_text, &config_result.config)?)
    }),
    Arc::new(move |_, _, _| panic!("tracing isn't supported")),
  )
}
