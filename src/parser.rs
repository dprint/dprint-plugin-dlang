//! Parses the tokens into a concrete syntax tree.
//!
//! The tree keeps every significant token, so generating it in order writes the whole file. Each
//! token is also given a [`Role`], which decides the spacing around it.
//!
//! A declaration or statement the parser doesn't understand becomes a [`Kind::Verbatim`] node,
//! which is written exactly as it was in the input.

use std::collections::BTreeMap;

use bumpalo::Bump;

use crate::lexer::Token;
use crate::lexer::TokenKind;
use crate::token_id::Id;

/// What a token is, as far as the spacing around it goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Role {
  #[default]
  Plain,
  /// A binary operator, which has a space on both sides.
  Binary,
  /// A binary operator the line may be broken before.
  BinaryBreak,
  /// A prefix operator, which has no space after it.
  Unary,
  /// A postfix operator, which has no space before it.
  Postfix,
  /// The `!` of a template instance.
  TemplateBang,
  /// A `*` or `[` after a type, which has no space before it.
  TypeSuffix,
  /// A colon with no space before it and a space after it (ex. labels, `case`, keys).
  ColonTight,
  /// A colon with a space on both sides (ex. base classes, imported symbols).
  ColonSpaced,
  /// A `.` that starts a name at module scope (ex. `.foo`).
  ModuleDot,
  /// The `)` of a cast.
  CastClose,
  /// The `@` of an attribute.
  AttrAt,
  /// The `!` of `!is` and `!in`.
  NotBinary,
  /// The `~` of a destructor.
  Tilde,
  /// A comma the line may be broken after.
  CommaBreak,
  /// `else`, `catch`, `finally` or the `while` of a `do` statement, which follow a body.
  BodyContinuation,
  /// A token with no space on either side (ex. the `-` of `Objective-C`).
  Joined,
  /// The only template argument of a template instance without parentheses (ex. the `"+="` of
  /// `atomicOp!"+="(x, 1)`), which a call's `(` or an index's `[` follows without a space (ex.
  /// the `1` of `get!1[0]`).
  TemplateArg,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
  Module,
  Generic,
  /// A block of statements.
  Block,
  /// A block of declarations.
  DeclBlock,
  /// The braces and members of an enum.
  EnumBody,
  EnumMember,
  /// The body of a statement or declaration that holds a block or a statement.
  Body,
  /// A single declaration after a conditional (ex. `version (X) int x;`), which stays on the same
  /// line when it was on the same line in the input.
  DeclBody,
  /// A `case` or `default` label and the statements after it.
  CaseStmt,
  /// A label and the statement after it.
  Label,
  /// An attribute followed by a colon (ex. `private:`).
  AttrColon,
  /// An `in`, `out` or `do` of a function.
  Contract,
  /// A function literal or lambda.
  FnLiteral,
  ArrayLit,
  StructInit,
  /// A list in parentheses (ex. arguments, parameters or template arguments).
  ParenList,
  /// The template parameters of a declaration, which are written like a `ParenList` (ex. the
  /// `(T)` of `void f(T)(T x)`).
  TemplateParams,
  /// A binary expression (ex. `a + b`).
  Binary,
  /// Something the printer prefers not to break inside of, which makes it break outside of it
  /// first (ex. the initializer of one of several variables).
  Group,
  /// A template constraint.
  Constraint,
  /// Tokens that are written exactly as they are in the input.
  Verbatim,
}

#[derive(Clone, Copy)]
pub struct Node<'b> {
  pub kind: Kind,
  /// The children, which are in an arena rather than each allocated on their own.
  pub children: &'b [Elem<'b>],
}

#[derive(Clone, Copy)]
pub enum Elem<'b> {
  /// The index of a token.
  Tok(usize),
  Node(Node<'b>),
}

impl Node<'_> {
  pub fn first_token(&self) -> Option<usize> {
    self.children.iter().find_map(|c| match c {
      Elem::Tok(i) => Some(*i),
      Elem::Node(n) => n.first_token(),
    })
  }

  pub fn last_token(&self) -> Option<usize> {
    self.children.iter().rev().find_map(|c| match c {
      Elem::Tok(i) => Some(*i),
      Elem::Node(n) => n.last_token(),
    })
  }
}

pub struct ParseResult<'b> {
  pub module: Node<'b>,
  pub roles: Vec<Role>,
}

pub fn parse<'b>(tokens: &[Token], arena: &'b Bump) -> ParseResult<'b> {
  let mut sig = Vec::with_capacity(tokens.len());
  let mut ids = Vec::with_capacity(tokens.len());
  for (i, token) in tokens.iter().enumerate() {
    if !token.is_trivia() {
      sig.push(i);
      ids.push(token.id);
    }
  }
  let mut parser = Parser {
    toks: tokens,
    arena,
    child_vecs: Vec::new(),
    sig,
    ids,
    pos: 0,
    roles: vec![Role::Plain; tokens.len()],
    depth: 0,
    max_depth_reached: 0,
    depth_limit_hits: 0,
    gave_up: false,
    speculation: 0,
    memo: BTreeMap::new(),
    recording: 0,
    role_log: Vec::new(),
  };
  let module = parser.module();
  ParseResult {
    module,
    roles: parser.roles,
  }
}

type PResult<T> = Result<T, ()>;
type Children<'b> = Vec<Elem<'b>>;

/// How deeply the parser may recurse before giving up on the top-level declaration it's in, which
/// keeps it from running out of stack.
const MAX_DEPTH: u32 = 250;

struct Parser<'t, 'b> {
  toks: &'t [Token<'t>],
  arena: &'b Bump,
  /// Vectors to collect the children of nodes in, which are reused.
  child_vecs: Vec<Children<'b>>,
  /// The indexes of the tokens that aren't trivia.
  sig: Vec<usize>,
  /// The ids of the tokens that aren't trivia.
  ids: Vec<Id>,
  pos: usize,
  roles: Vec<Role>,
  depth: u32,
  /// The deepest `depth` has been, and how many times it was at `MAX_DEPTH`, which decide whether
  /// a memo is the same at another depth.
  max_depth_reached: u32,
  depth_limit_hits: u32,
  /// Whether the current top-level declaration went past `MAX_DEPTH`, after which everything else
  /// in it fails to parse straight away. Otherwise each alternative the parser backtracks to would
  /// go down to the limit again, which takes exponential time.
  gave_up: bool,
  /// How many parses are in progress whose results may be thrown away, after which the parser
  /// backtracks and parses the same tokens again.
  speculation: u32,
  /// The results of parsing function literal blocks and template arguments while speculating, so
  /// parsing the same tokens again reuses them. Without it, code that's parsed again at each level
  /// of nesting takes exponential time.
  memo: BTreeMap<(usize, MemoKind), Memo<'b>>,
  /// How many memos are being recorded.
  recording: u32,
  /// The roles given while recording memos, in order, which a memo gives again when it's used.
  role_log: Vec<(usize, Role)>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MemoKind {
  FnLiteralBlock,
  TypeOrExpr,
}

struct Memo<'b> {
  node: Node<'b>,
  /// The position after the node.
  end: usize,
  /// The tokens parsing the node gave roles to, and the last role each was given.
  roles: Vec<(usize, Role)>,
  /// How much deeper than where it started parsing the node went.
  depth: u32,
}

impl<'t, 'b> Parser<'t, 'b> {
  // ---- declarations ----

  fn module(&mut self) -> Node<'b> {
    let mut c = self.new_children();
    while !self.eof() {
      self.gave_up = false;
      c.push(Elem::Node(self.decl_or_island()));
    }
    self.node(Kind::Module, c)
  }

  fn decl_or_island(&mut self) -> Node<'b> {
    self.forget_memos();
    let save = self.pos;
    match self.declaration() {
      Ok(n) => n,
      Err(()) => {
        self.pos = save;
        self.island()
      }
    }
  }

  fn declaration(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.declaration_inner();
    self.depth -= 1;
    result
  }

  fn declaration_inner(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    if self.at(Id::Semicolon) {
      self.tok(&mut c);
      return Ok(self.node(Kind::Generic, c));
    }
    let had_attrs = self.attributes(&mut c)?;
    if had_attrs {
      if self.at(Id::Colon) {
        self.bump(&mut c, Role::ColonTight);
        return Ok(self.node(Kind::AttrColon, c));
      }
      if self.at(Id::LBrace) {
        let block = self.decl_block()?;
        c.push(self.body(block));
        return Ok(self.node(Kind::Generic, c));
      }
    }
    self.declaration_after_attributes(&mut c, had_attrs)?;
    Ok(self.node(Kind::Generic, c))
  }

  /// Parses the attributes and storage classes before a declaration and returns whether there
  /// were any.
  fn attributes(&mut self, c: &mut Children<'b>) -> PResult<bool> {
    let mut any = false;
    loop {
      match self.id(0) {
        Id::Auto if self.id(1) == Id::LBracket => break,
        Id::Public
        | Id::Private
        | Id::Protected
        | Id::Export
        | Id::Abstract
        | Id::Final
        | Id::Override
        | Id::Synchronized
        | Id::Auto
        | Id::DunderGshared
        | Id::Nothrow
        | Id::Pure
        | Id::Ref
        | Id::Lazy => {
          self.tok(c);
        }
        Id::Static => {
          if matches!(self.id(1), Id::If | Id::Assert | Id::Foreach | Id::ForeachReverse) {
            break;
          }
          self.tok(c);
        }
        Id::Const | Id::Immutable | Id::Shared | Id::Inout | Id::Scope => {
          if self.id(1) == Id::LParen {
            break;
          }
          self.tok(c);
        }
        Id::Extern => {
          self.tok(c);
          if self.at(Id::LParen) {
            c.push(Elem::Node(self.extern_args()?));
          }
        }
        Id::Package | Id::Align | Id::Deprecated | Id::Pragma => {
          self.tok(c);
          if self.at(Id::LParen) {
            c.push(Elem::Node(self.paren_args(true)?));
          }
        }
        Id::At => self.at_attribute(c)?,
        _ => break,
      }
      any = true;
    }
    Ok(any)
  }

  fn at_attribute(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.bump(c, Role::AttrAt);
    if self.at(Id::LParen) {
      c.push(Elem::Node(self.paren_args(true)?));
    } else if matches!(self.kind(0), Some(TokenKind::Number | TokenKind::String)) {
      self.tok(c);
    } else {
      // the name isn't qualified, so a `.` after it starts a name at module scope, as dmd reads it
      // (ex. `@safe .T f()`)
      self.expect_word(c)?;
      self.template_args(c)?;
      if self.at(Id::LParen) {
        c.push(Elem::Node(self.arg_list()?));
      }
    }
    Ok(())
  }

  fn extern_args(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    self.expect_word(&mut c)?;
    if self.at(Id::PlusPlus) {
      self.bump(&mut c, Role::Postfix);
    } else if self.at(Id::Minus) && self.id(1) == Id::C {
      self.bump(&mut c, Role::Joined);
      self.tok(&mut c);
    }
    while self.at(Id::Comma) {
      self.tok(&mut c);
      if matches!(self.id(0), Id::Class | Id::Struct) {
        self.tok(&mut c);
      } else {
        let arg = self.type_or_expr()?;
        c.push(Elem::Node(arg));
      }
    }
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::ParenList, c))
  }

  fn declaration_after_attributes(&mut self, c: &mut Children<'b>, had_attrs: bool) -> PResult<()> {
    match self.id(0) {
      Id::Module => {
        self.tok(c);
        self.qualified_name(c)?;
        self.expect(c, Id::Semicolon)
      }
      Id::Import if self.id(1) != Id::LParen => self.import_rest(c),
      Id::Alias => self.alias_rest(c),
      Id::Class | Id::Interface | Id::Struct | Id::Union => self.aggregate_rest(c),
      Id::Enum => self.enum_rest(c),
      Id::Template => {
        self.tok(c);
        self.expect_ident(c)?;
        c.push(Elem::Node(self.template_params()?));
        if self.at(Id::If) {
          c.push(Elem::Node(self.constraint()?));
        }
        let block = self.decl_block()?;
        c.push(self.body(block));
        Ok(())
      }
      Id::Mixin => self.mixin_rest(c),
      Id::Unittest => {
        self.tok(c);
        let block = self.block()?;
        c.push(self.body(block));
        Ok(())
      }
      Id::Invariant => self.invariant_rest(c),
      Id::This | Id::New => {
        self.tok(c);
        self.function_rest(c)
      }
      Id::Tilde if self.id(1) == Id::This => {
        self.bump(c, Role::Tilde);
        self.tok(c);
        self.function_rest(c)
      }
      Id::Version | Id::Debug => self.conditional_rest(c, false),
      Id::Static => self.static_rest(c, false),
      Id::Semicolon if had_attrs => self.expect(c, Id::Semicolon),
      _ => self.var_or_function_rest(c, had_attrs),
    }
  }

  fn var_or_function_rest(&mut self, c: &mut Children<'b>, had_attrs: bool) -> PResult<()> {
    // an alias reassignment in a template (ex. `Result = AliasSeq!(Result, T);`)
    if !had_attrs && self.is_ident(0) && self.id(1) == Id::Assign {
      self.tok(c);
      self.bump(c, Role::Binary);
      let target = self.type_or_expr()?;
      c.push(Elem::Node(target));
      return self.expect(c, Id::Semicolon);
    }
    // a storage class, then a name (ex. `auto x = 1;` or `auto f() {}`)
    if had_attrs && self.is_ident(0) && matches!(self.id(1), Id::Assign | Id::LParen) {
      if self.id(1) == Id::Assign {
        return self.declarators(c);
      }
      self.tok(c);
      return self.function_rest(c);
    }
    let ty = self.type_()?;
    c.push(Elem::Node(ty));
    if self.at(Id::Colon) {
      // an anonymous bitfield
      self.bump(c, Role::ColonSpaced);
      let e = self.assign_expr()?;
      c.push(Elem::Node(e));
      return self.expect(c, Id::Semicolon);
    }
    if !self.is_ident(0) {
      return Err(());
    }
    if self.id(1) == Id::LParen {
      self.tok(c);
      return self.function_rest(c);
    }
    self.declarators(c)
  }

  /// Parses the names and initializers of a variable declaration through the semicolon.
  fn declarators(&mut self, c: &mut Children<'b>) -> PResult<()> {
    loop {
      if !self.at(Id::Colon) {
        self.expect_ident(c)?;
      }
      if self.at(Id::Colon) {
        // a bitfield
        self.bump(c, Role::ColonSpaced);
        let e = self.ternary()?;
        c.push(Elem::Node(e));
      }
      if self.at(Id::Assign) {
        self.bump(c, Role::Binary);
        // a long declaration of several variables breaks between them first
        let init = self.initializer()?;
        let children = self.children_with(Elem::Node(init));
        let group = self.node(Kind::Group, children);
        c.push(Elem::Node(group));
      }
      if self.at(Id::Comma) {
        self.bump(c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(c, Id::Semicolon)
  }

  fn initializer(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.initializer_inner();
    self.depth -= 1;
    result
  }

  fn initializer_inner(&mut self) -> PResult<Node<'b>> {
    if self.at(Id::Void) && matches!(self.id(1), Id::Semicolon | Id::Comma | Id::RBrace | Id::RBracket) {
      let mut c = self.new_children();
      self.tok(&mut c);
      return Ok(self.node(Kind::Generic, c));
    }
    if self.at(Id::LBrace) {
      let save = self.pos;
      if let Ok(n) = self.speculate(Self::struct_init) {
        return Ok(n);
      }
      self.pos = save;
    }
    if self.at(Id::LBracket) {
      let save = self.pos;
      if let Ok(n) = self.speculate(|p| p.array_literal(true))
        && matches!(self.id(0), Id::Semicolon | Id::Comma | Id::RBrace | Id::RBracket)
      {
        return Ok(n);
      }
      self.pos = save;
    }
    self.assign_expr()
  }

  fn struct_init(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LBrace)?;
    while !self.at(Id::RBrace) {
      if self.is_ident(0) && self.id(1) == Id::Colon {
        self.tok(&mut c);
        self.bump(&mut c, Role::ColonTight);
      }
      let init = self.initializer()?;
      c.push(Elem::Node(init));
      if self.at(Id::Comma) {
        self.bump(&mut c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(&mut c, Id::RBrace)?;
    Ok(self.node(Kind::StructInit, c))
  }

  /// Parses a function after its name, from the parameters through the body.
  fn function_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    if !self.at(Id::LParen) {
      return Err(());
    }
    // `f(T)(T x)` has template parameters before the parameters
    if self.paren_followed_by(Id::LParen) {
      c.push(Elem::Node(self.template_params()?));
    }
    c.push(Elem::Node(self.param_list()?));
    self.function_attributes(c)?;
    if self.at(Id::If) {
      c.push(Elem::Node(self.constraint()?));
    }
    if self.at(Id::Assign) {
      // an eponymous template variable (ex. `enum isFoo(T) = ...;`)
      self.bump(c, Role::Binary);
      let init = self.initializer()?;
      c.push(Elem::Node(init));
      return self.expect(c, Id::Semicolon);
    }
    self.function_body(c)
  }

  /// Parses the parameters and attributes of a function type (ex. `int(int) @property`) into one
  /// node.
  fn function_type_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    let params = self.param_list()?;
    let mut f = self.children_with(Elem::Node(params));
    self.function_attributes(&mut f)?;
    c.push(Elem::Node(self.node(Kind::Generic, f)));
    Ok(())
  }

  fn function_attributes(&mut self, c: &mut Children<'b>) -> PResult<()> {
    loop {
      match self.id(0) {
        Id::Const
        | Id::Immutable
        | Id::Inout
        | Id::Shared
        | Id::Nothrow
        | Id::Pure
        | Id::Ref
        | Id::Return
        | Id::Scope
        | Id::Override
        | Id::Final
        | Id::Auto
        | Id::Rvalue => {
          if self.id(1) == Id::LParen && matches!(self.id(0), Id::Const | Id::Immutable | Id::Inout | Id::Shared) {
            break;
          }
          self.tok(c);
        }
        Id::At => self.at_attribute(c)?,
        _ => break,
      }
    }
    Ok(())
  }

  fn function_body(&mut self, c: &mut Children<'b>) -> PResult<()> {
    match self.id(0) {
      Id::Semicolon => self.expect(c, Id::Semicolon),
      Id::Arrow => {
        self.bump(c, Role::Binary);
        let e = self.assign_expr()?;
        c.push(Elem::Node(e));
        self.expect(c, Id::Semicolon)
      }
      _ => {
        let mut had_contracts = false;
        while self.at(Id::In) || self.at(Id::Out) {
          c.push(Elem::Node(self.contract()?));
          had_contracts = true;
        }
        if self.at(Id::Do) || (self.at(Id::Body) && self.id(1) == Id::LBrace) {
          let mut d = self.new_children();
          self.tok(&mut d);
          c.push(Elem::Node(self.node(Kind::Contract, d)));
        } else if had_contracts && self.at(Id::Semicolon) {
          return self.expect(c, Id::Semicolon);
        } else if had_contracts && !self.at(Id::LBrace) {
          // an interface function's contracts with no body
          return Ok(());
        }
        let block = self.block()?;
        c.push(self.body(block));
        Ok(())
      }
    }
  }

  fn contract(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    let is_out = self.at(Id::Out);
    self.tok(&mut c);
    if self.at(Id::LParen) {
      if is_out {
        // `out (r; r > 0)`, `out (; cond)` or `out (r) { ... }`
        let mut p = self.new_children();
        self.tok(&mut p);
        if self.is_ident(0) {
          self.tok(&mut p);
        }
        if self.at(Id::Semicolon) {
          self.tok(&mut p);
          let e = self.assign_expr()?;
          p.push(Elem::Node(e));
          while self.at(Id::Comma) {
            self.bump(&mut p, Role::CommaBreak);
            if self.at(Id::RParen) {
              break;
            }
            let e = self.assign_expr()?;
            p.push(Elem::Node(e));
          }
          self.expect(&mut p, Id::RParen)?;
          c.push(Elem::Node(self.node(Kind::Generic, p)));
          return Ok(self.node(Kind::Contract, c));
        }
        self.expect(&mut p, Id::RParen)?;
        c.push(Elem::Node(self.node(Kind::Generic, p)));
      } else {
        c.push(Elem::Node(self.paren_args(false)?));
        return Ok(self.node(Kind::Contract, c));
      }
    }
    let block = self.block()?;
    c.push(self.body(block));
    Ok(self.node(Kind::Contract, c))
  }

  fn constraint(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::If)?;
    self.expect(&mut c, Id::LParen)?;
    let e = self.expr()?;
    c.push(Elem::Node(e));
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::Constraint, c))
  }

  fn import_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.expect(c, Id::Import)?;
    loop {
      if self.is_ident(0) && self.id(1) == Id::Assign {
        self.tok(c);
        self.bump(c, Role::Binary);
      }
      self.qualified_name(c)?;
      if self.at(Id::Comma) {
        self.bump(c, Role::CommaBreak);
      } else {
        break;
      }
    }
    if self.at(Id::Colon) {
      self.bump(c, Role::ColonSpaced);
      loop {
        self.expect_ident(c)?;
        if self.at(Id::Assign) {
          self.bump(c, Role::Binary);
          self.expect_ident(c)?;
        }
        if self.at(Id::Comma) {
          self.bump(c, Role::CommaBreak);
        } else {
          break;
        }
      }
    }
    self.expect(c, Id::Semicolon)
  }

  fn qualified_name(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.expect_ident(c)?;
    while self.at(Id::Dot) {
      self.tok(c);
      self.expect_ident(c)?;
    }
    Ok(())
  }

  fn alias_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.expect(c, Id::Alias)?;
    if self.at(Id::This) && self.id(1) == Id::Assign {
      self.tok(c);
      self.bump(c, Role::Binary);
      self.expect_ident(c)?;
      return self.expect(c, Id::Semicolon);
    }
    if self.is_ident(0) && self.id(1) == Id::This {
      self.tok(c);
      self.tok(c);
      return self.expect(c, Id::Semicolon);
    }
    if self.is_ident(0) && matches!(self.id(1), Id::Assign | Id::LParen) {
      loop {
        self.expect_ident(c)?;
        if self.at(Id::LParen) {
          c.push(Elem::Node(self.template_params()?));
        }
        self.expect_role(c, Id::Assign, Role::Binary)?;
        let save = self.pos;
        let mut target = self.new_children();
        self.attributes(&mut target)?;
        match self.speculate(Self::type_) {
          Ok(ty) if matches!(self.id(0), Id::Comma | Id::Semicolon) => {
            target.push(Elem::Node(ty));
            c.push(Elem::Node(self.node(Kind::Generic, target)));
          }
          Ok(ty)
            if self.at(Id::LParen)
              && self.speculate(|p| p.function_type_rest(&mut target)).is_ok()
              && matches!(self.id(0), Id::Comma | Id::Semicolon) =>
          {
            target.insert(target.len() - 1, Elem::Node(ty));
            c.push(Elem::Node(self.node(Kind::Generic, target)));
          }
          _ => {
            self.pos = save;
            let e = self.assign_expr()?;
            c.push(Elem::Node(e));
          }
        }
        if self.at(Id::Comma) {
          self.bump(c, Role::CommaBreak);
        } else {
          break;
        }
      }
      return self.expect(c, Id::Semicolon);
    }
    // the old syntax (ex. `alias int Foo;`)
    self.attributes(c)?;
    let ty = self.type_()?;
    c.push(Elem::Node(ty));
    if self.at(Id::LParen) {
      // a function type (ex. `alias void Fn(int);`)
      self.expect_ident(c)?;
    }
    loop {
      self.expect_ident(c)?;
      if self.at(Id::LParen) {
        c.push(Elem::Node(self.param_list()?));
        self.function_attributes(c)?;
      }
      if self.at(Id::Comma) {
        self.bump(c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(c, Id::Semicolon)
  }

  fn aggregate_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.tok(c);
    if self.is_ident(0) {
      self.tok(c);
    }
    if self.at(Id::LParen) {
      c.push(Elem::Node(self.template_params()?));
    }
    loop {
      if self.at(Id::If) {
        c.push(Elem::Node(self.constraint()?));
      } else if self.at(Id::Colon) {
        self.bump(c, Role::ColonSpaced);
        self.base_list(c)?;
      } else {
        break;
      }
    }
    if self.at(Id::Semicolon) {
      return self.expect(c, Id::Semicolon);
    }
    let block = self.decl_block()?;
    c.push(self.body(block));
    Ok(())
  }

  fn base_list(&mut self, c: &mut Children<'b>) -> PResult<()> {
    loop {
      let ty = self.type_()?;
      c.push(Elem::Node(ty));
      if self.at(Id::Comma) {
        self.bump(c, Role::CommaBreak);
      } else {
        return Ok(());
      }
    }
  }

  fn enum_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.expect(c, Id::Enum)?;
    while matches!(
      self.id(0),
      Id::Auto | Id::Static | Id::Private | Id::Public | Id::Package
    ) {
      self.tok(c);
    }
    if self.at(Id::LBrace) {
      return self.enum_body(c);
    }
    if self.at(Id::Colon) {
      self.bump(c, Role::ColonSpaced);
      let ty = self.type_()?;
      c.push(Elem::Node(ty));
      return self.enum_body(c);
    }
    if self.is_ident(0) {
      match self.id(1) {
        Id::Assign => return self.declarators(c),
        Id::LParen => {
          self.tok(c);
          c.push(Elem::Node(self.template_params()?));
          self.expect_role(c, Id::Assign, Role::Binary)?;
          let init = self.initializer()?;
          c.push(Elem::Node(init));
          return self.expect(c, Id::Semicolon);
        }
        Id::Colon | Id::LBrace | Id::Semicolon => {
          self.tok(c);
          if self.at(Id::Colon) {
            self.bump(c, Role::ColonSpaced);
            let ty = self.type_()?;
            c.push(Elem::Node(ty));
          }
          if self.at(Id::Semicolon) {
            return self.expect(c, Id::Semicolon);
          }
          return self.enum_body(c);
        }
        _ => {}
      }
    }
    // a manifest constant with a type (ex. `enum int x = 1;` or `enum bool isFoo(T) = ...;`)
    let ty = self.type_()?;
    c.push(Elem::Node(ty));
    if self.is_ident(0) && self.id(1) == Id::LParen {
      self.tok(c);
      c.push(Elem::Node(self.template_params()?));
      self.expect_role(c, Id::Assign, Role::Binary)?;
      let init = self.initializer()?;
      c.push(Elem::Node(init));
      return self.expect(c, Id::Semicolon);
    }
    self.declarators(c)
  }

  fn enum_body(&mut self, c: &mut Children<'b>) -> PResult<()> {
    let mut b = self.new_children();
    self.expect(&mut b, Id::LBrace)?;
    while !self.at(Id::RBrace) {
      let mut m = self.new_children();
      self.attributes(&mut m)?;
      if !(self.is_ident(0) && matches!(self.id(1), Id::Assign | Id::Comma | Id::RBrace)) {
        let ty = self.type_()?;
        m.push(Elem::Node(ty));
      }
      self.expect_ident(&mut m)?;
      if self.at(Id::Assign) {
        self.bump(&mut m, Role::Binary);
        let e = self.assign_expr()?;
        m.push(Elem::Node(e));
      }
      b.push(Elem::Node(self.node(Kind::EnumMember, m)));
      if self.at(Id::Comma) {
        self.tok(&mut b);
      } else {
        break;
      }
    }
    self.expect(&mut b, Id::RBrace)?;
    let enum_body = self.node(Kind::EnumBody, b);
    c.push(self.body(enum_body));
    Ok(())
  }

  fn mixin_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.expect(c, Id::Mixin)?;
    if self.at(Id::Template) {
      self.tok(c);
      self.expect_ident(c)?;
      c.push(Elem::Node(self.template_params()?));
      if self.at(Id::If) {
        c.push(Elem::Node(self.constraint()?));
      }
      let block = self.decl_block()?;
      c.push(self.body(block));
      return Ok(());
    }
    if self.at(Id::LParen) {
      c.push(Elem::Node(self.paren_args(false)?));
      if self.is_ident(0) {
        // the mixin is the type of a declaration
        if self.id(1) == Id::LParen {
          self.tok(c);
          return self.function_rest(c);
        }
        return self.declarators(c);
      }
      return self.expect(c, Id::Semicolon);
    }
    let ty = self.type_()?;
    c.push(Elem::Node(ty));
    if self.is_ident(0) {
      self.tok(c);
    }
    self.expect(c, Id::Semicolon)
  }

  fn invariant_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.expect(c, Id::Invariant)?;
    if self.at(Id::LParen) {
      if self.id(1) == Id::RParen {
        self.tok(c);
        self.tok(c);
      } else {
        c.push(Elem::Node(self.paren_args(false)?));
        return self.expect(c, Id::Semicolon);
      }
    }
    let block = self.block()?;
    c.push(self.body(block));
    Ok(())
  }

  /// Parses `version` and `debug` declarations and statements.
  fn conditional_rest(&mut self, c: &mut Children<'b>, is_statement: bool) -> PResult<()> {
    self.tok(c);
    if self.at(Id::Assign) {
      self.bump(c, Role::Binary);
      if self.eof() {
        return Err(());
      }
      self.tok(c);
      return self.expect(c, Id::Semicolon);
    }
    if self.at(Id::LParen) {
      self.tok(c);
      if self.eof() || self.at(Id::RParen) {
        return Err(());
      }
      self.tok(c);
      self.expect(c, Id::RParen)?;
    }
    self.conditional_bodies(c, is_statement)
  }

  fn static_rest(&mut self, c: &mut Children<'b>, is_statement: bool) -> PResult<()> {
    self.expect(c, Id::Static)?;
    match self.id(0) {
      Id::If => {
        self.tok(c);
        self.expect(c, Id::LParen)?;
        let e = self.assign_expr()?;
        c.push(Elem::Node(e));
        self.expect(c, Id::RParen)?;
        self.conditional_bodies(c, is_statement)
      }
      Id::Assert => {
        self.tok(c);
        c.push(Elem::Node(self.paren_args(true)?));
        self.expect(c, Id::Semicolon)
      }
      Id::Foreach | Id::ForeachReverse => {
        self.tok(c);
        c.push(Elem::Node(self.foreach_header()?));
        if is_statement {
          let b = self.body_stmt()?;
          c.push(Elem::Node(b));
          Ok(())
        } else {
          self.conditional_body(c, false)
        }
      }
      _ => Err(()),
    }
  }

  fn conditional_bodies(&mut self, c: &mut Children<'b>, is_statement: bool) -> PResult<()> {
    self.conditional_body(c, is_statement)?;
    if self.at(Id::Else) {
      self.bump(c, Role::BodyContinuation);
      self.conditional_body(c, is_statement)?;
    }
    Ok(())
  }

  fn conditional_body(&mut self, c: &mut Children<'b>, is_statement: bool) -> PResult<()> {
    if is_statement {
      let b = self.body_stmt()?;
      c.push(Elem::Node(b));
      return Ok(());
    }
    if self.at(Id::Colon) {
      self.bump(c, Role::ColonTight);
    } else if self.at(Id::LBrace) {
      let block = self.decl_block()?;
      c.push(self.body(block));
    } else {
      let d = self.declaration()?;
      let d = self.children_with(Elem::Node(d));
      c.push(Elem::Node(self.node(Kind::DeclBody, d)));
    }
    Ok(())
  }

  fn decl_block(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LBrace)?;
    while !self.at(Id::RBrace) {
      if self.eof() {
        return Err(());
      }
      c.push(Elem::Node(self.decl_or_island()));
    }
    self.expect(&mut c, Id::RBrace)?;
    Ok(self.node(Kind::DeclBlock, c))
  }

  fn template_params(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    while !self.at(Id::RParen) {
      let p = self.template_param()?;
      c.push(Elem::Node(p));
      if self.at(Id::Comma) {
        self.bump(&mut c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::TemplateParams, c))
  }

  fn template_param(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    if self.at(Id::Alias) || self.at(Id::This) {
      self.tok(&mut c);
      if !self.is_ident(0) || matches!(self.id(1), Id::Dot | Id::Bang | Id::LBracket | Id::Star) || self.is_ident(1) {
        let ty = self.type_()?;
        c.push(Elem::Node(ty));
      }
      self.expect_ident(&mut c)?;
    } else if self.is_ident(0) && self.id(1) == Id::Ellipsis {
      self.tok(&mut c);
      self.tok(&mut c);
      return Ok(self.node(Kind::Generic, c));
    } else if self.is_ident(0) && matches!(self.id(1), Id::Comma | Id::RParen | Id::Colon | Id::Assign) {
      self.tok(&mut c);
    } else {
      let ty = self.type_()?;
      c.push(Elem::Node(ty));
      self.expect_ident(&mut c)?;
    }
    if self.at(Id::Colon) {
      self.bump(&mut c, Role::ColonSpaced);
      let spec = self.type_or_expr()?;
      c.push(Elem::Node(spec));
    }
    if self.at(Id::Assign) {
      self.bump(&mut c, Role::Binary);
      let default = self.type_or_expr()?;
      c.push(Elem::Node(default));
    }
    Ok(self.node(Kind::Generic, c))
  }

  fn param_list(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    while !self.at(Id::RParen) {
      let p = self.param()?;
      c.push(Elem::Node(p));
      if self.at(Id::Comma) {
        self.bump(&mut c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::ParenList, c))
  }

  fn param(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    loop {
      match self.id(0) {
        Id::In | Id::Out | Id::Ref | Id::Lazy | Id::Scope | Id::Return | Id::Final | Id::Auto | Id::DunderGshared => {
          self.tok(&mut c)
        }
        Id::Const | Id::Immutable | Id::Shared | Id::Inout if self.id(1) != Id::LParen => self.tok(&mut c),
        Id::At => self.at_attribute(&mut c)?,
        _ => break,
      }
    }
    if self.at(Id::Ellipsis) {
      self.tok(&mut c);
      return Ok(self.node(Kind::Generic, c));
    }
    if self.is_ident(0) && matches!(self.id(1), Id::Comma | Id::RParen | Id::Assign | Id::Ellipsis) {
      self.tok(&mut c);
    } else {
      let ty = self.type_()?;
      c.push(Elem::Node(ty));
      if self.is_ident(0) {
        self.tok(&mut c);
      }
    }
    if self.at(Id::Assign) {
      self.bump(&mut c, Role::Binary);
      let e = self.type_or_expr()?;
      c.push(Elem::Node(e));
    }
    if self.at(Id::Ellipsis) {
      self.tok(&mut c);
    }
    Ok(self.node(Kind::Generic, c))
  }

  // ---- statements ----

  fn stmt_or_island(&mut self) -> Node<'b> {
    self.forget_memos();
    let save = self.pos;
    match self.statement() {
      Ok(n) => n,
      Err(()) => {
        self.pos = save;
        self.island()
      }
    }
  }

  fn statement(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.statement_inner();
    self.depth -= 1;
    result
  }

  fn statement_inner(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    match self.id(0) {
      Id::LBrace => return self.block(),
      Id::Semicolon => self.tok(&mut c),
      Id::If => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        let cond = self.if_condition()?;
        c.push(Elem::Node(cond));
        self.expect(&mut c, Id::RParen)?;
        c.push(Elem::Node(self.body_stmt()?));
        if self.at(Id::Else) {
          self.bump(&mut c, Role::BodyContinuation);
          c.push(Elem::Node(self.body_stmt()?));
        }
      }
      Id::While => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        let cond = self.if_condition()?;
        c.push(Elem::Node(cond));
        self.expect(&mut c, Id::RParen)?;
        c.push(Elem::Node(self.body_stmt()?));
      }
      Id::Do => {
        self.tok(&mut c);
        c.push(Elem::Node(self.body_stmt()?));
        self.expect_role(&mut c, Id::While, Role::BodyContinuation)?;
        self.expect(&mut c, Id::LParen)?;
        let e = self.expr()?;
        c.push(Elem::Node(e));
        self.expect(&mut c, Id::RParen)?;
        self.expect(&mut c, Id::Semicolon)?;
      }
      Id::For => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        if self.at(Id::Semicolon) {
          self.tok(&mut c);
        } else if self.at(Id::LBrace) {
          c.push(Elem::Node(self.block()?));
        } else {
          let save = self.pos;
          match self.speculate(Self::declaration) {
            Ok(d) => c.push(Elem::Node(d)),
            Err(()) => {
              self.pos = save;
              let e = self.expr()?;
              c.push(Elem::Node(e));
              self.expect(&mut c, Id::Semicolon)?;
            }
          }
        }
        if !self.at(Id::Semicolon) {
          let e = self.expr()?;
          c.push(Elem::Node(e));
        }
        self.expect(&mut c, Id::Semicolon)?;
        if !self.at(Id::RParen) {
          let e = self.expr()?;
          c.push(Elem::Node(e));
        }
        self.expect(&mut c, Id::RParen)?;
        c.push(Elem::Node(self.body_stmt()?));
      }
      Id::Foreach | Id::ForeachReverse => {
        self.tok(&mut c);
        c.push(Elem::Node(self.foreach_header()?));
        c.push(Elem::Node(self.body_stmt()?));
      }
      Id::Final if self.id(1) == Id::Switch => {
        self.tok(&mut c);
        self.switch_rest(&mut c)?;
      }
      Id::Switch => self.switch_rest(&mut c)?,
      Id::Case => return self.case_stmt(),
      Id::Default if self.id(1) == Id::Colon => return self.case_stmt(),
      Id::Break | Id::Continue => {
        self.tok(&mut c);
        if self.is_ident(0) {
          self.tok(&mut c);
        }
        self.expect(&mut c, Id::Semicolon)?;
      }
      Id::Return => {
        self.tok(&mut c);
        if !self.at(Id::Semicolon) {
          let e = self.expr()?;
          c.push(Elem::Node(e));
        }
        self.expect(&mut c, Id::Semicolon)?;
      }
      Id::Goto => {
        self.tok(&mut c);
        if self.at(Id::Default) {
          self.tok(&mut c);
        } else if self.at(Id::Case) {
          self.tok(&mut c);
          if !self.at(Id::Semicolon) {
            let e = self.expr()?;
            c.push(Elem::Node(e));
          }
        } else {
          self.expect_ident(&mut c)?;
        }
        self.expect(&mut c, Id::Semicolon)?;
      }
      Id::With => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        let e = self.if_condition()?;
        c.push(Elem::Node(e));
        self.expect(&mut c, Id::RParen)?;
        c.push(Elem::Node(self.body_stmt()?));
      }
      Id::Synchronized if !matches!(self.id(1), Id::Class | Id::Interface | Id::Struct | Id::Void) => {
        self.tok(&mut c);
        if self.at(Id::LParen) {
          self.tok(&mut c);
          let e = self.expr()?;
          c.push(Elem::Node(e));
          self.expect(&mut c, Id::RParen)?;
        }
        c.push(Elem::Node(self.body_stmt()?));
      }
      Id::Try => {
        self.tok(&mut c);
        c.push(Elem::Node(self.body_stmt()?));
        while self.at(Id::Catch) {
          self.bump(&mut c, Role::BodyContinuation);
          if self.at(Id::LParen) {
            self.tok(&mut c);
            let ty = self.type_()?;
            c.push(Elem::Node(ty));
            if self.is_ident(0) {
              self.tok(&mut c);
            }
            self.expect(&mut c, Id::RParen)?;
          }
          c.push(Elem::Node(self.body_stmt()?));
        }
        if self.at(Id::Finally) {
          self.bump(&mut c, Role::BodyContinuation);
          c.push(Elem::Node(self.body_stmt()?));
        }
      }
      Id::Throw => {
        self.tok(&mut c);
        let e = self.expr()?;
        c.push(Elem::Node(e));
        self.expect(&mut c, Id::Semicolon)?;
      }
      Id::Scope if self.id(1) == Id::LParen => {
        self.tok(&mut c);
        self.tok(&mut c);
        self.expect_ident(&mut c)?;
        self.expect(&mut c, Id::RParen)?;
        c.push(Elem::Node(self.body_stmt()?));
      }
      Id::Asm => return self.asm_stmt(),
      Id::Pragma => {
        self.tok(&mut c);
        c.push(Elem::Node(self.paren_args(true)?));
        if self.at(Id::Semicolon) {
          self.tok(&mut c);
        } else {
          c.push(Elem::Node(self.body_stmt()?));
        }
      }
      Id::Static if matches!(self.id(1), Id::If | Id::Assert | Id::Foreach | Id::ForeachReverse) => {
        self.static_rest(&mut c, true)?;
      }
      Id::Version | Id::Debug if self.id(1) != Id::Assign => self.conditional_rest(&mut c, true)?,
      _ if self.is_ident(0) && self.id(1) == Id::Colon => {
        self.tok(&mut c);
        self.bump(&mut c, Role::ColonTight);
        if !(self.at(Id::RBrace) || self.at(Id::Case) || (self.at(Id::Default) && self.id(1) == Id::Colon)) {
          let s = self.statement()?;
          c.push(Elem::Node(s));
        }
        return Ok(self.node(Kind::Label, c));
      }
      _ => {
        // a constructor can't be declared in a function, so `this(w * h);` is a call
        let save = self.pos;
        if !matches!(self.id(0), Id::This | Id::Super)
          && let Ok(d) = self.speculate(Self::declaration)
        {
          return Ok(d);
        }
        self.pos = save;
        let e = self.expr()?;
        c.push(Elem::Node(e));
        self.expect(&mut c, Id::Semicolon)?;
      }
    }
    Ok(self.node(Kind::Generic, c))
  }

  fn switch_rest(&mut self, c: &mut Children<'b>) -> PResult<()> {
    self.expect(c, Id::Switch)?;
    self.expect(c, Id::LParen)?;
    let e = self.if_condition()?;
    c.push(Elem::Node(e));
    self.expect(c, Id::RParen)?;
    c.push(Elem::Node(self.body_stmt()?));
    Ok(())
  }

  fn case_stmt(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    if self.at(Id::Default) {
      self.tok(&mut c);
    } else {
      self.expect(&mut c, Id::Case)?;
      loop {
        let e = self.assign_expr()?;
        c.push(Elem::Node(e));
        if self.at(Id::Comma) {
          self.bump(&mut c, Role::CommaBreak);
        } else {
          break;
        }
      }
    }
    self.expect_role(&mut c, Id::Colon, Role::ColonTight)?;
    if self.at(Id::DotDot) && self.id(1) == Id::Case {
      self.bump(&mut c, Role::Binary);
      self.tok(&mut c);
      let e = self.assign_expr()?;
      c.push(Elem::Node(e));
      self.expect_role(&mut c, Id::Colon, Role::ColonTight)?;
    }
    // an `else` can't start a statement, so it ends the statements of a case that's the body of an
    // `if`, `static if`, `version` or `debug` (ex. `static if (x) case 1: a(); else ...`)
    while !(self.eof()
      || self.at(Id::RBrace)
      || self.at(Id::Case)
      || (self.at(Id::Default) && self.id(1) == Id::Colon)
      || self.at(Id::Else))
    {
      c.push(Elem::Node(self.stmt_or_island()));
    }
    Ok(self.node(Kind::CaseStmt, c))
  }

  /// Parses an `asm` statement, which is kept as it is.
  fn asm_stmt(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::Asm)?;
    while !self.at(Id::LBrace) {
      if self.eof() {
        return Err(());
      }
      self.tok(&mut c);
    }
    let mut depth = 0;
    loop {
      if self.eof() {
        return Err(());
      }
      let id = self.id(0);
      self.tok(&mut c);
      match id {
        Id::LBrace => depth += 1,
        Id::RBrace => {
          depth -= 1;
          if depth == 0 {
            break;
          }
        }
        _ => {}
      }
    }
    Ok(self.node(Kind::Verbatim, c))
  }

  fn foreach_header(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    loop {
      let mut v = self.new_children();
      while matches!(
        self.id(0),
        Id::Ref | Id::Alias | Id::Enum | Id::Scope | Id::Auto | Id::Const | Id::Immutable | Id::Inout | Id::Shared
      ) && self.id(1) != Id::LParen
      {
        self.tok(&mut v);
      }
      if !(self.is_ident(0) && matches!(self.id(1), Id::Comma | Id::Semicolon)) {
        let ty = self.type_()?;
        v.push(Elem::Node(ty));
      }
      self.expect_ident(&mut v)?;
      c.push(Elem::Node(self.node(Kind::Generic, v)));
      if self.at(Id::Comma) {
        self.bump(&mut c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(&mut c, Id::Semicolon)?;
    let e = self.expr()?;
    c.push(Elem::Node(e));
    if self.at(Id::DotDot) {
      self.bump(&mut c, Role::Binary);
      let e = self.expr()?;
      c.push(Elem::Node(e));
    }
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::Generic, c))
  }

  /// Parses the condition of an `if` or `while`, which may declare a variable.
  fn if_condition(&mut self) -> PResult<Node<'b>> {
    let save = self.pos;
    let mut c = self.new_children();
    let mut had_storage = false;
    while matches!(
      self.id(0),
      Id::Auto | Id::Ref | Id::Scope | Id::Const | Id::Immutable | Id::Shared | Id::Inout
    ) && self.id(1) != Id::LParen
    {
      self.tok(&mut c);
      had_storage = true;
    }
    if had_storage && self.is_ident(0) && self.id(1) == Id::Assign {
      self.tok(&mut c);
      self.bump(&mut c, Role::Binary);
      let e = self.expr()?;
      c.push(Elem::Node(e));
      return Ok(self.node(Kind::Generic, c));
    }
    if let Ok(ty) = self.speculate(Self::type_)
      && self.is_ident(0)
      && self.id(1) == Id::Assign
    {
      c.push(Elem::Node(ty));
      self.tok(&mut c);
      self.bump(&mut c, Role::Binary);
      let e = self.expr()?;
      c.push(Elem::Node(e));
      return Ok(self.node(Kind::Generic, c));
    }
    self.pos = save;
    self.expr()
  }

  fn body_stmt(&mut self) -> PResult<Node<'b>> {
    let s = self.statement()?;
    let c = self.children_with(Elem::Node(s));
    Ok(self.node(Kind::Body, c))
  }

  fn block(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LBrace)?;
    while !self.at(Id::RBrace) {
      if self.eof() {
        return Err(());
      }
      c.push(Elem::Node(self.stmt_or_island()));
    }
    self.expect(&mut c, Id::RBrace)?;
    Ok(self.node(Kind::Block, c))
  }

  /// Collects the tokens of a declaration or statement that couldn't be parsed.
  fn island(&mut self) -> Node<'b> {
    let mut c = self.new_children();
    let mut depth = 0usize;
    while !self.eof() {
      let id = self.id(0);
      if depth == 0 && id == Id::RBrace {
        if c.is_empty() {
          self.tok(&mut c);
        }
        break;
      }
      self.tok(&mut c);
      match id {
        Id::LParen | Id::LBracket | Id::LBrace => depth += 1,
        Id::RParen | Id::RBracket => depth = depth.saturating_sub(1),
        Id::RBrace => {
          depth = depth.saturating_sub(1);
          if depth == 0
            && !matches!(
              self.id(0),
              Id::Else
                | Id::Catch
                | Id::Finally
                | Id::While
                | Id::Semicolon
                | Id::Comma
                | Id::Dot
                | Id::LParen
                | Id::RParen
            )
          {
            break;
          }
        }
        Id::Semicolon if depth == 0 => break,
        _ => {}
      }
    }
    self.node(Kind::Verbatim, c)
  }

  // ---- types ----

  fn type_(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.type_inner();
    self.depth -= 1;
    result
  }

  fn type_inner(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    while matches!(
      self.id(0),
      Id::Const | Id::Immutable | Id::Shared | Id::Inout | Id::Scope
    ) && self.id(1) != Id::LParen
    {
      self.tok(&mut c);
    }
    match self.id(0) {
      t if t.is_basic_type() => self.tok(&mut c),
      Id::Auto if self.id(1) == Id::LBracket => self.tok(&mut c),
      Id::Const | Id::Immutable | Id::Shared | Id::Inout | Id::Scope => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        let ty = self.type_()?;
        c.push(Elem::Node(ty));
        self.expect(&mut c, Id::RParen)?;
      }
      Id::Typeof => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        if self.at(Id::Return) {
          self.tok(&mut c);
        } else {
          let e = self.expr()?;
          c.push(Elem::Node(e));
        }
        self.expect(&mut c, Id::RParen)?;
      }
      Id::DunderTraits | Id::Mixin => {
        self.tok(&mut c);
        c.push(Elem::Node(self.paren_args(true)?));
      }
      Id::DunderVector => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        let ty = self.type_()?;
        c.push(Elem::Node(ty));
        self.expect(&mut c, Id::RParen)?;
      }
      Id::Dot => {
        self.bump(&mut c, Role::ModuleDot);
        self.expect_ident(&mut c)?;
        self.template_args(&mut c)?;
      }
      Id::This | Id::Super => self.tok(&mut c),
      _ if self.is_ident(0) => {
        self.tok(&mut c);
        self.template_args(&mut c)?;
      }
      _ => return Err(()),
    }
    while self.at(Id::Dot) && self.is_ident(1) {
      self.tok(&mut c);
      self.tok(&mut c);
      self.template_args(&mut c)?;
    }
    loop {
      match self.id(0) {
        Id::Star => self.bump(&mut c, Role::TypeSuffix),
        Id::LBracket => {
          self.bump(&mut c, Role::TypeSuffix);
          if !self.at(Id::RBracket) {
            let save = self.pos;
            let mut inner = self.new_children();
            // `T[U*[]]` parses as a multiplication too, so a type is tried first when it could be one
            let is_type = self.has_star_before_bracket(save, self.skip_brackets(save - 1).unwrap_or(save))
              && self.speculate(Self::type_).is_ok()
              && self.at(Id::RBracket);
            if is_type {
              self.pos = save;
              let ty = self.type_()?;
              c.push(Elem::Node(ty));
              self.expect(&mut c, Id::RBracket)?;
              continue;
            }
            self.pos = save;
            let ok = match self.speculate(Self::assign_expr) {
              Ok(e) => {
                inner.push(Elem::Node(e));
                if self.at(Id::DotDot) {
                  self.bump(&mut inner, Role::Binary);
                  let e = self.assign_expr()?;
                  inner.push(Elem::Node(e));
                }
                self.at(Id::RBracket)
              }
              Err(()) => false,
            };
            if ok {
              c.extend(inner);
            } else {
              self.pos = save;
              let ty = self.type_()?;
              c.push(Elem::Node(ty));
            }
          }
          self.expect(&mut c, Id::RBracket)?;
        }
        Id::Function | Id::Delegate => {
          self.tok(&mut c);
          c.push(Elem::Node(self.param_list()?));
          self.function_attributes(&mut c)?;
        }
        _ => break,
      }
    }
    Ok(self.node(Kind::Generic, c))
  }

  /// Parses the template arguments of a template instance, if there are any.
  fn template_args(&mut self, c: &mut Children<'b>) -> PResult<()> {
    if !self.at(Id::Bang) || matches!(self.id(1), Id::Is | Id::In | Id::Assign | Id::End) {
      return Ok(());
    }
    self.bump(c, Role::TemplateBang);
    if self.at(Id::LParen) {
      let mut a = self.new_children();
      self.tok(&mut a);
      while !self.at(Id::RParen) {
        let arg = self.type_or_expr()?;
        a.push(Elem::Node(arg));
        if self.at(Id::Comma) {
          self.bump(&mut a, Role::CommaBreak);
        } else {
          break;
        }
      }
      self.expect(&mut a, Id::RParen)?;
      c.push(Elem::Node(self.node(Kind::ParenList, a)));
    } else {
      match self.kind(0) {
        Some(TokenKind::Word | TokenKind::Number | TokenKind::String | TokenKind::Char) => {
          self.bump(c, Role::TemplateArg)
        }
        _ => return Err(()),
      }
    }
    Ok(())
  }

  fn type_or_expr(&mut self) -> PResult<Node<'b>> {
    self.memoized(MemoKind::TypeOrExpr, Self::type_or_expr_inner)
  }

  fn type_or_expr_inner(&mut self) -> PResult<Node<'b>> {
    let save = self.pos;
    if let Ok(e) = self.speculate(Self::assign_expr)
      && matches!(
        self.id(0),
        Id::Comma | Id::RParen | Id::RBracket | Id::Semicolon | Id::Colon | Id::Equal
      )
    {
      if !self.has_star_before_bracket(save, self.pos) {
        return Ok(e);
      }
      // `T*[]` parses as a multiplication too, but it's a type
      let end = self.pos;
      self.pos = save;
      if let Ok(ty) = self.speculate(Self::type_)
        && self.pos == end
      {
        return Ok(ty);
      }
      // parse it again so the roles are the expression's
      self.pos = save;
      return self.assign_expr();
    }
    self.pos = save;
    self.type_()
  }

  /// Whether a `*` is followed by a `[` between the indexes, which is a pointer to an array type
  /// (ex. `T*[]`) that also parses as a multiplication.
  fn has_star_before_bracket(&self, start: usize, end: usize) -> bool {
    (start..end.saturating_sub(1)).any(|i| self.id_at(i) == Id::Star && self.id_at(i + 1) == Id::LBracket)
  }

  // ---- expressions ----

  fn expr(&mut self) -> PResult<Node<'b>> {
    let first = self.assign_expr()?;
    if !self.at(Id::Comma) {
      return Ok(first);
    }
    let mut c = self.children_with(Elem::Node(first));
    while self.at(Id::Comma) {
      self.bump(&mut c, Role::CommaBreak);
      let e = self.assign_expr()?;
      c.push(Elem::Node(e));
    }
    Ok(self.node(Kind::Generic, c))
  }

  fn assign_expr(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.assign_expr_inner();
    self.depth -= 1;
    result
  }

  fn assign_expr_inner(&mut self) -> PResult<Node<'b>> {
    let lhs = self.ternary()?;
    if self.id(0).is_assign_op() {
      let mut c = self.children_with(Elem::Node(lhs));
      self.bump(&mut c, Role::Binary);
      let rhs = self.assign_expr()?;
      c.push(Elem::Node(rhs));
      return Ok(self.node(Kind::Generic, c));
    }
    Ok(lhs)
  }

  fn ternary(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.ternary_inner();
    self.depth -= 1;
    result
  }

  fn ternary_inner(&mut self) -> PResult<Node<'b>> {
    let cond = self.binary(1)?;
    if !self.at(Id::Question) {
      return Ok(cond);
    }
    let mut c = self.children_with(Elem::Node(cond));
    self.bump(&mut c, Role::BinaryBreak);
    let e = self.expr()?;
    c.push(Elem::Node(e));
    self.expect_role(&mut c, Id::Colon, Role::BinaryBreak)?;
    let e = self.ternary()?;
    c.push(Elem::Node(e));
    Ok(self.node(Kind::Generic, c))
  }

  fn binary(&mut self, min_prec: u8) -> PResult<Node<'b>> {
    let mut left = self.unary()?;
    while let Some((prec, mut is_not)) = self.binary_operator()
      && prec >= min_prec
    {
      // the operands of operators of the same precedence are the children of one node rather than
      // nested, so a long chain (ex. a concatenation of thousands of strings) doesn't make a tree
      // so deep that generating it runs out of stack
      let mut c = self.children_with(Elem::Node(left));
      loop {
        if is_not {
          self.bump(&mut c, Role::NotBinary);
          self.bump(&mut c, Role::Binary);
        } else {
          // long conditions and concatenations break before these
          let role = if matches!(self.id(0), Id::PipePipe | Id::AmpAmp | Id::Tilde | Id::Plus | Id::Minus) {
            Role::BinaryBreak
          } else {
            Role::Binary
          };
          self.bump(&mut c, role);
        }
        let right = self.binary(prec + 1)?;
        c.push(Elem::Node(right));
        match self.binary_operator() {
          Some((next_prec, next_is_not)) if next_prec == prec => is_not = next_is_not,
          _ => break,
        }
      }
      left = self.node(Kind::Binary, c);
    }
    Ok(left)
  }

  /// The precedence of the binary operator at the current token, and whether it's `!is` or `!in`.
  fn binary_operator(&self) -> Option<(u8, bool)> {
    let operator = match self.id(0) {
      Id::PipePipe => (1, false),
      Id::AmpAmp => (2, false),
      Id::Pipe => (3, false),
      Id::Caret => (4, false),
      Id::Amp => (5, false),
      Id::Equal | Id::NotEqual | Id::Less | Id::LessEqual | Id::Greater | Id::GreaterEqual | Id::In | Id::Is => {
        (6, false)
      }
      Id::Bang if matches!(self.id(1), Id::Is | Id::In) => (6, true),
      Id::ShiftLeft | Id::ShiftRight | Id::UnsignedShiftRight => (7, false),
      Id::Plus | Id::Minus | Id::Tilde => (8, false),
      Id::Star | Id::Slash | Id::Percent => (9, false),
      _ => return None,
    };
    Some(operator)
  }

  fn unary(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.unary_inner();
    self.depth -= 1;
    result
  }

  fn unary_inner(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    match self.id(0) {
      Id::Amp | Id::PlusPlus | Id::MinusMinus | Id::Star | Id::Minus | Id::Plus | Id::Bang | Id::Tilde => {
        self.bump(&mut c, Role::Unary);
        let e = self.unary()?;
        c.push(Elem::Node(e));
      }
      Id::Cast => {
        self.tok(&mut c);
        self.expect(&mut c, Id::LParen)?;
        if !self.at(Id::RParen) {
          let mut i = 0;
          while matches!(
            self.id(i),
            Id::Const | Id::Immutable | Id::Shared | Id::Inout | Id::Scope
          ) {
            i += 1;
          }
          if i > 0 && self.id(i) == Id::RParen {
            for _ in 0..i {
              self.tok(&mut c);
            }
          } else {
            let ty = self.type_()?;
            c.push(Elem::Node(ty));
          }
        }
        self.expect_role(&mut c, Id::RParen, Role::CastClose)?;
        let e = self.unary()?;
        c.push(Elem::Node(e));
      }
      Id::Throw | Id::Rvalue if self.id(1) != Id::LParen || self.id(0) == Id::Throw => {
        self.tok(&mut c);
        let e = self.unary()?;
        c.push(Elem::Node(e));
      }
      Id::Delete => {
        self.tok(&mut c);
        let e = self.unary()?;
        c.push(Elem::Node(e));
      }
      _ => {
        let e = self.postfix()?;
        if !self.at(Id::Power) {
          return Ok(e);
        }
        c.push(Elem::Node(e));
        self.bump(&mut c, Role::Binary);
        let e = self.unary()?;
        c.push(Elem::Node(e));
      }
    }
    Ok(self.node(Kind::Generic, c))
  }

  fn postfix(&mut self) -> PResult<Node<'b>> {
    let primary = self.primary()?;
    // most expressions have no postfix, so this saves allocating the children for them
    if !matches!(
      self.id(0),
      Id::Dot | Id::PlusPlus | Id::MinusMinus | Id::LParen | Id::LBracket | Id::Bang
    ) {
      return Ok(primary);
    }
    let mut c = self.children_with(Elem::Node(primary));
    loop {
      match self.id(0) {
        Id::Dot => {
          self.tok(&mut c);
          if self.at(Id::New) {
            let e = self.new_expr()?;
            c.push(Elem::Node(e));
          } else {
            self.expect_word(&mut c)?;
            self.template_args(&mut c)?;
          }
        }
        Id::PlusPlus | Id::MinusMinus => self.bump(&mut c, Role::Postfix),
        Id::LParen => c.push(Elem::Node(self.arg_list()?)),
        Id::LBracket => {
          let mut a = self.new_children();
          self.tok(&mut a);
          while !self.at(Id::RBracket) {
            let e = self.assign_expr()?;
            a.push(Elem::Node(e));
            if self.at(Id::DotDot) {
              self.bump(&mut a, Role::Binary);
              let e = self.assign_expr()?;
              a.push(Elem::Node(e));
            }
            if self.at(Id::Comma) {
              self.bump(&mut a, Role::CommaBreak);
            } else {
              break;
            }
          }
          self.expect(&mut a, Id::RBracket)?;
          c.push(Elem::Node(self.node(Kind::Generic, a)));
        }
        // a `!` at the end of the file isn't a template instance, which would loop forever here
        Id::Bang if !matches!(self.id(1), Id::Is | Id::In | Id::Assign | Id::End) => self.template_args(&mut c)?,
        _ => break,
      }
    }
    if c.len() == 1
      && let Some(Elem::Node(n)) = c.pop()
    {
      return Ok(n);
    }
    Ok(self.node(Kind::Generic, c))
  }

  fn arg_list(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    while !self.at(Id::RParen) {
      if self.is_ident(0) && self.id(1) == Id::Colon {
        self.tok(&mut c);
        self.bump(&mut c, Role::ColonTight);
      }
      let e = self.assign_expr()?;
      c.push(Elem::Node(e));
      if self.at(Id::Comma) {
        self.bump(&mut c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::ParenList, c))
  }

  /// Parses arguments in parentheses, which are types or expressions when `allow_types` is set.
  fn paren_args(&mut self, allow_types: bool) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    while !self.at(Id::RParen) {
      let e = if allow_types {
        self.type_or_expr()?
      } else {
        self.assign_expr()?
      };
      c.push(Elem::Node(e));
      if self.at(Id::Comma) {
        self.bump(&mut c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::ParenList, c))
  }

  fn primary(&mut self) -> PResult<Node<'b>> {
    self.enter()?;
    let result = self.primary_inner();
    self.depth -= 1;
    result
  }

  fn primary_inner(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    match self.kind(0) {
      None => return Err(()),
      Some(TokenKind::Number | TokenKind::Char) => self.tok(&mut c),
      Some(TokenKind::String) => {
        while self.kind(0) == Some(TokenKind::String) {
          self.tok(&mut c);
        }
      }
      _ => match self.id(0) {
        Id::This
        | Id::Super
        | Id::Null
        | Id::True
        | Id::False
        | Id::Dollar
        | Id::DunderFile
        | Id::DunderFileFullPath
        | Id::DunderModule
        | Id::DunderLine
        | Id::DunderFunction
        | Id::DunderPrettyFunction => self.tok(&mut c),
        Id::Dot => {
          self.bump(&mut c, Role::ModuleDot);
          self.expect_ident(&mut c)?;
          self.template_args(&mut c)?;
        }
        t if t.is_basic_type() => self.tok(&mut c),
        Id::Const | Id::Immutable | Id::Shared | Id::Inout if self.id(1) == Id::LParen => return self.type_(),
        Id::Const | Id::Immutable | Id::Shared | Id::Inout | Id::Scope => {
          // a qualified construction (ex. `immutable S(1)`)
          self.tok(&mut c);
          let e = self.primary()?;
          c.push(Elem::Node(e));
        }
        Id::Typeof => {
          self.tok(&mut c);
          self.expect(&mut c, Id::LParen)?;
          if self.at(Id::Return) {
            self.tok(&mut c);
          } else {
            let e = self.expr()?;
            c.push(Elem::Node(e));
          }
          self.expect(&mut c, Id::RParen)?;
        }
        Id::DunderVector => return self.type_(),
        Id::Typeid | Id::Assert | Id::Mixin | Id::Import | Id::DunderTraits => {
          self.tok(&mut c);
          c.push(Elem::Node(self.paren_args(true)?));
        }
        Id::Is => return self.is_expr(),
        Id::LParen => return self.paren_or_lambda(),
        Id::LBracket => return self.array_literal(false),
        Id::LBrace => {
          let block = self.memoized(MemoKind::FnLiteralBlock, Self::block)?;
          c.push(Elem::Node(block));
          return Ok(self.node(Kind::FnLiteral, c));
        }
        Id::Function | Id::Delegate => return self.keyword_fn_literal(),
        Id::Ref | Id::Auto if matches!(self.id(1), Id::LParen | Id::Ref) => {
          while matches!(self.id(0), Id::Ref | Id::Auto) {
            self.tok(&mut c);
          }
          let lambda = self.paren_or_lambda()?;
          c.push(Elem::Node(lambda));
        }
        Id::New => return self.new_expr(),
        Id::At => {
          // attributes of a lambda (ex. `@(3) x => x`)
          while self.at(Id::At) {
            self.at_attribute(&mut c)?;
          }
          let lambda = self.primary()?;
          c.push(Elem::Node(lambda));
        }
        _ if self.is_ident(0) => {
          if self.id(1) == Id::Arrow {
            self.tok(&mut c);
            self.bump(&mut c, Role::Binary);
            let e = self.assign_expr()?;
            c.push(Elem::Node(e));
            return Ok(self.node(Kind::FnLiteral, c));
          }
          self.tok(&mut c);
          self.template_args(&mut c)?;
        }
        _ => return Err(()),
      },
    }
    Ok(self.node(Kind::Generic, c))
  }

  fn paren_or_lambda(&mut self) -> PResult<Node<'b>> {
    if self.lambda_ahead() {
      let mut c = self.new_children();
      c.push(Elem::Node(self.param_list()?));
      self.function_attributes(&mut c)?;
      self.lambda_body(&mut c)?;
      return Ok(self.node(Kind::FnLiteral, c));
    }
    let save = self.pos;
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    if let Ok(e) = self.speculate(Self::expr)
      && self.at(Id::RParen)
    {
      // `(T*[])` parses as a multiplication too, but it's a type when it parses as one
      if self.has_star_before_bracket(save, self.pos) {
        let end = self.pos;
        self.pos = save + 1;
        if let Ok(ty) = self.speculate(Self::type_)
          && self.pos == end
        {
          c.push(Elem::Node(ty));
          self.tok(&mut c);
          return Ok(self.node(Kind::Generic, c));
        }
        // parse it again so the roles are the expression's
        self.pos = save + 1;
        let e = self.expr()?;
        c.push(Elem::Node(e));
        self.expect(&mut c, Id::RParen)?;
        return Ok(self.node(Kind::Group, c));
      }
      // an expression in parentheses is a group, so a long line breaks outside of it first
      c.push(Elem::Node(e));
      self.tok(&mut c);
      return Ok(self.node(Kind::Group, c));
    }
    // a type in parentheses (ex. `(int).sizeof`)
    self.pos = save;
    let mut c = self.new_children();
    self.expect(&mut c, Id::LParen)?;
    let ty = self.type_()?;
    c.push(Elem::Node(ty));
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::Generic, c))
  }

  fn lambda_body(&mut self, c: &mut Children<'b>) -> PResult<()> {
    if self.at(Id::In) || self.at(Id::Out) || self.at(Id::Do) || (self.at(Id::Body) && self.id(1) == Id::LBrace) {
      return self.function_body(c);
    }
    if self.at(Id::Arrow) {
      self.bump(c, Role::Binary);
      let e = self.assign_expr()?;
      c.push(Elem::Node(e));
      Ok(())
    } else if self.at(Id::LBrace) {
      let block = self.memoized(MemoKind::FnLiteralBlock, Self::block)?;
      c.push(Elem::Node(block));
      Ok(())
    } else {
      Err(())
    }
  }

  /// Whether the parentheses at the current position are the parameters of a lambda.
  fn lambda_ahead(&self) -> bool {
    let Some(mut i) = self.skip_parens(self.pos) else {
      return false;
    };
    loop {
      match self.id_at(i) {
        Id::Pure
        | Id::Nothrow
        | Id::Ref
        | Id::Return
        | Id::Scope
        | Id::Const
        | Id::Immutable
        | Id::Inout
        | Id::Shared => i += 1,
        Id::At => i += 2,
        Id::Arrow | Id::LBrace => return true,
        // contracts, which a block follows (`(x) in (y)` is an expression)
        Id::In | Id::Out if self.id_at(i + 1) == Id::LParen => match self.skip_parens(i + 1) {
          Some(next) if matches!(self.id_at(next), Id::LBrace | Id::In | Id::Out | Id::Do) => i = next,
          _ => return false,
        },
        Id::In | Id::Out | Id::Do => return self.id_at(i + 1) == Id::LBrace,
        _ => return false,
      }
    }
  }

  fn keyword_fn_literal(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.tok(&mut c);
    if self.at(Id::Ref) {
      self.tok(&mut c);
    }
    if !matches!(self.id(0), Id::LParen | Id::LBrace | Id::Arrow) {
      let ty = self.type_()?;
      c.push(Elem::Node(ty));
    }
    if self.at(Id::LParen) {
      c.push(Elem::Node(self.param_list()?));
    }
    self.function_attributes(&mut c)?;
    self.lambda_body(&mut c)?;
    Ok(self.node(Kind::FnLiteral, c))
  }

  fn array_literal(&mut self, is_initializer: bool) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::LBracket)?;
    while !self.at(Id::RBracket) {
      let e = if is_initializer {
        self.initializer()?
      } else {
        self.assign_expr()?
      };
      c.push(Elem::Node(e));
      if self.at(Id::Colon) {
        self.bump(&mut c, Role::ColonTight);
        let e = if is_initializer {
          self.initializer()?
        } else {
          self.assign_expr()?
        };
        c.push(Elem::Node(e));
      }
      if self.at(Id::Comma) {
        self.bump(&mut c, Role::CommaBreak);
      } else {
        break;
      }
    }
    self.expect(&mut c, Id::RBracket)?;
    Ok(self.node(Kind::ArrayLit, c))
  }

  fn new_expr(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::New)?;
    if self.at(Id::LParen) {
      c.push(Elem::Node(self.arg_list()?));
    }
    if self.at(Id::Class) {
      self.tok(&mut c);
      if self.at(Id::LParen) {
        c.push(Elem::Node(self.arg_list()?));
      }
      if !self.at(Id::LBrace) {
        self.base_list(&mut c)?;
      }
      let block = self.decl_block()?;
      c.push(self.body(block));
      return Ok(self.node(Kind::FnLiteral, c));
    }
    let ty = self.type_()?;
    c.push(Elem::Node(ty));
    if self.at(Id::LParen) {
      c.push(Elem::Node(self.arg_list()?));
    }
    Ok(self.node(Kind::Generic, c))
  }

  fn is_expr(&mut self) -> PResult<Node<'b>> {
    let mut c = self.new_children();
    self.expect(&mut c, Id::Is)?;
    self.expect(&mut c, Id::LParen)?;
    let save = self.pos;
    // the subject is a type, though some only parse as an expression (ex. `T.Types[0].Types`), and
    // it can't have a comparison in it
    let subject = match self.speculate(Self::type_) {
      Ok(ty) if matches!(self.id(0), Id::RParen | Id::Colon | Id::Equal | Id::Comma) || self.is_ident(0) => ty,
      _ => {
        self.pos = save;
        self.binary(7)?
      }
    };
    c.push(Elem::Node(subject));
    if self.is_ident(0) {
      self.tok(&mut c);
    }
    if self.at(Id::Colon) || self.at(Id::Equal) {
      let role = if self.at(Id::Colon) {
        Role::ColonSpaced
      } else {
        Role::Binary
      };
      self.bump(&mut c, role);
      if matches!(
        self.id(0),
        Id::Struct
          | Id::Union
          | Id::Class
          | Id::Interface
          | Id::Enum
          | Id::Function
          | Id::Delegate
          | Id::Super
          | Id::Const
          | Id::Immutable
          | Id::Inout
          | Id::Shared
          | Id::Return
          | Id::DunderParameters
          | Id::Module
          | Id::Package
          | Id::DunderVector
          | Id::Scope
      ) && matches!(self.id(1), Id::RParen | Id::Comma)
      {
        self.tok(&mut c);
      } else {
        let spec = self.type_or_expr()?;
        c.push(Elem::Node(spec));
      }
    }
    while self.at(Id::Comma) {
      self.bump(&mut c, Role::CommaBreak);
      let p = self.template_param()?;
      c.push(Elem::Node(p));
    }
    self.expect(&mut c, Id::RParen)?;
    Ok(self.node(Kind::Generic, c))
  }

  // ---- helpers ----

  fn enter(&mut self) -> PResult<()> {
    if self.gave_up {
      return Err(());
    }
    if self.depth >= MAX_DEPTH {
      self.depth_limit_hits += 1;
      self.gave_up = true;
      return Err(());
    }
    self.depth += 1;
    self.max_depth_reached = self.max_depth_reached.max(self.depth);
    Ok(())
  }

  /// Parses something that may be thrown away, after which the parser backtracks.
  fn speculate<T>(&mut self, parse: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
    self.speculation += 1;
    let result = parse(self);
    self.speculation -= 1;
    result
  }

  /// Parses a node, or reuses the memo of parsing it at the same position before. While
  /// speculating, a node that's parsed is memoized, along with the roles parsing it gave.
  ///
  /// The parser only depends on the position and the depth, so parsing the node again gives the
  /// same node and roles, as long as it doesn't go past `MAX_DEPTH` either time.
  fn memoized(&mut self, kind: MemoKind, parse: fn(&mut Self) -> PResult<Node<'b>>) -> PResult<Node<'b>> {
    if let Some(node) = self.use_memo(kind) {
      return Ok(node);
    }
    if self.speculation == 0 {
      return parse(self);
    }
    let (start, depth, roles_start) = (self.pos, self.depth, self.role_log.len());
    let (outer_max_depth, limit_hits) = (self.max_depth_reached, self.depth_limit_hits);
    self.max_depth_reached = depth;
    self.recording += 1;
    let result = parse(self);
    self.recording -= 1;
    if let Ok(node) = &result
      && self.depth_limit_hits == limit_hits
    {
      // only the last role of each token counts, and keeping only those keeps the roles of nodes
      // that were parsed again at each level of nesting from doubling at each level
      let mut tokens: Vec<usize> = self.role_log[roles_start..].iter().map(|(index, _)| *index).collect();
      tokens.sort_unstable();
      tokens.dedup();
      let roles: Vec<(usize, Role)> = tokens.into_iter().map(|index| (index, self.roles[index])).collect();
      self.role_log.truncate(roles_start);
      if self.recording > 0 {
        self.role_log.extend_from_slice(&roles);
      }
      let memo = Memo {
        node: *node,
        end: self.pos,
        roles,
        depth: self.max_depth_reached - depth,
      };
      self.memo.insert((start, kind), memo);
    }
    if self.recording == 0 {
      self.role_log.clear();
    }
    self.max_depth_reached = self.max_depth_reached.max(outer_max_depth);
    result
  }

  fn use_memo(&mut self, kind: MemoKind) -> Option<Node<'b>> {
    if self.memo.is_empty() {
      return None;
    }
    let memo = self.memo.get(&(self.pos, kind))?;
    if self.depth + memo.depth > MAX_DEPTH {
      return None;
    }
    for &(index, role) in &memo.roles {
      self.roles[index] = role;
    }
    if self.recording > 0 {
      self.role_log.extend_from_slice(&memo.roles);
    }
    self.max_depth_reached = self.max_depth_reached.max(self.depth + memo.depth);
    self.pos = memo.end;
    Some(memo.node)
  }

  /// Drops the memos when nothing is being speculated, since the parser doesn't backtrack to
  /// before the current position then.
  fn forget_memos(&mut self) {
    if self.speculation == 0 && !self.memo.is_empty() {
      self.memo.clear();
    }
  }

  fn eof(&self) -> bool {
    self.pos >= self.sig.len()
  }

  fn id(&self, offset: usize) -> Id {
    self.id_at(self.pos + offset)
  }

  fn id_at(&self, index: usize) -> Id {
    self.ids.get(index).copied().unwrap_or(Id::End)
  }

  fn kind(&self, offset: usize) -> Option<TokenKind> {
    self.sig.get(self.pos + offset).map(|i| self.toks[*i].kind)
  }

  fn at(&self, id: Id) -> bool {
    self.id(0) == id
  }

  fn is_ident(&self, offset: usize) -> bool {
    self.id(offset).is_ident()
  }

  /// Gets the index after the parentheses that start at `index`.
  fn skip_parens(&self, index: usize) -> Option<usize> {
    if self.id_at(index) != Id::LParen {
      return None;
    }
    let mut depth = 0;
    let mut i = index;
    while i < self.sig.len() {
      match self.id_at(i) {
        Id::LParen => depth += 1,
        Id::RParen => {
          depth -= 1;
          if depth == 0 {
            return Some(i + 1);
          }
        }
        _ => {}
      }
      i += 1;
    }
    None
  }

  /// Gets the index of the `]` that closes the `[` at `index`.
  fn skip_brackets(&self, index: usize) -> Option<usize> {
    let mut depth = 0;
    for i in index..self.sig.len() {
      match self.id_at(i) {
        Id::LBracket => depth += 1,
        Id::RBracket => {
          depth -= 1;
          if depth == 0 {
            return Some(i);
          }
        }
        _ => {}
      }
    }
    None
  }

  fn paren_followed_by(&self, id: Id) -> bool {
    self.skip_parens(self.pos).is_some_and(|i| self.id_at(i) == id)
  }

  fn new_children(&mut self) -> Children<'b> {
    self.child_vecs.pop().unwrap_or_default()
  }

  fn children_with(&mut self, elem: Elem<'b>) -> Children<'b> {
    let mut children = self.new_children();
    children.push(elem);
    children
  }

  /// Makes a node, which moves its children into the arena and keeps their vector to collect the
  /// children of another node, rather than allocating one for every node.
  fn node(&mut self, kind: Kind, mut children: Children<'b>) -> Node<'b> {
    let node = Node {
      kind,
      children: self.arena.alloc_slice_copy(&children),
    };
    children.clear();
    self.child_vecs.push(children);
    node
  }

  fn body(&mut self, inner: Node<'b>) -> Elem<'b> {
    let children = self.children_with(Elem::Node(inner));
    Elem::Node(self.node(Kind::Body, children))
  }

  #[inline]
  fn bump(&mut self, c: &mut Children<'b>, role: Role) {
    let Some(&index) = self.sig.get(self.pos) else {
      // a parse that reads past the end of the file can't succeed, so it fails at the next `enter`
      // rather than panicking here
      self.gave_up = true;
      return;
    };
    self.roles[index] = role;
    if self.recording > 0 {
      self.log_role(index, role);
    }
    c.push(Elem::Tok(index));
    self.pos += 1;
  }

  #[cold]
  fn log_role(&mut self, index: usize, role: Role) {
    self.role_log.push((index, role));
  }

  fn tok(&mut self, c: &mut Children<'b>) {
    self.bump(c, Role::Plain);
  }

  #[inline]
  fn expect(&mut self, c: &mut Children<'b>, id: Id) -> PResult<()> {
    self.expect_role(c, id, Role::Plain)
  }

  #[inline]
  fn expect_role(&mut self, c: &mut Children<'b>, id: Id, role: Role) -> PResult<()> {
    if self.at(id) {
      self.bump(c, role);
      Ok(())
    } else {
      Err(())
    }
  }

  fn expect_ident(&mut self, c: &mut Children<'b>) -> PResult<()> {
    if self.is_ident(0) {
      self.tok(c);
      Ok(())
    } else {
      Err(())
    }
  }

  /// Expects an identifier or keyword (ex. after a `.`).
  fn expect_word(&mut self, c: &mut Children<'b>) -> PResult<()> {
    if self.kind(0) == Some(TokenKind::Word) {
      self.tok(c);
      Ok(())
    } else {
      Err(())
    }
  }
}
