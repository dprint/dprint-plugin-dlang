//! Formats every D file in a directory to find bugs: files that panic, would have their code
//! changed, are unstable (formatting the output again changes it), or have code the parser
//! doesn't understand.
//!
//! cargo run --release --example corpus -- <directory> [--line-width N] [--verbose] [--write]

use std::path::Path;
use std::path::PathBuf;
use std::time::Instant;

use dprint_plugin_dlang::configuration::ConfigurationBuilder;

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let dir = PathBuf::from(&args[0]);
  let verbose = args.iter().any(|a| a == "--verbose");
  let write = args.iter().any(|a| a == "--write");
  let mut builder = ConfigurationBuilder::new();
  if let Some(i) = args.iter().position(|a| a == "--line-width") {
    builder.line_width(args[i + 1].parse().unwrap());
  }
  let config = builder.build();

  let mut files = Vec::new();
  collect_files(&dir, &mut files);
  files.sort();

  let (mut changed, mut unchanged, mut problems, mut unparsed_files, mut unparsed_regions) = (0, 0, 0, 0, 0);
  let mut slow = Vec::new();
  for file in &files {
    let Ok(text) = std::fs::read_to_string(file) else {
      continue;
    };
    let display = file
      .strip_prefix(&dir)
      .unwrap_or(file)
      .display()
      .to_string()
      .replace('\\', "/");
    let start = Instant::now();
    let result = std::panic::catch_unwind(|| dprint_plugin_dlang::format_text(file, &text, &config));
    let elapsed = start.elapsed();
    if elapsed.as_millis() > 500 {
      slow.push((display.clone(), elapsed.as_millis()));
    }
    let formatted = match result {
      Err(_) => {
        println!("PANIC {display}");
        problems += 1;
        continue;
      }
      Ok(Err(err)) => {
        println!("ERROR {display}: {err}");
        problems += 1;
        continue;
      }
      Ok(Ok(None)) => {
        unchanged += 1;
        text.clone()
      }
      Ok(Ok(Some(formatted))) => {
        changed += 1;
        if write {
          std::fs::write(file, &formatted).unwrap();
        }
        formatted
      }
    };
    match std::panic::catch_unwind(|| dprint_plugin_dlang::format_text(file, &formatted, &config)) {
      Ok(Ok(None)) => {}
      Ok(Ok(Some(again))) => {
        problems += 1;
        println!("UNSTABLE {display}");
        if verbose {
          print_first_difference(&formatted, &again);
        }
      }
      _ => {
        problems += 1;
        println!("SECOND FORMAT FAILED {display}");
      }
    }
    let regions = dprint_plugin_dlang::unparsed_regions(&text);
    if !regions.is_empty() {
      unparsed_files += 1;
      unparsed_regions += regions.len();
      if verbose {
        for (line, first_line) in regions {
          println!("UNPARSED {display}:{line}: {}", first_line.trim());
        }
      }
    }
  }
  slow.sort_by_key(|(_, ms)| std::cmp::Reverse(*ms));
  for (file, ms) in slow.iter().take(10) {
    println!("SLOW {file}: {ms} ms");
  }
  println!(
    "{} files: {changed} changed, {unchanged} unchanged, {problems} problems, {unparsed_regions} unparsed regions in {unparsed_files} files",
    files.len()
  );
  if problems > 0 {
    std::process::exit(1);
  }
}

fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) {
  let Ok(entries) = std::fs::read_dir(dir) else {
    return;
  };
  for entry in entries.flatten() {
    let path = entry.path();
    if path.is_dir() {
      collect_files(&path, files);
    } else if path.extension().is_some_and(|e| e == "d" || e == "di") {
      files.push(path);
    }
  }
}

fn print_first_difference(a: &str, b: &str) {
  for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
    if x != y {
      println!("  line {}:\n  - {x}\n  + {y}", i + 1);
      return;
    }
  }
}
