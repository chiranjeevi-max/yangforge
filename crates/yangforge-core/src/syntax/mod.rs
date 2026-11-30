//! YANG 1.1 syntax layer: lexer, parser, AST, and canonical printer.
//!
//! The layer is pure: it takes UTF-8 module text and returns either a
//! [`Module`] or diagnostics. It performs no I/O, reads no clock, and has no
//! recursion without a depth cap.

pub mod ast;
pub mod diag;
pub mod lexer;
pub mod parser;
pub mod printer;
pub mod statement;
pub mod string;
pub mod token;

pub use ast::{
    Definition, Import, Include, Module, ModuleKind, Revision, Statement, Walk, ast_digest,
};
pub use diag::{Diagnostics, ParseFailure, ParseReport};
pub use lexer::{LexError, Lexer};
pub use parser::{parse_module, parse_module_bytes};
pub use printer::print_module;
pub use statement::{ArgRule, BodyRule, Context, Keyword, MaxOccurs, Spec, spec};
pub use string::{escape_argument, normalize_double, normalize_single, validate_double_escapes};
pub use token::{QuoteStyle, Quoted, Token, TokenKind};
