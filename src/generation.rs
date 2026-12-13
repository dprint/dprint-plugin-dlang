//! Generates dprint's IR from the syntax tree.
//!
//! The layout (newlines, indentation and braces) comes from the kinds of the nodes, and the
//! spacing within a line comes from the roles of the tokens. Line breaks in the input are only
//! kept for comments, blank lines between declarations and statements, and the elements of array
//! literals and struct initializers that were written on several lines.

use std::ops::Range;

use dprint_core::formatting::Arena;
use dprint_core::formatting::PrintItems;
use dprint_core::formatting::Signal;

use crate::configuration::BraceStyle;
use crate::configuration::Configuration;
use crate::lexer::Token;
use crate::lexer::TokenKind;
use crate::lexer::joins_operator;
use crate::parser::Elem;
use crate::parser::Kind;
use crate::parser::Node;
use crate::parser::ParseResult;
use crate::parser::Role;
use crate::token_id::Id;

pub fn generate<'a>(
  arena: &'a Arena,
  text: &'a str,
  tokens: &'a [Token<'a>],
  parsed: &'a ParseResult<'a>,
  config: &'a Configuration,
) -> PrintItems<'a> {
  let mut generator = Generator {
    items: PrintItems::new(arena),
    text,
    tokens,
    roles: &parsed.roles,
    config,
    next_token: 0,
    last_token: None,
    last_was_comment: false,
    pending: Pending::Nothing,
    after_open_brace: false,
    cont_frames: vec![0],
    cont_pending: false,
    break_before: false,
    run: None,
  };
  generator.gen_module(&parsed.module);
  generator.flush_run();
  generator.items
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
  Nothing,
  NewLine {
    allow_blank: bool,
  },
  Space,
  /// The whitespace before the next token was already written.
  Separated,
}

struct Generator<'a> {
  items: PrintItems<'a>,
  text: &'a str,
  tokens: &'a [Token<'a>],
  roles: &'a [Role],
  config: &'a Configuration,
  /// The index of the next token to write, which may be a comment.
  next_token: usize,
  /// The last token written that isn't trivia.
  last_token: Option<usize>,
  last_was_comment: bool,
  pending: Pending,
  after_open_brace: bool,
  /// The number of continuation indents open for each declaration or statement being written.
  cont_frames: Vec<u32>,
  /// Whether the line may break before the next token.
  break_before: bool,
  /// Whether to open a continuation indent after the next token, which is the first token of a
  /// declaration or statement.
  cont_pending: bool,
  /// The range of the text that is still to be pushed as one string.
  run: Option<Range<usize>>,
}

impl<'a> Generator<'a> {
  fn gen_module(&mut self, module: &'a Node<'a>) {
    for child in module.children {
      if let Elem::Node(n) = child {
        // the start of the file is between items too, so the comments there keep their blank lines
        self.newline(true);
        self.gen_item(n);
      }
    }
    self.newline(true);
    self.write_comments_before(self.tokens.len());
    if self.last_token.is_some() || self.last_was_comment {
      self.push_signal(Signal::NewLine);
    }
  }

  /// Writes a declaration or statement, which has a continuation indent for its wrapped lines.
  fn gen_item(&mut self, n: &'a Node<'a>) {
    if n.first_token().is_some_and(|i| self.has_ignore_comment(i)) {
      if n.kind == Kind::CaseStmt && !self.config.indent_case_labels {
        self.dedent();
        self.gen_verbatim(n, false);
        self.indent();
      } else {
        self.gen_verbatim(n, false);
      }
      return;
    }
    self.with_cont_frame(|g| g.gen_node(n));
  }

  /// Whether a `dprint-ignore` comment is right before the token.
  fn has_ignore_comment(&self, index: usize) -> bool {
    self.tokens[..index]
      .iter()
      .rev()
      .take_while(|t| t.is_trivia())
      .any(|t| t.is_comment() && t.text.contains("dprint-ignore"))
  }

  fn with_cont_frame(&mut self, f: impl FnOnce(&mut Self)) {
    self.cont_frames.push(0);
    self.cont_pending = true;
    f(self);
    self.cont_pending = false;
    let open = self.cont_frames.pop().unwrap_or(0);
    for _ in 0..open {
      self.push_signal(Signal::FinishIndent);
    }
  }

  fn gen_node(&mut self, n: &'a Node<'a>) {
    match n.kind {
      Kind::Block | Kind::DeclBlock => self.gen_brace_block(n, false),
      Kind::Body | Kind::DeclBody => self.gen_body(n, false, false),
      Kind::CaseStmt => self.gen_case(n),
      Kind::Label => self.gen_label(n),
      Kind::Contract => {
        self.end_cont();
        self.newline(false);
        self.with_cont_frame(|g| g.gen_children(n));
      }
      Kind::Constraint => {
        self.end_cont();
        self.newline(false);
        self.with_cont_frame(|g| g.gen_children(n));
      }
      Kind::ArrayLit | Kind::StructInit | Kind::ParenList | Kind::TemplateParams => self.gen_list_literal(n),
      Kind::Verbatim => self.gen_verbatim(n, true),
      Kind::FnLiteral => self.gen_fn_literal(n),
      Kind::EnumBody => self.gen_enum_body(n),
      Kind::Binary => self.gen_binary(n),
      Kind::Group => self.with_new_line_group(|g| g.gen_children(n)),
      Kind::Module | Kind::Generic | Kind::EnumMember | Kind::AttrColon => self.gen_children(n),
    }
  }

  /// Writes a binary expression. An operand with operators of another precedence is a group, so a
  /// long expression breaks at its outermost operators first.
  fn gen_binary(&mut self, n: &'a Node<'a>) {
    let precedence = binary_precedence(n, self.tokens, self.roles);
    for child in n.children {
      match child {
        Elem::Tok(i) => self.tok(*i),
        Elem::Node(c) if c.kind == Kind::Binary && binary_precedence(c, self.tokens, self.roles) != precedence => {
          self.with_new_line_group(|g| g.gen_node(c));
        }
        Elem::Node(c) => self.gen_node(c),
      }
    }
  }

  fn with_new_line_group(&mut self, f: impl FnOnce(&mut Self)) {
    self.push_signal(Signal::StartNewLineGroup);
    f(self);
    self.push_signal(Signal::FinishNewLineGroup);
  }

  fn gen_children(&mut self, n: &'a Node<'a>) {
    let mut last_body_was_block = false;
    let mut after_else = false;
    let mut last_was_template_params = false;
    for child in n.children {
      match child {
        Elem::Tok(i) => {
          if self.roles[*i] == Role::BodyContinuation {
            if !(last_body_was_block && self.config.brace_style == BraceStyle::Otbs) {
              self.newline(false);
            }
            after_else = self.tokens[*i].id == Id::Else;
            self.cont_pending = true;
            self.cont_pending = true;
          } else {
            after_else = false;
          }
          last_was_template_params = false;
          self.tok(*i);
        }
        Elem::Node(c) => {
          // the parameters right after template parameters can go on the next line, but not the
          // arguments after a name or another list (ex. `a.b(y)` or `a.to!(T)(x)`)
          if c.kind == Kind::ParenList && last_was_template_params {
            self.break_before = true;
          }
          last_was_template_params = c.kind == Kind::TemplateParams;
          if matches!(c.kind, Kind::Body | Kind::DeclBody) {
            last_body_was_block = is_brace_body(c);
            self.gen_body(c, after_else, false);
          } else {
            self.gen_node(c);
          }
          after_else = false;
        }
      }
    }
  }

  fn gen_body(&mut self, n: &'a Node<'a>, after_else: bool, in_expr: bool) {
    let Some(Elem::Node(inner)) = n.children.first() else {
      return;
    };
    match inner.kind {
      Kind::Block | Kind::DeclBlock | Kind::EnumBody => {
        if in_expr {
          self.gen_expr_block(inner);
          return;
        }
        self.end_cont();
        if self.config.brace_style == BraceStyle::Allman {
          self.newline(false);
        }
        if inner.kind == Kind::EnumBody {
          self.gen_enum_body(inner);
        } else {
          self.gen_brace_block(inner, false);
        }
      }
      _ if after_else && is_conditional(inner, self.tokens) => {
        self.end_cont();
        self.gen_item(inner);
      }
      _ if n.kind == Kind::DeclBody && inner.first_token().is_some_and(|i| !self.starts_line(i)) => {
        self.end_cont();
        self.gen_item(inner);
      }
      _ => {
        self.end_cont();
        self.indent();
        self.newline(false);
        self.gen_item(inner);
        self.dedent();
      }
    }
  }

  fn gen_brace_block(&mut self, n: &'a Node<'a>, in_expr: bool) {
    let (Some(open), Some(close)) = (n.first_token(), n.last_token()) else {
      return;
    };
    self.tok(open);
    self.end_cont();
    // the items are iterated rather than collected, which saves allocating for every block
    let items = n.children.iter().filter_map(|c| match c {
      Elem::Node(n) => Some(n),
      Elem::Tok(_) => None,
    });
    if items.clone().next().is_none() && in_expr && !self.has_comments_between(open, close) {
      self.tok(close);
      return;
    }
    if in_expr && self.is_one_line_body(n, open, close) {
      // it never breaks, since a body that breaks would be on several lines the next time
      self.push_signal(Signal::StartForceNoNewLines);
      for item in items {
        self.pending = Pending::Space;
        self.gen_item(item);
      }
      self.pending = Pending::Space;
      self.tok(close);
      self.push_signal(Signal::FinishForceNoNewLines);
      return;
    }
    self.indent();
    let is_decl_block = n.kind == Kind::DeclBlock;
    for (i, item) in items.enumerate() {
      self.newline(i > 0);
      if is_decl_block && item.kind == Kind::AttrColon {
        // attribute labels are outdented (ex. `private:`)
        self.dedent();
        self.gen_item(item);
        self.indent();
      } else {
        self.gen_item(item);
      }
    }
    self.write_closing_comments(close);
    self.dedent();
    self.tok(close);
  }

  /// Whether a function literal's body is short and was written on one line with only simple
  /// statements, which keeps it on one line (ex. `(a) { return a + 1; }`). It only depends on the
  /// tokens, so the output decides it the same way.
  fn is_one_line_body(&self, n: &Node, open: usize, close: usize) -> bool {
    const MAX_ONE_LINE_BODY_WIDTH: usize = 80;
    let tokens = &self.tokens[open + 1..=close];
    tokens.iter().map(|t| t.text.len() + 1).sum::<usize>() <= MAX_ONE_LINE_BODY_WIDTH
      && tokens
        .iter()
        .all(|t| t.newlines_before == 0 && !t.is_trivia() && !t.text.contains('\n'))
      && n.children.iter().all(|c| match c {
        Elem::Tok(_) => true,
        Elem::Node(item) => !has_nested_body(item),
      })
  }

  /// Writes a block in an expression, such as the body of a function literal, which is indented
  /// from the declaration or statement rather than from the continuation indent.
  fn gen_expr_block(&mut self, n: &'a Node<'a>) {
    let open = self.suspend_cont();
    if n.kind == Kind::EnumBody {
      self.gen_enum_body(n);
    } else {
      self.gen_brace_block(n, true);
    }
    self.resume_cont(open);
  }

  fn gen_fn_literal(&mut self, n: &'a Node<'a>) {
    for child in n.children {
      match child {
        Elem::Tok(i) => self.tok(*i),
        Elem::Node(c) => match c.kind {
          Kind::Block => self.gen_expr_block(c),
          Kind::Body => self.gen_body(c, false, true),
          _ => self.gen_node(c),
        },
      }
    }
  }

  fn gen_enum_body(&mut self, n: &'a Node<'a>) {
    let (Some(open), Some(close)) = (n.first_token(), n.last_token()) else {
      return;
    };
    self.tok(open);
    self.end_cont();
    self.indent();
    let mut first = true;
    for child in &n.children[1..n.children.len() - 1] {
      match child {
        Elem::Tok(i) => self.tok(*i),
        Elem::Node(member) => {
          self.newline(!first);
          first = false;
          self.gen_item(member);
        }
      }
    }
    self.write_closing_comments(close);
    self.dedent();
    self.tok(close);
  }

  fn gen_case(&mut self, n: &'a Node<'a>) {
    // the labels line up with the switch unless they're indented, and the statements are indented
    let indent_labels = self.config.indent_case_labels;
    if !indent_labels {
      self.dedent();
    }
    let mut in_statements = false;
    let mut first = true;
    for child in n.children {
      match child {
        Elem::Node(c) if in_statements => {
          self.newline(!first);
          first = false;
          self.gen_item(c);
        }
        Elem::Node(c) => self.gen_node(c),
        Elem::Tok(i) => {
          self.tok(*i);
          if self.tokens[*i].id == Id::Colon && !matches!(self.next_sig_id(*i), Id::DotDot) {
            if !in_statements {
              self.end_cont();
              self.indent();
            }
            in_statements = true;
          }
        }
      }
    }
    if !in_statements {
      self.indent();
    }
    if indent_labels {
      self.dedent();
    }
  }

  fn gen_label(&mut self, n: &'a Node<'a>) {
    for child in n.children {
      match child {
        Elem::Tok(i) => self.tok(*i),
        Elem::Node(c) => {
          self.end_cont();
          self.gen_item(c);
        }
      }
    }
  }

  /// Writes a list in brackets, braces or parentheses (ex. an array literal or the arguments of a
  /// call). When the input had a line break after the opening bracket, the elements go on their
  /// own lines and the line breaks between them are kept. Otherwise they're written on one line,
  /// which wraps when it's too long.
  fn gen_list_literal(&mut self, n: &'a Node<'a>) {
    let (Some(open), Some(close)) = (n.first_token(), n.last_token()) else {
      return;
    };
    // the first token that isn't a comment decides it, since a comment can follow the bracket
    let is_multi_line = n.children.len() > 2
      && self.tokens[open + 1..close]
        .iter()
        .find(|t| !t.is_trivia())
        .is_some_and(|t| t.newlines_before > 0);
    if !is_multi_line {
      // a group, so a long line breaks between the outer list's elements before inside them
      self.with_new_line_group(|g| g.gen_children(n));
      return;
    }
    let cont = self.suspend_cont();
    self.tok(open);
    self.indent();
    self.newline(false);
    for child in &n.children[1..n.children.len() - 1] {
      match child {
        Elem::Tok(i) => {
          self.tok(*i);
          if self.tokens[*i].id == Id::Comma && *i + 1 < close {
            if self.tokens[*i + 1].newlines_before > 0 {
              self.newline(true);
            } else if !self.tokens[*i + 1].is_trivia() {
              // the break goes before the next element's group rather than in it, so the line breaks
              // here before inside an element
              self.push_signal(Signal::SpaceOrNewLine);
              self.pending = Pending::Separated;
            }
          }
        }
        // each element has its own continuation indent for its wrapped lines, and is a group so a
        // line breaks between elements before inside them
        Elem::Node(c) => self.with_cont_frame(|g| g.with_new_line_group(|g| g.gen_node(c))),
      }
    }
    self.write_closing_comments(close);
    self.dedent();
    self.tok(close);
    self.resume_cont(cont);
  }

  /// Writes the tokens of a node as they were in the input. When `reindent` is set, the lines after
  /// the first move with the first line when its indentation changes, unless a string spans them.
  fn gen_verbatim(&mut self, n: &'a Node<'a>, reindent: bool) {
    let (Some(first), Some(last)) = (n.first_token(), n.last_token()) else {
      return;
    };
    self.write_comments_before(first);
    self.write_separator(first);
    let start = self.tokens[first].start;
    let end = self.tokens[last].start + self.tokens[last].text.len();
    let text = &self.text[start..end];
    let has_multi_line_string = self.tokens[first..=last]
      .iter()
      .any(|t| matches!(t.kind, TokenKind::String | TokenKind::Char) && t.text.contains('\n'));
    if reindent && !has_multi_line_string {
      self.write_reindented(text, start, false);
    } else {
      self.write_multi_line(text, false);
    }
    self.after_write(last);
  }

  /// Writes the comments before a closing brace or bracket inside its indentation, keeping a blank
  /// line before them but not before the brace, and then the newline before the brace.
  fn write_closing_comments(&mut self, close: usize) {
    self.newline(true);
    self.write_comments_before(close);
    self.pending = Pending::NewLine { allow_blank: false };
  }

  // ---- writing tokens ----

  fn tok(&mut self, index: usize) {
    self.write_comments_before(index);
    self.write_separator(index);
    let token = &self.tokens[index];
    // only a string or character literal can span lines, and checking the kind first saves searching
    // the text of every other token
    if matches!(token.kind, TokenKind::String | TokenKind::Char) && token.text.contains('\n') {
      self.write_multi_line(token.text, false);
    } else {
      self.push_token_text(token);
    }
    self.after_write(index);
  }

  fn after_write(&mut self, index: usize) {
    self.next_token = index + 1;
    self.last_token = Some(index);
    self.last_was_comment = false;
    self.after_open_brace = self.tokens[index].id == Id::LBrace;
    if self.cont_pending {
      self.cont_pending = false;
      if let Some(open) = self.cont_frames.last_mut() {
        *open += 1;
        self.push_signal(Signal::StartIndent);
      }
    }
  }

  /// Writes the comments before the token at the index.
  fn write_comments_before(&mut self, index: usize) {
    while self.next_token < index {
      let i = self.next_token;
      let token = &self.tokens[i];
      self.next_token += 1;
      if !token.is_trivia() {
        continue;
      }
      let has_written = self.last_token.is_some() || self.last_was_comment;
      let is_trailing = token.newlines_before == 0 && has_written && token.kind != TokenKind::LineDirective;
      if is_trailing {
        // a comment after a token on the same line
        if token.kind == TokenKind::LineComment || self.has_whitespace_before(i) {
          self.push_space();
        }
      } else {
        let allow_blank = match self.pending {
          Pending::NewLine { allow_blank } => allow_blank,
          Pending::Nothing | Pending::Space | Pending::Separated => false,
        };
        if has_written {
          self.push_signal(Signal::NewLine);
          if allow_blank && token.newlines_before >= 2 && !self.after_open_brace {
            self.push_signal(Signal::NewLine);
          }
        }
        // a comment between statements keeps a blank line after it, even when it's the first thing
        // in a block, where a blank line before it isn't kept
        let is_between_statements = matches!(self.pending, Pending::NewLine { .. });
        self.pending = Pending::NewLine {
          allow_blank: allow_blank || is_between_statements,
        };
      }
      self.write_comment(token, !is_trailing);
      self.last_was_comment = true;
      self.after_open_brace = false;
      let next_on_new_line = self.tokens.get(i + 1).is_none_or(|t| t.newlines_before > 0);
      if token.ends_line() || next_on_new_line {
        if self.pending == Pending::Nothing {
          self.pending = Pending::NewLine { allow_blank: false };
        }
      } else if !is_trailing {
        // the comment took the newline before it, and the code after it is on its line
        self.pending = Pending::Nothing;
      }
    }
  }

  fn write_comment(&mut self, token: &'a Token<'a>, starts_line: bool) {
    let text = token.text.trim_end();
    if token.kind == TokenKind::EndOfFile {
      self.write_multi_line(text, false);
    } else if !text.contains('\n') {
      self.push_str(text);
    } else if starts_line {
      // the lines after the first move with the comment when its indentation changes
      self.write_reindented(text, token.start, true);
    } else {
      self.write_multi_line(text, true);
    }
  }

  /// Writes text that spans several lines, removing the indentation of the line it starts on from
  /// the lines after the first so the printer's indentation replaces it.
  fn write_reindented(&mut self, text: &'a str, start: usize, trim_line_ends: bool) {
    // the indentation of the line rather than the text's column, since text that starts after
    // something else on its line (ex. `L: asm`) can be joined onto another line, which moves its
    // column but not the indentation of the line it's on
    let line_start = self.text[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &self.text[line_start..start];
    let column = self.visual_width(&line[..line.len() - line.trim_start().len()]);
    for (i, line) in text.split('\n').enumerate() {
      let line = line.strip_suffix('\r').unwrap_or(line);
      let line = if trim_line_ends { line.trim_end() } else { line };
      if i > 0 {
        self.push_signal(Signal::NewLine);
      }
      let mut indent_len = 0;
      let mut width = 0;
      if i > 0 {
        for c in line.chars() {
          if width >= column || !c.is_whitespace() {
            break;
          }
          width = self.visual_width_after(width, c);
          indent_len += c.len_utf8();
        }
      }
      let line = &line[indent_len..];
      if !line.is_empty() {
        self.push_str(line);
      }
    }
  }

  /// The width of text, with tabs going to the next multiple of the indent width.
  fn visual_width(&self, text: &str) -> usize {
    text.chars().fold(0, |width, c| self.visual_width_after(width, c))
  }

  fn visual_width_after(&self, width: usize, c: char) -> usize {
    if c == '\t' {
      let tab = self.config.indent_width.max(1) as usize;
      (width / tab + 1) * tab
    } else {
      width + 1
    }
  }

  /// Writes the whitespace before the token at the index.
  fn write_separator(&mut self, index: usize) {
    let has_written = self.last_token.is_some() || self.last_was_comment;
    match self.pending {
      Pending::NewLine { allow_blank } => {
        if has_written {
          self.push_signal(Signal::NewLine);
          if allow_blank && self.tokens[index].newlines_before >= 2 && !self.after_open_brace {
            self.push_signal(Signal::NewLine);
          }
        }
      }
      Pending::Space => self.push_space(),
      Pending::Separated => {}
      Pending::Nothing => {
        if self.last_was_comment {
          if self.has_whitespace_before(index) {
            self.push_space();
          }
        } else if let Some(prev) = self.last_token {
          let can_break =
            self.roles[prev] == Role::CommaBreak || self.roles[index] == Role::BinaryBreak || self.break_before;
          if self.needs_space(prev, index) {
            if can_break {
              self.push_signal(Signal::SpaceOrNewLine);
            } else {
              self.push_space();
            }
          } else if can_break {
            self.push_signal(Signal::PossibleNewLine);
          }
        }
      }
    }
    self.pending = Pending::Nothing;
    self.break_before = false;
  }

  /// Writes text that may span several lines as it is, without indenting the lines after the
  /// first.
  fn write_multi_line(&mut self, text: &'a str, trim_line_ends: bool) {
    for (i, line) in text.split('\n').enumerate() {
      if i == 1 {
        self.push_signal(Signal::StartIgnoringIndent);
      }
      if i > 0 {
        self.push_signal(Signal::NewLine);
      }
      let line = line.strip_suffix('\r').unwrap_or(line);
      let line = if trim_line_ends { line.trim_end() } else { line };
      if !line.is_empty() {
        self.push_str(line);
      }
    }
    if text.contains('\n') {
      self.push_signal(Signal::FinishIgnoringIndent);
    }
  }

  fn needs_space(&self, prev: usize, next: usize) -> bool {
    let (p, n) = (&self.tokens[prev], &self.tokens[next]);
    // keeps tokens apart that would become one token (ex. `- -x`)
    if p.kind == TokenKind::Punct && n.kind == TokenKind::Punct && joins_operator(p.text, n.text) {
      return true;
    }
    // `40. .minutes` would become `40..minutes`, and `1 ./* c */x` would lex `1./` as a number
    if p.kind == TokenKind::Number
      && n.text == "."
      && (p.text.ends_with('.') || self.tokens.get(next + 1).is_some_and(|t| t.is_trivia()))
    {
      return true;
    }
    let (prev_role, next_role) = (self.roles[prev], self.roles[next]);
    if matches!(
      prev_role,
      Role::Unary | Role::TemplateBang | Role::AttrAt | Role::NotBinary | Role::Tilde | Role::ModuleDot | Role::Joined
    ) || matches!(next_role, Role::Postfix | Role::TemplateBang | Role::Joined)
    {
      return false;
    }
    if matches!(prev_role, Role::Binary | Role::BinaryBreak | Role::ColonSpaced)
      || matches!(
        next_role,
        Role::Binary | Role::BinaryBreak | Role::ColonSpaced | Role::NotBinary
      )
    {
      return true;
    }
    if prev_role == Role::CastClose {
      return self.config.space_after_cast;
    }
    if next_role == Role::ColonTight || next_role == Role::TypeSuffix {
      return false;
    }
    let (pt, nt) = (p.id, n.id);
    if matches!(nt, Id::Comma | Id::Semicolon) {
      return false;
    }
    if pt == Id::Semicolon {
      return !matches!(nt, Id::RParen);
    }
    if matches!(pt, Id::LParen | Id::LBracket | Id::LBrace) || matches!(nt, Id::RParen | Id::RBracket | Id::RBrace) {
      return false;
    }
    if pt == Id::Comma || prev_role == Role::ColonTight {
      return true;
    }
    // a `.` that starts a name at module scope keeps the space before it, or it would read as a
    // member of the word before it (ex. `return .foo;` or `out .string s`)
    if next_role == Role::ModuleDot {
      return true;
    }
    if pt == Id::Dot || nt == Id::Dot || nt == Id::Ellipsis || pt == Id::At {
      return false;
    }
    if nt == Id::LParen {
      return !(is_callee(p) || matches!(prev_role, Role::TemplateArg | Role::TypeSuffix));
    }
    if nt == Id::LBracket {
      // an index after a template instance with one argument has no space either (ex. `get!1[0]`)
      return !(is_callee(p)
        || matches!(p.kind, TokenKind::String | TokenKind::Char)
        || prev_role == Role::TemplateArg);
    }
    true
  }

  // ---- layout ----

  fn newline(&mut self, allow_blank: bool) {
    self.pending = match self.pending {
      Pending::NewLine { allow_blank: a } => Pending::NewLine {
        allow_blank: a || allow_blank,
      },
      Pending::Nothing | Pending::Space | Pending::Separated => Pending::NewLine { allow_blank },
    };
  }

  fn indent(&mut self) {
    self.push_signal(Signal::StartIndent);
  }

  fn dedent(&mut self) {
    self.push_signal(Signal::FinishIndent);
  }

  /// Closes the continuation indent of the current declaration or statement, which is done
  /// before its body.
  fn end_cont(&mut self) {
    self.cont_pending = false;
    if let Some(open) = self.cont_frames.last_mut() {
      let count = std::mem::take(open);
      for _ in 0..count {
        self.push_signal(Signal::FinishIndent);
      }
    }
  }

  fn suspend_cont(&mut self) -> u32 {
    let open = self.cont_frames.last().copied().unwrap_or(0);
    self.end_cont();
    open
  }

  fn resume_cont(&mut self, open: u32) {
    for _ in 0..open {
      self.push_signal(Signal::StartIndent);
    }
    if let Some(frame) = self.cont_frames.last_mut() {
      *frame = open;
    }
  }

  /// Whether the token was at the start of a line in the input.
  fn starts_line(&self, index: usize) -> bool {
    let token = &self.tokens[index];
    token.newlines_before > 0 || (index > 0 && self.tokens[index - 1].is_comment() && self.starts_line(index - 1))
  }

  fn has_whitespace_before(&self, index: usize) -> bool {
    let start = self.tokens[index].start;
    start > 0 && self.text[..start].ends_with(|c: char| c.is_whitespace())
  }

  fn has_comments_between(&self, start: usize, end: usize) -> bool {
    self.tokens[start + 1..end].iter().any(|t| t.is_comment())
  }

  fn next_sig_id(&self, index: usize) -> Id {
    self.tokens[index + 1..]
      .iter()
      .find(|t| !t.is_trivia())
      .map(|t| t.id)
      .unwrap_or(Id::End)
  }

  // ---- pushing print items ----

  /// Pushes the text of a token. Tokens and single spaces that were next to each other in the
  /// input are pushed as one string, which makes printing faster than a string for each.
  fn push_token_text(&mut self, token: &Token) {
    let end = token.start + token.text.len();
    match &mut self.run {
      Some(run) if run.end == token.start => run.end = end,
      _ => {
        self.flush_run();
        self.run = Some(token.start..end);
      }
    }
  }

  fn push_space(&mut self) {
    match &mut self.run {
      Some(run) if self.text.as_bytes().get(run.end) == Some(&b' ') => run.end += 1,
      _ => {
        self.flush_run();
        self.items.push_space();
      }
    }
  }

  fn push_str(&mut self, text: &'a str) {
    self.flush_run();
    self.items.push_str_runtime_width_computed(text);
  }

  fn push_signal(&mut self, signal: Signal) {
    self.flush_run();
    self.items.push_signal(signal);
  }

  fn flush_run(&mut self) {
    if let Some(run) = self.run.take() {
      self.items.push_str_runtime_width_computed(&self.text[run]);
    }
  }
}

/// Whether the node has a body or block in it, which goes on lines of its own.
fn has_nested_body(n: &Node) -> bool {
  n.children.iter().any(|c| match c {
    Elem::Tok(_) => false,
    Elem::Node(c) => {
      matches!(
        c.kind,
        Kind::Body | Kind::DeclBody | Kind::Block | Kind::DeclBlock | Kind::EnumBody | Kind::CaseStmt | Kind::Label
      ) || has_nested_body(c)
    }
  })
}

/// The precedence of a binary expression's operator, which is its first token with a binary role.
fn binary_precedence(n: &Node, tokens: &[Token], roles: &[Role]) -> u8 {
  let op = n.children.iter().find_map(|c| match c {
    Elem::Tok(i) if matches!(roles[*i], Role::Binary | Role::BinaryBreak) => Some(tokens[*i].id),
    _ => None,
  });
  match op {
    Some(Id::PipePipe) => 1,
    Some(Id::AmpAmp) => 2,
    Some(Id::Pipe) => 3,
    Some(Id::Caret) => 4,
    Some(Id::Amp) => 5,
    Some(Id::ShiftLeft | Id::ShiftRight | Id::UnsignedShiftRight) => 7,
    Some(Id::Plus | Id::Minus | Id::Tilde) => 8,
    Some(Id::Star | Id::Slash | Id::Percent) => 9,
    _ => 6,
  }
}

fn is_brace_body(n: &Node) -> bool {
  matches!(
    n.children.first(),
    Some(Elem::Node(inner)) if matches!(inner.kind, Kind::Block | Kind::DeclBlock | Kind::EnumBody)
  )
}

/// Whether the statement is one that stays on the line of the `else` before it.
fn is_conditional(n: &Node, tokens: &[Token]) -> bool {
  let Some(first) = n.first_token() else {
    return false;
  };
  match tokens[first].id {
    Id::If | Id::Version | Id::Debug => true,
    Id::Static => tokens[first + 1..]
      .iter()
      .find(|t| !t.is_trivia())
      .is_some_and(|t| matches!(t.id, Id::If | Id::Foreach | Id::ForeachReverse)),
    _ => false,
  }
}

/// Whether a `(` or `[` right after the token has no space before it, as in a call or index.
fn is_callee(token: &Token) -> bool {
  match token.kind {
    TokenKind::Word => !token.id.is_keyword() || is_no_space_before_paren_keyword(token.id),
    _ => matches!(token.id, Id::RParen | Id::RBracket | Id::RBrace | Id::Dollar),
  }
}

/// Whether the keyword has no space between it and a `(` after it.
fn is_no_space_before_paren_keyword(id: Id) -> bool {
  matches!(
    id,
    Id::This
      | Id::Super
      | Id::Typeof
      | Id::Typeid
      | Id::Assert
      | Id::Cast
      | Id::Mixin
      | Id::DunderTraits
      | Id::Is
      | Id::Import
      | Id::Pragma
      | Id::Align
      | Id::Deprecated
      | Id::Package
      | Id::Function
      | Id::Delegate
      | Id::DunderVector
      | Id::Const
      | Id::Immutable
      | Id::Shared
      | Id::Inout
      | Id::Invariant
      | Id::Bool
      | Id::Byte
      | Id::Ubyte
      | Id::Short
      | Id::Ushort
      | Id::Int
      | Id::Uint
      | Id::Long
      | Id::Ulong
      | Id::Cent
      | Id::Ucent
      | Id::Char
      | Id::Wchar
      | Id::Dchar
      | Id::Float
      | Id::Double
      | Id::Real
      | Id::Ifloat
      | Id::Idouble
      | Id::Ireal
      | Id::Cfloat
      | Id::Cdouble
      | Id::Creal
      | Id::Void
      | Id::DunderFile
      | Id::DunderFileFullPath
      | Id::DunderModule
      | Id::DunderLine
      | Id::DunderFunction
      | Id::DunderPrettyFunction
  )
}
