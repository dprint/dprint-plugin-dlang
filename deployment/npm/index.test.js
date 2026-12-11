// @ts-check
const assert = require("assert");
const createFromBuffer = require("@dprint/formatter").createFromBuffer;
const getBuffer = require("./index").getBuffer;

const formatter = createFromBuffer(getBuffer());
const result = formatter.formatText({
  filePath: "file.d",
  fileText: "void main(){writeln(\"hi\");}",
});

assert.strictEqual(result, "void main()\n{\n    writeln(\"hi\");\n}\n");
