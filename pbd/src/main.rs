use clap::{arg, command, ArgAction};
use std::{
	fs::{self, File, read_to_string},
	io::Write,
	path::Path,
	process::exit,
};

mod files;

mod lexer;
use lexer::Span;

mod errors;
use errors::*;

mod parser;
use parser::Parser;

mod flattener;
use flattener::{flatten, PunybufDefinition};

mod validator;

mod resolver;
use resolver::LayerResolver;

mod converter;
use converter::ConvertJSON;

mod codegen;
use codegen::{RustCodegen, HTMLCodegen};

use crate::codegen::JavascriptCodegen;

mod binary_compat;

fn main() {
	let args = command!()
		.about("Generate code or IR from a Punybuf Definition file.")
		.arg(arg!(<INPUT> "The .pbd definition file").required(true))
		.arg(arg!(-q --quiet "Do not print JSON into stdout"))
		.arg(arg!(-l --loud "Do print JSON into stdout, overrides -q"))
		.arg(arg!(-W --"no-warn" "Silence warnings"))
		.arg(arg!(-o --out <OUT>
			"Output - only .rs, .json files supported. \
			Implies -q. Allows multiple occurrences."
		).action(ArgAction::Append))
		.arg(arg!(-c --compat <JSON>
			"Check binary compatibility with the previous version (json file). \
			Aborts if they are not compatible."
		))
		.arg(arg!(-d --"dry-run" "Do not write anything to the filesystem."))
		.arg(arg!(--verbose "Be verbose. Will print a lot of unnecessary things."))
		.arg(arg!(--"no-resolve" "Skip `@resolve`-ing aliases."))
		.arg(arg!(--"no-docs" "Do not generate doc-comments. Doesn't affect json."))
		.arg(arg!(--"rust:tokio"
			"Generate async rust code for tokio. Affects only `.rs` files from --out."
		))
		.arg(arg!(--"js:import"
			"Path or module name to import the common types from for `.js`. \
			Default: \"punybuf-common\""
		))
		.arg(arg!(--"html:template" <PATH>
			"Path to the template to be used to generate `.html` files."
		))
		.get_matches()
	;

	let file = args.get_one::<String>("INPUT").unwrap();
	let out = args.get_many::<String>("out").map(|x| x.collect::<Vec<_>>()).unwrap_or(vec![]);
	let quiet = (args.get_flag("quiet") || !out.is_empty()) && !args.get_flag("loud");
	let dry = args.get_flag("dry-run");
	let verbose = args.get_flag("verbose");
	let resolve = !args.get_flag("no-resolve");
	let docs = !args.get_flag("no-docs");
	let warn = !args.get_flag("no-warn");
	let check_binary = args.get_one::<String>("compat");

	macro_rules! verboseln {
		($($meow:expr),+) => {
			if verbose { eprintln!($($meow),+) }
		};
	}

	verboseln!("File: {file}");
	let result = (|| -> Result<(), String> {
		let (tokens, includes_common) = files::tokens_from_file(Path::new(file))
			.map_err(|e| e.to_string())?
			.map_err(|e| e.to_string())?;

		verboseln!("Tokens: {:#?}", tokens.tokens);

		let mut p = Parser::new(&tokens);
		let decls = p.parse().map_err(|e| e.to_string())?;
		verboseln!("Decls: {:#?}", decls);

		if warn {
			for warning in p.warnings() {
				eprintln!("{YELLOW}{BOLD}warning:{NORMAL} {warning}");
			}
		}

		let mut def: PunybufDefinition = flatten(decls, includes_common).map_err(|e| e.to_string())?;
		verboseln!("Definition: {:#?}", def);
		def.validate().map_err(|e| e.to_string())?;

		LayerResolver::new(resolve).resolve(&mut def);

		if let Some(compat) = check_binary {
			let json = read_to_string(compat).map_err(|e| e.to_string())?;
			let compat_errors = binary_compat::BinaryCompat::new(&json, &def)?
				.check().into_iter()
				.map(|mut e| {
					e.before_error.insert(0, diagnostic!(Warning,
						Span::impossible(),
						format!("\"{file}\" is not binary compatible with \"{compat}\":")
					));
					e.to_string()
				});
			let mut empty = true;
			for e in compat_errors {
				empty = false;
				eprintln!("{RED}{BOLD}error:{NORMAL} {e}");
			}
			if !empty {
				exit(1)
			}
		}

		for out_file in out {
			#[allow(unused_assignments)] // idk why it does that
			let mut file_type = "unknown";
			let generated = if out_file.ends_with(".rs") {
				file_type = "Rust";
				RustCodegen::new(&def)
					.use_tokio(args.get_flag("rust:tokio"))
					.generate_docs(docs)
					.loud(true)
					.codegen()

			} else if out_file.ends_with(".js") {
				file_type = "Javascript";
				JavascriptCodegen::new(&def)
					.import_path(args
							.get_one::<String>("js:import")
							.unwrap_or(&"punybuf-common".to_string()))
					.codegen()

			} else if out_file.ends_with(".json") {
				file_type = "JSON";
				def.to_json()

			} else if out_file.ends_with(".htm") || out_file.ends_with(".html") {
				file_type = "HTML";
				let template = if let Some(template_path) = args.get_one::<String>("html:template") {
					Some(fs::read_to_string(template_path).map_err(|e|
						format!("html: failed to read template {template_path}: {}", e.to_string())
					)?)
				} else {
					None
				};
				HTMLCodegen::new(&def, template.as_deref()).codegen()
				
			} else {
				return Err(format!(
					"can't output a file `{out_file}` - file type not supported\n  \
					perhaps you wanted to pipe the output from this command into another?"
				));
			};

			if dry {
				eprintln!("would've written to the file: {BLUE}{BOLD}{out_file}{NORMAL}, but {RED}--dry-run{NORMAL} was specified");
				continue
			}

			let mut file = File::create(out_file).map_err(|e| e.to_string())?;
			file.write_all(generated.as_bytes()).map_err(|e| e.to_string())?;
			eprintln!("{GREEN}{BOLD}generated:{NORMAL} {out_file} {GRAY}({file_type}){NORMAL}");
		}

		if !quiet {
			println!("{}", def.to_json());
		}

		Ok(())
	})();

	if let Err(e) = result {
		eprintln!("{RED}{BOLD}error:{NORMAL} {e}");
		exit(1)
	}
}