//! Turns what the user typed into a script QuickJS can run.

use std::iter;
use std::path::Path;

use oxc::allocator::Allocator;
use oxc::ast::AstKind;
use oxc::ast::ast::{Expression, Program, Statement};
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::diagnostics::Diagnostics;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::{GetSpan, SourceType, Span};
use oxc::transformer::{TransformOptions, Transformer};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    JavaScript,
    TypeScript,
}

/// Global object that compiled code reports to: `result(line, value)` for a top-level expression
/// and `thrown(line, value)` for the operand of a `throw`, which it returns.
pub const HOOKS: &str = "__playground__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub message: String,
    /// 1-based line in the user's source.
    pub line: u32,
}

#[derive(Debug)]
pub struct Script {
    pub code: String,
    lines: Lines,
    /// Sorted by position. `None` when `code` has the same lines as the source.
    mappings: Option<Vec<Mapping>>,
}

impl Script {
    /// The user's line for a position in `code`: a 1-based line and a 1-based column in bytes.
    /// `None` for one that does not exist. `Error.prepareStackTrace` lets scripts make them up.
    pub fn source_line(&self, line: u32, column: u32) -> Option<u32> {
        let start = *self.lines.0.get((line as usize).checked_sub(1)?)?;
        let Some(mappings) = &self.mappings else {
            return Some(line);
        };
        let before = self.code[start..].get(..(column as usize).checked_sub(1)?)?;
        let column = before.encode_utf16().count() as u32;
        let after = mappings.partition_point(|m| (m.line, m.column) <= (line, column));
        Some(mappings[..after].last().map_or(1, |m| m.source_line))
    }
}

/// Where a piece of generated code came from. Lines are 1-based, the column is 0-based UTF-16.
#[derive(Debug)]
struct Mapping {
    line: u32,
    column: u32,
    source_line: u32,
}

/// Byte offset of the start of each line.
#[derive(Debug)]
struct Lines(Vec<usize>);

impl Lines {
    fn new(text: &str) -> Self {
        let after_newlines = text.match_indices('\n').map(|(offset, _)| offset + 1);
        Self(iter::once(0).chain(after_newlines).collect())
    }

    /// 1-based line that contains `offset`.
    fn at(&self, offset: u32) -> u32 {
        self.0.partition_point(|start| *start <= offset as usize) as u32
    }
}

pub fn compile(
    source: &str,
    language: Language,
    auto_log: bool,
) -> Result<Script, Vec<SyntaxError>> {
    let module = match language {
        Language::JavaScript => SourceType::mjs(),
        Language::TypeScript => SourceType::ts(),
    };
    let lines = Lines::new(source);
    let allocator = Allocator::default();
    let parse = |goal| Parser::new(&allocator, source, goal).parse();

    // The module goal knows `await`, the script goal knows sloppy syntax. QuickJS runs both.
    let mut parsed = parse(module);
    if parsed.diagnostics.has_errors() {
        let script = parse(module.with_script(true));
        if script.diagnostics.has_errors() {
            return Err(syntax_errors(&lines, &parsed.diagnostics));
        }
        parsed = script;
    }
    let program = parsed.program;

    let module_syntax: Vec<_> = program
        .body
        .iter()
        .filter_map(|statement| statement.as_module_declaration())
        .map(|declaration| SyntaxError {
            message: "import and export do not work here, the playground has no module loader"
                .into(),
            line: lines.at(declaration.span().start),
        })
        .collect();
    if !module_syntax.is_empty() {
        return Err(module_syntax);
    }

    let code = instrument(&program, &lines, auto_log);
    match language {
        Language::JavaScript => Ok(Script {
            lines: Lines::new(&code),
            code,
            mappings: None,
        }),
        Language::TypeScript => strip_types(&code, program.source_type),
    }
}

/// Adds the calls to [`HOOKS`] without moving any code to another line.
fn instrument(program: &Program, lines: &Lines, auto_log: bool) -> String {
    let source = program.source_text;
    let mut insertions = Vec::new();
    let mut wrap = |span: Span, hook: &str, end: &str| {
        let line = lines.at(span.start);
        insertions.push((span.start, format!("{HOOKS}.{hook}({line},(")));
        insertions.push((span.end, format!(")){end}")));
    };

    if auto_log {
        for directive in &program.directives {
            if !directive.is_use_strict() {
                wrap(directive.expression.span, "result", ";");
            }
        }
        for statement in &program.body {
            if let Statement::ExpressionStatement(statement) = statement
                && !is_console_call(&statement.expression)
            {
                wrap(statement.expression.span(), "result", ";");
            }
        }
    }
    let semantic = SemanticBuilder::new().with_build_nodes(true).build(program);
    for node in semantic.semantic.nodes() {
        if let AstKind::ThrowStatement(statement) = node.kind() {
            wrap(statement.argument.span(), "thrown", "");
        }
    }
    insertions.sort_by_key(|(offset, _)| *offset);

    // A wrapped directive ends the prologue, so "use strict" has to come before it.
    if program.directives.iter().any(|d| d.is_use_strict()) {
        let start = program.directives[0].span.start;
        insertions.insert(0, (start, "'use strict';".into()));
    }

    let mut code = String::with_capacity(source.len() * 2);
    let mut copied = 0;
    for (offset, text) in insertions {
        code += &source[copied..offset as usize];
        code += &text;
        copied = offset as usize;
    }
    code + &source[copied..]
}

fn is_console_call(expression: &Expression) -> bool {
    let Expression::CallExpression(call) = expression.without_parentheses() else {
        return false;
    };
    call.callee
        .as_member_expression()
        .is_some_and(|callee| callee.object().is_specific_id("console"))
}

fn strip_types(source: &str, goal: SourceType) -> Result<Script, Vec<SyntaxError>> {
    let path = Path::new("script.ts");
    let allocator = Allocator::default();
    let mut program = Parser::new(&allocator, source, goal).parse().program;
    let scoping = SemanticBuilder::new()
        .with_enum_eval(true)
        .build(&program)
        .semantic
        .into_scoping();
    let transformed = Transformer::new(&allocator, path, &TransformOptions::default())
        .build_with_scoping(scoping, &mut program);
    if transformed.diagnostics.has_errors() {
        return Err(syntax_errors(&Lines::new(source), &transformed.diagnostics));
    }

    let generated = Codegen::new()
        .with_options(CodegenOptions {
            source_map_path: Some(path.into()),
            ..CodegenOptions::default()
        })
        .build(&program);
    let mappings = generated.map.map(|map| {
        map.get_tokens()
            .map(|token| Mapping {
                line: token.get_dst_line() + 1,
                column: token.get_dst_col(),
                source_line: token.get_src_line() + 1,
            })
            .collect()
    });
    Ok(Script {
        lines: Lines::new(&generated.code),
        code: generated.code,
        mappings,
    })
}

fn syntax_errors(lines: &Lines, diagnostics: &Diagnostics) -> Vec<SyntaxError> {
    diagnostics
        .iter()
        .map(|diagnostic| SyntaxError {
            message: diagnostic.message.to_string(),
            line: diagnostic
                .labels
                .first()
                .map_or(1, |label| lines.at(label.offset())),
        })
        .collect()
}
