# dprint-plugin-dlang

D formatting plugin for dprint, with its own lexer, parser and formatter that build dprint-core's IR.

## Commands

- `cargo test` — run all tests
- `cargo test --test specs` — run only the spec tests
- `cargo clippy --all-targets --all-features -- -D warnings` — lint
- `cargo build --target wasm32-unknown-unknown --features wasm --release` — build the wasm plugin
- `cd deployment/npm && node setup.js && npm test` — test the npm package (requires wasm build first)
- `cargo run --example fmt -- <file.d> [config json]` — format a file and print the result
- `cargo run --release --example corpus -- <directory>` — format the D files of a directory to find bugs (see [Corpus](#corpus))

## Architecture

The pipeline is lex → parse → generate IR → print → verify.

- `src/lexer.rs` — splits the text into tokens, keeping every token's exact text and the number of newlines before it. Comments are tokens too. Each token has an `Id` (`src/token_id.rs`) saying which keyword, operator or punctuation it is, which the parser and the generator match on instead of comparing text
- `src/parser.rs` — a recursive descent parser that builds a concrete syntax tree of the tokens that aren't comments. It gives every token a `Role` (binary operator, prefix operator, template `!`, type suffix, ...), which decides the spacing around it. A declaration or statement it can't parse becomes a `Verbatim` node, and the parser recovers at the next one. It gives up on the top-level declaration once it's past `MAX_DEPTH` levels of nesting, so deep code is left as it is rather than overflowing the stack, and everything after that in the declaration fails straight away so backtracking can't take exponential time. The nodes are in a `bumpalo` arena. Function literal blocks and `type_or_expr` results are memoized while it's speculating (with the roles they gave), which keeps code that's parsed again at each level of nesting from taking exponential time
- `src/generation.rs` — generates the IR. The kinds of the nodes decide the layout (newlines, indentation, braces), `needs_space` decides the spacing from the roles, and the comments are written as the tokens around them are. Each declaration or statement has a continuation indent for its wrapped lines, which is closed before a body and suspended inside function literals and multi-line lists
- `src/verify.rs` — checks that the output has the same tokens as the input, ignoring whitespace, line endings and the indentation of block comment lines. Where the output has the same bytes as the input from a token on, or a token's text followed by ASCII whitespace or the same 4 bytes as in the input, it doesn't lex the output, since the lexer never looks more than 3 bytes past a token to decide where it ends. Everything else is lexed and compared as before. Its tests check it accepts and rejects the same corrupted outputs as lexing all of the output
- `src/format_text.rs` — formatting a file, which errors rather than return changed code
- `src/wasm_plugin.rs` — dprint wasm plugin interface (compiled only for wasm32 target with `wasm` feature)
- `src/configuration/` — config types, resolution, and builder
- `build.rs` — gives the wasm module an 8 MiB stack
- `deployment/npm/` — npm package that ships `plugin.wasm`
- `deployment/schema.json` — JSON schema for plugin configuration
- `scripts/generateReleaseNotes.ts` — generates changelog for GitHub releases

## Performance

Benchmark on `david-new` as in mission-control's `tasks/benchmark-plugin.md`, and check the `dlang` regression suite formats the same. What helped (2026-12-11, about 2.3× faster natively and in Wasm): `match`es instead of scanning keyword and operator lists, `memchr` for comments, strings and line ends, joining neighbouring tokens into one printed string, comparing long texts 16 bytes at a time instead of `memcmp`, and the arena. A second round (2026-12-11, about 20–25% faster in Wasm and 20–40% natively): token ids instead of comparing token text in the parser and the generator, and verifying without lexing the output where it has the same bytes as the input. `.cargo/config.toml` builds the Wasm plugin with `+simd128`. Measured on its own, it was between 1% faster and 3% slower on typical files (within the noise between builds) and 4% faster on table-heavy files like `unicode_tables.d`. Lexing is now about a sixth of the time in Wasm, parsing about 35% and generating the IR about a third.

## Principles

- Formatting only ever changes the whitespace between tokens. Anything the parser doesn't understand is left as it is rather than reported, so new or unusual syntax doesn't stop the rest of the file from being formatted
- Formatting must be stable: formatting the output again gives the same output. Every spec is formatted twice to check this. Line breaks in the input only decide the output where the output keeps the same line break (ex. a list with a line break after its opening bracket), which keeps them stable
- The default style is the D style guide's and Phobos': Allman braces, four spaces, `case` lined up with its `switch`, attribute labels (`private:`) outdented, and template constraints on their own line

## Adding a new config option

1. Add the field to `Configuration` in `src/configuration/configuration.rs` (add enums with `generate_str_to_from!` if needed)
2. Add resolution in `src/configuration/resolve_config.rs` using `get_value()`
3. Add a builder method in `src/configuration/builder.rs` and update the `check_all_values_set` test
4. Use it in `src/generation.rs`
5. Add the property to `deployment/schema.json` and the table in `README.md`
6. Add a spec test file in `tests/specs/Config/`

## Test specs

Spec files live in `tests/specs/` and use the dprint-development format:

- `== message ==` starts a test case
- `[expect]` separates input from expected output
- `~~ key: value, key: value ~~` at the top of a file sets config for all specs in that file
- Each config variation needs its own file since config is file-level
- Don't use the runner's fix mode (`FIX_SPECS=1`). It once wrote a 23 GB spec file. Write the expected output by hand, or format the input with the `fmt` example and review it

## Corpus

`cargo run --release --example corpus -- <directory>` formats every `.d` and `.di` file in the directory. It reports any file that panics, would have more than its whitespace changed, or is unstable, and exits with an error if any do. `--verbose` also lists the declarations and statements the parser didn't understand, and where an unstable file first differs. `--line-width 40` formats at another width, since a narrow width breaks far more, and `--write` writes the formatted files, to review the changes with git.

The `import` directory of an [LDC](https://github.com/ldc-developers/ldc/releases) release (druntime and Phobos, about 730 files) formats with no problems and no unparsed code at widths 40, 80 and 120. Run it after changing the lexer, parser or layout, and before a release. When it finds a bug, add a spec reproducing it along with the fix.

The `dlang` suite of the local `V:\dprint-regressions` repo is about 2,500 files of real D (Phobos, dmd and its tests, dub, vibe.d, arsd, mir-algorithm and more), formatted with two configs and committed, so `deno task fmt dlang ../dprint-plugin-dlang` there and `git diff` show what a change does to real code. The only code in it the parser doesn't understand is rare syntax in dmd's tests (tuple unpacking, `mixin X = ...`, `delete` as a name).

Not every `.d` file is D: DTrace scripts and make dependency files use the extension too. A stray `#` or `\` is a lex error, so those are reported rather than formatted, and a file starting with `Ddoc` (documentation) is left as it is.

## Releases

- Manual: trigger the `release` workflow with patch/minor
- On tag push: CI creates a GitHub release with `plugin.wasm`, and `publish` publishes the crate to crates.io (trusted publishing) and the Wasm to npm
