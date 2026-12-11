//! Ids for the keywords, operators and punctuation, which the parser and the generator match on
//! rather than comparing text.

/// What a token is, when it's a keyword, an operator or punctuation. The variants are in groups,
/// so the methods that check for a group compare with a range.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Id {
  /// Past the last token.
  End,
  /// A literal, a comment or anything else that isn't an identifier, keyword or operator.
  Other,
  /// An identifier that isn't one of the words below.
  Ident,
  /// `body`
  Body,
  /// `C`
  C,
  /// `__rvalue`
  Rvalue,
  /// `=`
  Assign,
  /// `+=`
  PlusAssign,
  /// `-=`
  MinusAssign,
  /// `*=`
  StarAssign,
  /// `/=`
  SlashAssign,
  /// `%=`
  PercentAssign,
  /// `&=`
  AmpAssign,
  /// `|=`
  PipeAssign,
  /// `^=`
  CaretAssign,
  /// `~=`
  TildeAssign,
  /// `<<=`
  ShiftLeftAssign,
  /// `>>=`
  ShiftRightAssign,
  /// `>>>=`
  UnsignedShiftRightAssign,
  /// `^^=`
  PowerAssign,
  /// `(`
  LParen,
  /// `)`
  RParen,
  /// `[`
  LBracket,
  /// `]`
  RBracket,
  /// `{`
  LBrace,
  /// `}`
  RBrace,
  /// `?`
  Question,
  /// `,`
  Comma,
  /// `;`
  Semicolon,
  /// `:`
  Colon,
  /// `$`
  Dollar,
  /// `@`
  At,
  /// `.`
  Dot,
  /// `..`
  DotDot,
  /// `...`
  Ellipsis,
  /// `>`
  Greater,
  /// `>=`
  GreaterEqual,
  /// `>>`
  ShiftRight,
  /// `>>>`
  UnsignedShiftRight,
  /// `<`
  Less,
  /// `<=`
  LessEqual,
  /// `<<`
  ShiftLeft,
  /// `^`
  Caret,
  /// `^^`
  Power,
  /// `&`
  Amp,
  /// `&&`
  AmpAmp,
  /// `|`
  Pipe,
  /// `||`
  PipePipe,
  /// `+`
  Plus,
  /// `++`
  PlusPlus,
  /// `-`
  Minus,
  /// `--`
  MinusMinus,
  /// `==`
  Equal,
  /// `=>`
  Arrow,
  /// `*`
  Star,
  /// `/`
  Slash,
  /// `%`
  Percent,
  /// `~`
  Tilde,
  /// `!`
  Bang,
  /// `!=`
  NotEqual,
  /// `bool`
  Bool,
  /// `byte`
  Byte,
  /// `ubyte`
  Ubyte,
  /// `short`
  Short,
  /// `ushort`
  Ushort,
  /// `int`
  Int,
  /// `uint`
  Uint,
  /// `long`
  Long,
  /// `ulong`
  Ulong,
  /// `cent`
  Cent,
  /// `ucent`
  Ucent,
  /// `char`
  Char,
  /// `wchar`
  Wchar,
  /// `dchar`
  Dchar,
  /// `float`
  Float,
  /// `double`
  Double,
  /// `real`
  Real,
  /// `ifloat`
  Ifloat,
  /// `idouble`
  Idouble,
  /// `ireal`
  Ireal,
  /// `cfloat`
  Cfloat,
  /// `cdouble`
  Cdouble,
  /// `creal`
  Creal,
  /// `void`
  Void,
  /// `abstract`
  Abstract,
  /// `alias`
  Alias,
  /// `align`
  Align,
  /// `asm`
  Asm,
  /// `assert`
  Assert,
  /// `auto`
  Auto,
  /// `break`
  Break,
  /// `case`
  Case,
  /// `cast`
  Cast,
  /// `catch`
  Catch,
  /// `class`
  Class,
  /// `const`
  Const,
  /// `continue`
  Continue,
  /// `debug`
  Debug,
  /// `default`
  Default,
  /// `delegate`
  Delegate,
  /// `delete`
  Delete,
  /// `deprecated`
  Deprecated,
  /// `do`
  Do,
  /// `else`
  Else,
  /// `enum`
  Enum,
  /// `export`
  Export,
  /// `extern`
  Extern,
  /// `false`
  False,
  /// `final`
  Final,
  /// `finally`
  Finally,
  /// `for`
  For,
  /// `foreach`
  Foreach,
  /// `foreach_reverse`
  ForeachReverse,
  /// `function`
  Function,
  /// `goto`
  Goto,
  /// `if`
  If,
  /// `immutable`
  Immutable,
  /// `import`
  Import,
  /// `in`
  In,
  /// `inout`
  Inout,
  /// `interface`
  Interface,
  /// `invariant`
  Invariant,
  /// `is`
  Is,
  /// `lazy`
  Lazy,
  /// `macro`
  Macro,
  /// `mixin`
  Mixin,
  /// `module`
  Module,
  /// `new`
  New,
  /// `nothrow`
  Nothrow,
  /// `null`
  Null,
  /// `out`
  Out,
  /// `override`
  Override,
  /// `package`
  Package,
  /// `pragma`
  Pragma,
  /// `private`
  Private,
  /// `protected`
  Protected,
  /// `public`
  Public,
  /// `pure`
  Pure,
  /// `ref`
  Ref,
  /// `return`
  Return,
  /// `scope`
  Scope,
  /// `shared`
  Shared,
  /// `static`
  Static,
  /// `struct`
  Struct,
  /// `super`
  Super,
  /// `switch`
  Switch,
  /// `synchronized`
  Synchronized,
  /// `template`
  Template,
  /// `this`
  This,
  /// `throw`
  Throw,
  /// `true`
  True,
  /// `try`
  Try,
  /// `typeid`
  Typeid,
  /// `typeof`
  Typeof,
  /// `union`
  Union,
  /// `unittest`
  Unittest,
  /// `version`
  Version,
  /// `while`
  While,
  /// `with`
  With,
  /// `__FILE__`
  DunderFile,
  /// `__FILE_FULL_PATH__`
  DunderFileFullPath,
  /// `__MODULE__`
  DunderModule,
  /// `__LINE__`
  DunderLine,
  /// `__FUNCTION__`
  DunderFunction,
  /// `__PRETTY_FUNCTION__`
  DunderPrettyFunction,
  /// `__gshared`
  DunderGshared,
  /// `__traits`
  DunderTraits,
  /// `__vector`
  DunderVector,
  /// `__parameters`
  DunderParameters,
}

impl Id {
  /// Gets the id of an identifier or keyword.
  pub fn word(text: &str) -> Id {
    // matching on the length first leaves only a few words to compare the text with
    match text.len() {
      1 => match text {
        "C" => Id::C,
        _ => Id::Ident,
      },
      2 => match text {
        "do" => Id::Do,
        "if" => Id::If,
        "in" => Id::In,
        "is" => Id::Is,
        _ => Id::Ident,
      },
      3 => match text {
        "int" => Id::Int,
        "asm" => Id::Asm,
        "for" => Id::For,
        "new" => Id::New,
        "out" => Id::Out,
        "ref" => Id::Ref,
        "try" => Id::Try,
        _ => Id::Ident,
      },
      4 => match text {
        "body" => Id::Body,
        "bool" => Id::Bool,
        "byte" => Id::Byte,
        "uint" => Id::Uint,
        "long" => Id::Long,
        "cent" => Id::Cent,
        "char" => Id::Char,
        "real" => Id::Real,
        "void" => Id::Void,
        "auto" => Id::Auto,
        "case" => Id::Case,
        "cast" => Id::Cast,
        "else" => Id::Else,
        "enum" => Id::Enum,
        "goto" => Id::Goto,
        "lazy" => Id::Lazy,
        "null" => Id::Null,
        "pure" => Id::Pure,
        "this" => Id::This,
        "true" => Id::True,
        "with" => Id::With,
        _ => Id::Ident,
      },
      5 => match text {
        "ubyte" => Id::Ubyte,
        "short" => Id::Short,
        "ulong" => Id::Ulong,
        "ucent" => Id::Ucent,
        "wchar" => Id::Wchar,
        "dchar" => Id::Dchar,
        "float" => Id::Float,
        "ireal" => Id::Ireal,
        "creal" => Id::Creal,
        "alias" => Id::Alias,
        "align" => Id::Align,
        "break" => Id::Break,
        "catch" => Id::Catch,
        "class" => Id::Class,
        "const" => Id::Const,
        "debug" => Id::Debug,
        "false" => Id::False,
        "final" => Id::Final,
        "inout" => Id::Inout,
        "macro" => Id::Macro,
        "mixin" => Id::Mixin,
        "scope" => Id::Scope,
        "super" => Id::Super,
        "throw" => Id::Throw,
        "union" => Id::Union,
        "while" => Id::While,
        _ => Id::Ident,
      },
      6 => match text {
        "ushort" => Id::Ushort,
        "double" => Id::Double,
        "ifloat" => Id::Ifloat,
        "cfloat" => Id::Cfloat,
        "assert" => Id::Assert,
        "delete" => Id::Delete,
        "export" => Id::Export,
        "extern" => Id::Extern,
        "import" => Id::Import,
        "module" => Id::Module,
        "pragma" => Id::Pragma,
        "public" => Id::Public,
        "return" => Id::Return,
        "shared" => Id::Shared,
        "static" => Id::Static,
        "struct" => Id::Struct,
        "switch" => Id::Switch,
        "typeid" => Id::Typeid,
        "typeof" => Id::Typeof,
        _ => Id::Ident,
      },
      7 => match text {
        "idouble" => Id::Idouble,
        "cdouble" => Id::Cdouble,
        "default" => Id::Default,
        "finally" => Id::Finally,
        "foreach" => Id::Foreach,
        "nothrow" => Id::Nothrow,
        "package" => Id::Package,
        "private" => Id::Private,
        "version" => Id::Version,
        _ => Id::Ident,
      },
      8 => match text {
        "__rvalue" => Id::Rvalue,
        "abstract" => Id::Abstract,
        "continue" => Id::Continue,
        "delegate" => Id::Delegate,
        "function" => Id::Function,
        "override" => Id::Override,
        "template" => Id::Template,
        "unittest" => Id::Unittest,
        "__FILE__" => Id::DunderFile,
        "__LINE__" => Id::DunderLine,
        "__traits" => Id::DunderTraits,
        "__vector" => Id::DunderVector,
        _ => Id::Ident,
      },
      9 => match text {
        "immutable" => Id::Immutable,
        "interface" => Id::Interface,
        "invariant" => Id::Invariant,
        "protected" => Id::Protected,
        "__gshared" => Id::DunderGshared,
        _ => Id::Ident,
      },
      10 => match text {
        "deprecated" => Id::Deprecated,
        "__MODULE__" => Id::DunderModule,
        _ => Id::Ident,
      },
      12 => match text {
        "synchronized" => Id::Synchronized,
        "__FUNCTION__" => Id::DunderFunction,
        "__parameters" => Id::DunderParameters,
        _ => Id::Ident,
      },
      15 => match text {
        "foreach_reverse" => Id::ForeachReverse,
        _ => Id::Ident,
      },
      18 => match text {
        "__FILE_FULL_PATH__" => Id::DunderFileFullPath,
        _ => Id::Ident,
      },
      19 => match text {
        "__PRETTY_FUNCTION__" => Id::DunderPrettyFunction,
        _ => Id::Ident,
      },
      _ => Id::Ident,
    }
  }

  /// Gets the id of the longest operator at the start of the bytes that `at` gives, which is 0
  /// past their end, or `Id::End` when there's no operator there.
  ///
  /// It's always inlined, since it's called for every operator when lexing.
  #[inline(always)]
  pub fn operator(at: impl Fn(usize) -> u8) -> Id {
    match at(0) {
      b'(' => Id::LParen,
      b')' => Id::RParen,
      b'[' => Id::LBracket,
      b']' => Id::RBracket,
      b'{' => Id::LBrace,
      b'}' => Id::RBrace,
      b'?' => Id::Question,
      b',' => Id::Comma,
      b';' => Id::Semicolon,
      b':' => Id::Colon,
      b'$' => Id::Dollar,
      b'@' => Id::At,
      b'.' => match (at(1), at(2)) {
        (b'.', b'.') => Id::Ellipsis,
        (b'.', _) => Id::DotDot,
        _ => Id::Dot,
      },
      b'>' => match (at(1), at(2), at(3)) {
        (b'>', b'>', b'=') => Id::UnsignedShiftRightAssign,
        (b'>', b'>', _) => Id::UnsignedShiftRight,
        (b'>', b'=', _) => Id::ShiftRightAssign,
        (b'>', _, _) => Id::ShiftRight,
        (b'=', _, _) => Id::GreaterEqual,
        _ => Id::Greater,
      },
      b'<' => match (at(1), at(2)) {
        (b'<', b'=') => Id::ShiftLeftAssign,
        (b'<', _) => Id::ShiftLeft,
        (b'=', _) => Id::LessEqual,
        _ => Id::Less,
      },
      b'^' => match (at(1), at(2)) {
        (b'^', b'=') => Id::PowerAssign,
        (b'^', _) => Id::Power,
        (b'=', _) => Id::CaretAssign,
        _ => Id::Caret,
      },
      b'&' => match at(1) {
        b'&' => Id::AmpAmp,
        b'=' => Id::AmpAssign,
        _ => Id::Amp,
      },
      b'|' => match at(1) {
        b'|' => Id::PipePipe,
        b'=' => Id::PipeAssign,
        _ => Id::Pipe,
      },
      b'+' => match at(1) {
        b'+' => Id::PlusPlus,
        b'=' => Id::PlusAssign,
        _ => Id::Plus,
      },
      b'-' => match at(1) {
        b'-' => Id::MinusMinus,
        b'=' => Id::MinusAssign,
        _ => Id::Minus,
      },
      b'=' => match at(1) {
        b'=' => Id::Equal,
        b'>' => Id::Arrow,
        _ => Id::Assign,
      },
      b'*' if at(1) == b'=' => Id::StarAssign,
      b'*' => Id::Star,
      b'/' if at(1) == b'=' => Id::SlashAssign,
      b'/' => Id::Slash,
      b'%' if at(1) == b'=' => Id::PercentAssign,
      b'%' => Id::Percent,
      b'~' if at(1) == b'=' => Id::TildeAssign,
      b'~' => Id::Tilde,
      b'!' if at(1) == b'=' => Id::NotEqual,
      b'!' => Id::Bang,
      _ => Id::End,
    }
  }

  /// Gets the text of a keyword, operator or contextual word, which is empty for the others.
  pub fn text(self) -> &'static str {
    TEXTS[self as usize]
  }

  /// Whether it's an identifier, including the words that only mean something in some places
  /// (ex. `body`).
  pub fn is_ident(self) -> bool {
    (Id::Ident..=Id::Rvalue).contains(&self)
  }

  pub fn is_keyword(self) -> bool {
    self >= Id::Bool
  }

  pub fn is_basic_type(self) -> bool {
    (Id::Bool..=Id::Void).contains(&self)
  }

  pub fn is_assign_op(self) -> bool {
    (Id::Assign..=Id::PowerAssign).contains(&self)
  }
}

const TEXTS: [&str; 169] = [
  "",
  "",
  "",
  "body",
  "C",
  "__rvalue",
  "=",
  "+=",
  "-=",
  "*=",
  "/=",
  "%=",
  "&=",
  "|=",
  "^=",
  "~=",
  "<<=",
  ">>=",
  ">>>=",
  "^^=",
  "(",
  ")",
  "[",
  "]",
  "{",
  "}",
  "?",
  ",",
  ";",
  ":",
  "$",
  "@",
  ".",
  "..",
  "...",
  ">",
  ">=",
  ">>",
  ">>>",
  "<",
  "<=",
  "<<",
  "^",
  "^^",
  "&",
  "&&",
  "|",
  "||",
  "+",
  "++",
  "-",
  "--",
  "==",
  "=>",
  "*",
  "/",
  "%",
  "~",
  "!",
  "!=",
  "bool",
  "byte",
  "ubyte",
  "short",
  "ushort",
  "int",
  "uint",
  "long",
  "ulong",
  "cent",
  "ucent",
  "char",
  "wchar",
  "dchar",
  "float",
  "double",
  "real",
  "ifloat",
  "idouble",
  "ireal",
  "cfloat",
  "cdouble",
  "creal",
  "void",
  "abstract",
  "alias",
  "align",
  "asm",
  "assert",
  "auto",
  "break",
  "case",
  "cast",
  "catch",
  "class",
  "const",
  "continue",
  "debug",
  "default",
  "delegate",
  "delete",
  "deprecated",
  "do",
  "else",
  "enum",
  "export",
  "extern",
  "false",
  "final",
  "finally",
  "for",
  "foreach",
  "foreach_reverse",
  "function",
  "goto",
  "if",
  "immutable",
  "import",
  "in",
  "inout",
  "interface",
  "invariant",
  "is",
  "lazy",
  "macro",
  "mixin",
  "module",
  "new",
  "nothrow",
  "null",
  "out",
  "override",
  "package",
  "pragma",
  "private",
  "protected",
  "public",
  "pure",
  "ref",
  "return",
  "scope",
  "shared",
  "static",
  "struct",
  "super",
  "switch",
  "synchronized",
  "template",
  "this",
  "throw",
  "true",
  "try",
  "typeid",
  "typeof",
  "union",
  "unittest",
  "version",
  "while",
  "with",
  "__FILE__",
  "__FILE_FULL_PATH__",
  "__MODULE__",
  "__LINE__",
  "__FUNCTION__",
  "__PRETTY_FUNCTION__",
  "__gshared",
  "__traits",
  "__vector",
  "__parameters",
];
