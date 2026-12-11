# dprint-plugin-dlang

[![npm version](https://img.shields.io/npm/v/@dprint/dlang.svg)](https://www.npmjs.com/package/@dprint/dlang) [![CI](https://github.com/dprint/dprint-plugin-dlang/workflows/CI/badge.svg)](https://github.com/dprint/dprint-plugin-dlang/actions?query=workflow%3ACI)

[D](https://dlang.org) formatting plugin for [dprint](https://github.com/dprint/dprint).

It formats D (`.d` and `.di`) files in the style of the [D style guide](https://dlang.org/dstyle.html) and Phobos by default, with its own parser, so nothing needs to be installed.

## Install

[Install](https://dprint.dev/install/) and [setup](https://dprint.dev/setup/) dprint.

Then in your project's directory with a dprint.json file, run:

```shellsession
dprint add dlang
```

## Configuration

To add configuration, specify a `"dlang"` key in your dprint.json:

```jsonc
{
  "dlang": {
    "braceStyle": "otbs",
    "lineWidth": 100,
  },
  "plugins": [
    // ...etc...
  ],
}
```

| Option             | Default  | Description                                                                                                                                                                                  |
| ------------------ | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `braceStyle`       | `allman` | Where the opening brace of a block goes: `allman` (on its own line), `otbs` (at the end of the line, with `} else {`) or `stroustrup` (at the end of the line, with `else` on its own line). |
| `indentCaseLabels` | `false`  | Whether to indent `case` and `default` labels from their `switch`, rather than line them up with it.                                                                                         |
| `spaceAfterCast`   | `true`   | Whether to put a space after a cast (ex. `cast(int) x`).                                                                                                                                     |
| `lineWidth`        | `120`    | The width of a line the printer will try to stay under.                                                                                                                                      |
| `indentWidth`      | `4`      | The number of spaces for an indent.                                                                                                                                                          |
| `useTabs`          | `false`  | Whether to indent with tabs.                                                                                                                                                                 |
| `newLineKind`      | `lf`     | The kind of newline to use: `auto`, `lf`, `crlf` or `system`.                                                                                                                                |

The defaults of `lineWidth`, `indentWidth`, `useTabs` and `newLineKind` are the D style guide's rather than dprint's, but the global configuration still applies when it's set.

## Behavior

- Formatting only ever changes the whitespace between tokens. The output is checked against the input before it's returned, and a file is left as it is with an error if anything else would change.
- A declaration or statement the parser doesn't understand is left exactly as it is, and the rest of the file is formatted. `asm` blocks are always left as they are.
- Line breaks in the input are kept for comments, for up to one blank line between declarations and statements, and between the elements of a list (array literal, struct initializer, arguments or parameters) that has a line break after its opening bracket. A single declaration after a `version`, `debug` or `static if` stays on the same line when it was on the same line.
- A line that's too long breaks at its outermost operators and commas first: between arguments before inside a nested call, at `||` before the `&&`s in its operands, and before `~`, `+` and `-` in long concatenations and sums.
- A function literal's body stays on one line when it was written on one line, is short, and has no statements with bodies of their own (ex. `(a) { return a + 1; }`). Otherwise it goes on lines of its own.
- A `// dprint-ignore` comment leaves the declaration or statement after it as it is, and a `// dprint-ignore-file` comment at the start of a file leaves the whole file as it is.
- A file that starts with `Ddoc` is documentation, which is left as it is. Files that use the `.d` extension for something other than D (ex. DTrace scripts) are reported as errors.
- Range formatting isn't supported, so a request to format part of a file leaves it as it is.

## JS Formatting API

- [JS Formatter](https://github.com/dprint/js-formatter) - Browser/Deno and Node
- [npm package](https://www.npmjs.com/package/@dprint/dlang)

## License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.
