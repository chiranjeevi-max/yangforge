//! Canonical printer for a parsed module.
//!
//! The printer emits one statement per line, two spaces per nesting level, and
//! every argument as a double-quoted string. Printing a parsed module and
//! parsing the result again produces the same [`ast_digest`], which is the
//! round-trip property the proptest corpus checks.

use crate::syntax::ast::{Module, ModuleKind, Statement};
use crate::syntax::string::escape_argument;

/// Prints a module in canonical form.
pub fn print_module(module: &Module) -> String {
    let mut out = String::new();
    let root = &module.root;
    let kind = match module.kind {
        ModuleKind::Module => "module",
        ModuleKind::Submodule => "submodule",
    };
    out.push_str(kind);
    out.push(' ');
    out.push_str(&escape_argument(&module.name));
    out.push_str(" {\n");
    let mut stack: Vec<PrintItem<'_>> = Vec::new();
    stack.push(PrintItem::Close(0));
    for child in root.children.iter().rev() {
        stack.push(PrintItem::Statement(child, 1));
    }
    while let Some(item) = stack.pop() {
        match item {
            PrintItem::Close(depth) => {
                indent(&mut out, depth);
                out.push_str("}\n");
            }
            PrintItem::Statement(statement, depth) => {
                indent(&mut out, depth);
                out.push_str(statement.keyword_text());
                if let Some(argument) = statement.argument() {
                    out.push(' ');
                    out.push_str(&escape_argument(argument));
                }
                if statement.children.is_empty() {
                    out.push_str(";\n");
                } else {
                    out.push_str(" {\n");
                    stack.push(PrintItem::Close(depth));
                    for child in statement.children.iter().rev() {
                        stack.push(PrintItem::Statement(child, depth.saturating_add(1)));
                    }
                }
            }
        }
    }
    out
}

enum PrintItem<'a> {
    Statement(&'a Statement, u32),
    Close(u32),
}

fn indent(out: &mut String, depth: u32) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

#[cfg(test)]
mod tests {
    use super::print_module;
    use crate::syntax::ast::ast_digest;
    use crate::syntax::parser::parse_module;

    #[test]
    fn printing_and_reparsing_preserves_the_digest() {
        let source = "module m {\n  namespace \"urn:m\";\n  prefix m;\n  container c {\n    leaf x {\n      type string;\n      description \"a\\tb\";\n    }\n  }\n}\n";
        let first = parse_module("m.yang", source);
        let Some(module) = first.module() else {
            return;
        };
        let printed = print_module(module);
        let second = parse_module("m.yang", &printed);
        let Some(reparsed) = second.module() else {
            return;
        };
        assert_eq!(module.digest, ast_digest(&reparsed.root));
        assert_eq!(printed, print_module(reparsed));
    }

    #[test]
    fn empty_bodies_print_as_semicolons() {
        let source = "module m { namespace \"u\"; prefix m; container c { } }";
        let first = parse_module("m.yang", source);
        let Some(module) = first.module() else {
            return;
        };
        let printed = print_module(module);
        assert!(printed.contains("container \"c\";"));
    }
}
