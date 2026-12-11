# @dprint/dlang

npm distribution of [dprint-plugin-dlang](https://github.com/dprint/dprint-plugin-dlang), which formats [D](https://dlang.org) code.

Use this with [@dprint/formatter](https://github.com/dprint/js-formatter) or just use @dprint/formatter and download the [dprint-plugin-dlang Wasm file](https://github.com/dprint/dprint-plugin-dlang/releases).

## Example

```ts
import { getBuffer } from "@dprint/dlang";
import { createFromBuffer } from "@dprint/formatter";

const formatter = createFromBuffer(getBuffer());

console.log(formatter.formatText({
  filePath: "main.d",
  fileText: "void main(){writeln(\"hi\");}",
}));
```
