//! # The Punybuf compiler interface
//!
//! This crate is used to compile `.pbd` files into JSON IR and
//! all other supported codegen targets.
//! 
//! In the [`advanced`] module there are other types and traits
//! useful for either custom targets (through the [`PunybufDefinition`]
//! API) or for providing custom inputs to the Punybuf compiler (with
//! the [`PunybufParser::parse`] and the [`advanced::IncludeHandler`] traits)
//! 
//! Under normal circumstances, you would want to start with
//! [`PunybufParser`]:
//! ```rust
//! # use punybuf::PunybufParser;
//! # use punybuf::RustCodegen;
//! let parsed = PunybufParser::parse_string(
//!     "include common
//! 
//!     SomeStruct = {
//!         some_field: UInt
//!     }".into()
//! ).expect("parsing");
//! 
//! let definition = parsed.resolve().expect("valid source");
//! let rust_codegen = RustCodegen::new(&definition).use_tokio(true);
//! let output = rust_codegen.codegen();
//! ```

mod lexer;
mod binary_compat;
mod converter;
mod errors;
mod files;
mod parser;
mod resolver;
mod flattener;
mod validator;
mod codegen;

use std::{io, path::{Path}};

pub use crate::{
	errors::PunybufError,
	flattener::PunybufDefinition,
	converter::ConvertJSON,
	codegen::*
};

/// This module is for custom include handlers and other manipulations of the
/// Punybuf source files and the IR. This may be useful to do analysis or to
/// create your own codegens.
pub mod advanced {
	pub use crate::{
		errors::{InfoLevel, Diagnostic, PunybufErrorIter},
		flattener::{
			PunybufType, PunybufCommand,
			PBField, PBEnumVariant, PBFieldFlag,
			PBTypeRef, PBCommandArg
		},
		lexer::{
			IncludeDisallowed, IncludeHandler, Span, Loc,
			LexerOutput, Lexer
		},
	};
}

use crate::{
	lexer::Lexer, parser::{Declaration, Parser},
	resolver::LayerResolver,
};

/// The parsed (but not yet validated) Punybuf definition
pub struct Parsed {
	declarations: Vec<Declaration>,
	warnings: Vec<PunybufError>,
	includes_common: bool,
	resolve_aliases: bool,
}

/// An interface to parsing Punybuf files.
pub struct PunybufParser;
impl PunybufParser {
	/// Parse the file located at `path`, honoring `include`s relative to that path
	pub fn parse_file<P: AsRef<Path>>(path: P) -> Result<Result<Parsed, PunybufError>, io::Error> {
		let (tokens, includes_common) = match files::tokens_from_file(path.as_ref()) {
			Ok(v) => match v {
				Ok(v) => v,
				Err(e) => return Ok(Err(e))
			}
			Err(e) => return Err(e)
		};

		let mut parser = Parser::new(&tokens);
		let declarations = match parser.parse() {
			Ok(v) => v,
			Err(e) => return Ok(Err(e))
		};

		let warnings = parser.take_warnings();

		Ok(Ok(Parsed {
			declarations, warnings,
			includes_common, resolve_aliases: true
		}))
	}
	/// Parse the contents of the string, without caring about where it
	/// came from. `include`s in the source code are not allowed,
	/// except for `include common`.
	pub fn parse_string(str: String) -> Result<Parsed, PunybufError> {
		Self::parse(str, "<source>".into(), &mut advanced::IncludeDisallowed)
	}
	/// Parse with custom parameters. You most likely want to call either
	/// [`Self::parse_file`] or [`Self::parse_string`].
	/// 
	/// When the `include` keyword is
	/// encountered, the [`advanced::IncludeHandler::handle_include`] method
	/// will be called. If you do not wish to handle `include`s, pass
	/// [`advanced::IncludeDisallowed`] as the `include_handler`.
	/// The `file_name` parameter is needed only for diagnostics.
	pub fn parse(
		contents: String, file_name: String,
		include_handler: &mut impl advanced::IncludeHandler
	)
		-> Result<Parsed, PunybufError>
	{
		let mut lexer = Lexer::new(contents, file_name, include_handler);
		let tokens = lexer.lex()?;
		let mut parser = Parser::new(&tokens);
		let declarations = parser.parse()?;
		let warnings = parser.take_warnings();
		Ok(Parsed {
			declarations, warnings,
			includes_common: lexer.includes_common,
			resolve_aliases: true
		})
	}
}

impl Parsed {
	/// Whether the definition contains an `include common` somewhere.
	pub fn includes_common(&self) -> bool {
		self.includes_common
	}
	/// Whether the aliases marked with `@resolve` should be resolved
	/// 
	/// Default: true
	pub fn resolve_aliases(mut self, resolve_aliases: bool) -> Self {
		self.resolve_aliases = resolve_aliases;
		self
	}
	/// Get the warnings generated during parsing.
	pub fn warnings(&self) -> impl Iterator<Item = &PunybufError> {
		self.warnings.iter()
	}
	/// Resolve and validate the definition
	pub fn resolve(self) -> Result<PunybufDefinition, PunybufError> {
		let mut definition = flattener::flatten(self.declarations, self.includes_common)?;
		definition.validate()?;
		LayerResolver::new(self.resolve_aliases).resolve(&mut definition);
		Ok(definition)
	}
}