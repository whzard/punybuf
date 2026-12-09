// Custom built harness to check the correctness of the compiled
// js code from pbd.

use std::{
	env, fmt::Write, fs::{self, canonicalize}, io, mem, ops::Index, panic::{self, catch_unwind}, path::Path, process::Command, sync::mpsc::sync_channel, thread::{self, Builder}, time::SystemTime
};

use json::JsonValue;
use punybuf::{ConvertJSON, JavascriptCodegen, PunybufParser};

mod testlib;
use testlib::{
	GRAY, GREEN, NORMAL, BOLD, YELLOW, RED,
	alternator::Alternator
};

#[derive(Debug)]
enum TestResult {
	Pass,
	Warning(String),
	Fail(String),
	#[allow(unused)]
	Skipped
}

// TODO: refactor these harnesses so that more code is reused.
// Currently too many of these just kind of do the same thing
fn main() -> Result<(), ()> {
	let mut skip = false;
	let var_skip = env::var("SKIP_CODEGEN").unwrap_or("0".into());
	let var_skip_js = env::var("SKIP_JS").unwrap_or("0".into());
	if var_skip == "1" || var_skip_js == "1" {
		skip = true;
	}

	match Command::new("node").arg("--version").spawn() {
		Err(e) => {
			if let io::ErrorKind::NotFound = e.kind() {
				eprintln!("{YELLOW}{BOLD}warn:{NORMAL} Node.js not found, can't test javascript.");
				skip = true;
			} else {
				eprintln!("{RED}{BOLD}error:{NORMAL} failed to check if Node.js is available: {e}");
			}
		}
		_ => {}
	}

	let input_test_files = fs::read_dir("tests_codegen/pbd")
		.expect("failed to read directory \"tests_codegen/pbd\"");

	let mut skipped: Vec<String> = vec![];

	let mut inputs = vec![];
	for file in input_test_files {
		let file = file.expect("failed to get directory entry");
			if let Some(ex) = file.path().extension() {
				if ex == "skip" || (skip && ex == "pbd") {
					skipped.push(
						file.path().file_prefix().unwrap()
							.to_string_lossy().into_owned()
					);
					continue;
				}
				if ex != "pbd" {
					continue;
				}
			} else {
				continue;
			}

		inputs.push(file.path());
	}

	let parallelism: usize = thread::available_parallelism()
		.unwrap_or(8.try_into().unwrap()).into();
	// let parallelism = 1;

	let (sender, receiver) = sync_channel::<(String, TestResult)>(16);

	let mut chunk_size = inputs.len() / parallelism;
	if chunk_size == 0 {
		chunk_size = 1;
	}
	for chunk in inputs.chunks(chunk_size) {
		let sender = sender.clone();
		let chunk = chunk.to_owned();
		Builder::new().name(format!("test.{:?}", chunk)).spawn(move || {
			for input in chunk {
				let name = input.file_prefix()
					.expect("invalid test file passed")
					.to_string_lossy().into_owned();

				panic::set_hook(Box::new(|_| {
					// don't print anything out
				}));
				let test_result = catch_unwind(|| {
					run_test(&name, input)
				});
				let test_result = match test_result {
					Err(panicked) => {
						if let Some(string) = panicked.downcast_ref::<String>() {
							TestResult::Fail(string.clone())
						} else if let Some(str) = panicked.downcast_ref::<&'static str>() {
							TestResult::Fail(str.to_string())
						} else {
							TestResult::Fail(format!("{panicked:?}"))
						}
					},
					Ok(test_result) => match test_result {
						None => TestResult::Pass,
						Some(warning) => TestResult::Warning(warning)
					},
				};
				let test_result_string = match test_result {
					TestResult::Pass => "pass",
					TestResult::Warning(_) => "pass + warn",
					TestResult::Fail(_) => "fail",
					TestResult::Skipped => "skip",
				};
				if let Err(..) = sender.send((name.clone(), test_result)) {
					// The listener closed, we don't need it anymore
					eprintln!("failed to send back test result for {name}: {test_result_string}");
					return;
				}
			}
		}).expect("failed to launch thread");
	}

	// Drop the sender so that the iterator can finish
	drop(sender);

	let mut pass_count = 0;
	let mut fail_count = 0;
	let mut skip_count = skipped.len();

	for test_name in skipped {
		println!("{test_name} - {GRAY}skipped{NORMAL}");
	}

	// TODO: collect results and report later for better UX
	for (test_name, result) in receiver.iter() {
		println!("{test_name} - {}", match &result {
			TestResult::Pass => format!("{BOLD}{GREEN}pass{NORMAL}"),
			TestResult::Fail(error) => {
				let error = error.lines()
					.map(|line| format!("\t{}\n", line))
					.fold(String::new(), |mut buf, s| {
						buf.push_str(&s);
						buf
					});
				format!("{BOLD}{RED}fail:{NORMAL}\n{error}\n--- end of output for {test_name} ---\n")
			},
			TestResult::Skipped => format!("{GRAY}skipped{NORMAL}"),
			TestResult::Warning(warning) => format!("{BOLD}{YELLOW}warning:{NORMAL}\n{warning}\n")
		});
		match result {
			TestResult::Pass | TestResult::Warning(_) => pass_count += 1,
			TestResult::Fail(_) => fail_count += 1, // TODO?: stop the output as soon as we fail
			TestResult::Skipped => skip_count += 1,
		}
	}
	println!();
	if fail_count > 0 {
		println!("{BOLD}test result: {RED}fail{NORMAL}.");
	} else {
		println!("{BOLD}test result: {GREEN}ok{NORMAL}.");
	}
	println!(
		"   {} total, \
		{}{pass_count} passed{NORMAL}, \
		{}{fail_count} failed{NORMAL}, \
		{GRAY}{skip_count} skipped{NORMAL} \
		\n",
		pass_count + fail_count + skip_count,
		if pass_count > 0 { GREEN } else { GRAY },
		if fail_count > 0 { RED } else { GRAY },
	);
	if fail_count > 0 {
		Err(())
	} else {
		Ok(())
	}
}

const IMPORT_PATH: &str = "../../../../lib/js/punybuf-common/src/index.js";
fn run_test(name: &str, file: impl AsRef<Path>) -> Option<String> {
	let parsed = PunybufParser::parse_file(&file)
		.expect("failed to read the input file")
		.expect("parse error in the input file");
	if !parsed.includes_common() {
		panic!("files that don't include common are not supported by the harness");
	}
	// TODO: don't hardcode this
	let def = parsed.resolve().expect("failed to resolve & validate the input");
	fs::create_dir_all(format!("tests_codegen/js/{name}"))
		.expect("failed to create dir /tests_codegen/js/{name-of-pbd}");

	// TODO: Don't parse JSON, instead use the public API of PunybufDefinition
	let converted = def.to_json();
	let value = json::parse(&converted).expect("invalid json produced lol");

	ensure_tests(name, value);

	let code = JavascriptCodegen::new(&def)
		.import_path(IMPORT_PATH)
		.codegen();
	fs::write(format!("tests_codegen/js/{name}/proto.js"), code)
		.expect("failed to write proto.js");

	let cargo_check = Command::new("node")
		.current_dir(
			canonicalize(format!("tests_codegen/js/{name}/"))
				.expect("failed to set environment for cargo")
		)
		.arg("test.js")
		.output()
		.expect("failed to spawn node");

	if !cargo_check.status.success() {
		let stdout = String::from_utf8_lossy(&cargo_check.stdout);
		let stderr = String::from_utf8_lossy(&cargo_check.stderr);
		panic!("node test failed: {stdout}\n--- stderr: {stderr}")
	}

	None
}

fn get_js_deser_generics(v: &JsonValue) -> String {
	let mut result = String::new();
	let generics = v.index("generic_params");
	for _ in generics.members() {
		result.push_str(", ");
		result.push_str("PBString");
	}
	result
}

fn get_js_name(v: &JsonValue) -> String {
	let name = v.index("name");
	let name = name.as_str().expect("invalid json (def.name)");
	let layer = v.index("layer").as_u32().expect("invalid json (def.layer)");
	let is_highest_layer = v.index("is_highest_layer").as_bool().unwrap_or(false);
	get_js_ref_name(name, layer, is_highest_layer)
}

fn get_js_ref_name(name: &str, layer: u32, is_highest_layer: bool) -> String {
	if is_in_common(name) {
		return name.into()
	}
	if is_highest_layer {
		format!("proto.{name}")
	} else {
		format!("proto.{name}_Layer{layer}")
	}
}

fn is_in_common(name: &str) -> bool {
	match name {
		"UInt" | "U8" | "U16" | "U32" | "I32" | "U64" | "I64" |
		"Bytes" | "Array" | "String" |
		"Done" | "Boolean" | "Optional" |
		"Map" | "KeyPair" => true,
		_ => false
	}
}

#[allow(unused)]
fn should_generate_tests(name: &str) -> bool {
	match name {
		"Done" | "Boolean" | "Optional" |
		"Map" | "KeyPair" => false,
		_ => true
	}
}

/// This isn't bulletproof, I'm sure there will be a test scenario
/// where it completely fails because of some random Rust requirement
/// (god please no lifetimes), but oh well
fn ensure_tests(name: &str, definition: JsonValue) {
	let mut main = String::new();
	let date = SystemTime::now();
	let date = date.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
	writeln!(main, "// date = {date}").unwrap();
	writeln!(main, "// This file was automatically generated by the JS test").unwrap();
	writeln!(main, "// harness. Refer to /pbd/tests/js.rs for this.").unwrap();
	writeln!(main).unwrap();
	writeln!(main, "import {{").unwrap();
	writeln!(main, "  ArrayBufferSerializer, ArrayBufferDeserializer,").unwrap();
	writeln!(main, "  UInt, U8, U16, U32, I32, U64, I64,").unwrap();
	writeln!(main, "  F32, F64, PBString, PBBytes, PBArray, Optional,").unwrap();
	writeln!(main, "  PBBoolean, PBMap, KeyPair, Done").unwrap();
	writeln!(main, "}} from \"{IMPORT_PATH}\";").unwrap();
	writeln!(main).unwrap();
	writeln!(main, "import * as proto from \"./proto.js\";").unwrap();
	writeln!(main).unwrap();
	writeln!(main, "import assert from \"node:assert\";").unwrap();
	writeln!(main, "import {{ describe, it }} from \"node:test\";").unwrap();
	writeln!(main).unwrap();
	writeln!(main, "const TE = new TextEncoder();").unwrap();
	writeln!(main).unwrap();
	writeln!(main).unwrap();
	let mut alternator = JsAlternator::new(&definition);
	let types = definition.index("types");
	for ty in types.members() {
		if ty.index("is").as_str().unwrap_or_default() == "alias" ||
			ty.index("attrs").has_key("@builtin") ||
			!should_generate_tests(ty.index("name")
				.as_str().unwrap_or_default())
		{
			continue;
		}

		// TODO: check all possible enum variants instead of
		// basically randomly picking one

		writeln!(main, "describe('type {}', () => {{", get_js_name(ty)).unwrap();
		writeln!(main, "  it('consistent serialization', () => {{").unwrap();
		writeln!(main, "    let ser = new ArrayBufferSerializer();").unwrap();
		write!  (main, "    let thing = ").unwrap();
		alternator.write_type_from_decl(&mut main, ty);
		writeln!(main, ";").unwrap();
		writeln!(main, "    thing.serialize(ser);").unwrap();
		writeln!(main, "    let buf = ser.finish();").unwrap();
		writeln!(main, "    let des = new ArrayBufferDeserializer(buf);").unwrap();
		writeln!(
			main,
			"    let gotten = {}.deserialize(des{});",
			get_js_name(ty),
			get_js_deser_generics(ty)
		).unwrap();
		writeln!(main, r#"    assert.deepStrictEqual(gotten, thing, "values don't match");"#).unwrap();
		writeln!(main, r#"    assert.strictEqual(buf.byteLength, des.getOffset(), "extra bytes");"#).unwrap();
		writeln!(main, "  }});").unwrap(); // it
		writeln!(main, "}});").unwrap(); // describe
	}
	// TODO: generate tests for commands

	fs::write(format!("tests_codegen/js/{name}/test.js"), main)
		.expect("failed to write main.rs");
}

/// Used to keep test results deterministic per file.
/// Will alternate between different values for strings, numbers, bytes
/// and so on
struct JsAlternator<'a> {
	definition: &'a JsonValue,
	generic_args: Option<JsonValue>,
	generic_params: Vec<String>,
	/// This is needed in order to have deep nested structures
	/// without crashing the process.
	depth: usize,
	inner: Alternator
}

impl<'a> JsAlternator<'a> {
	fn new(definition: &'a JsonValue) -> Self {
		Self {
			definition,
			generic_args: None,
			generic_params: Vec::new(),
			depth: 0,
			inner: Alternator::new()
		}
	}
	fn write_type_from_decl(&mut self, w: &mut String, ty: &JsonValue) {
		if ty.index("is").as_str().unwrap_or_default() != "alias" {
			write!(w, "new {}", get_js_name(ty)).unwrap();
		}
		let mut saved_gen_params = Vec::new();
		for param in ty.index("generic_params").members() {
			saved_gen_params.push(param.as_str().expect("invalid json (gen)").to_owned());
		}
		mem::swap(&mut saved_gen_params, &mut self.generic_params);
		match ty.index("is").as_str().unwrap_or_default() {
			"struct" => {
				self.write_struct(w, ty);
			}
			"enum" => {
				self.write_enum(w, ty);
			}
			"alias" => {
				// TODO: current impl does not test aliases and
				// instead resolves them
				let rf = ty.index("alias");
				self.write_ref(w, rf);
			}
			_ => {
				panic!("invalid json (is)");
			}
		}
		self.generic_params = saved_gen_params;
	}
	fn write_enum(&mut self, mut w: &mut String, ty: &JsonValue) {
		let selected_variant = self.inner.select_enum(ty, self.depth);
		let value = selected_variant.index("value");
		write!(
			&mut w, ".{}(",
			selected_variant.index("name").as_str().expect("variant name")
		).unwrap();
		if !value.is_null() {
			self.depth += 1;
			self.write_ref(w, value);
			self.depth -= 1;
		}
		write!(&mut w, ")").unwrap();
	}
	fn write_struct(&mut self, mut w: &mut String, ty: &JsonValue) {
		let fields = ty.index("fields");
		write!(w, "({{ ").unwrap();
		for field in fields.members() {
			let flags = field.index("flags");
			if flags.is_array() {
				let mut flag_set = true;
				let mut flag_val_set = true;
				for flag in flags.members() {
					write!(w, "{}: ", flag.index("name").as_str().unwrap()).unwrap();
					if flag.index("value").is_null() {
						write!(&mut w, "{}, ", flag_set).unwrap();
						flag_set = !flag_set;
					} else {
						if flag_val_set && self.depth <= 5 {
							write!(&mut w, "(").unwrap();
							self.depth += 1;
							self.write_ref(&mut w, flag.index("value"));
							self.depth -= 1;
							write!(&mut w, "), ").unwrap();
						} else {
							// Theoretically, rust might be unable to
							// figure the type of Option
							write!(&mut w, "undefined, ").unwrap();
						}
						flag_val_set = !flag_val_set;
					}
				}
				continue;
			}
			write!(w, "{}: ", field.index("name").as_str().unwrap()).unwrap();
			self.write_ref(&mut w, field.index("value"));
			write!(w, ", ").unwrap();
		}
		write!(w, "}})").unwrap();
	}
	fn write_builtin_ref(
		&mut self, mut w: &mut String,
		name: &str, layer: u32, is_highest_layer: bool
	) -> bool {
		// eprintln!("builtin {name}");
		if layer != 0 || !is_highest_layer {
			return false;
		}
		match name {
			"String" => {
				write!(&mut w, r#"PBString.from("{}")"#, self.inner.get_string()).unwrap();
				true
			}
			"UInt" => {
				write!(&mut w, r#"UInt.from({}n)"#, self.inner.get_uint()).unwrap();
				true
			}
			"Bytes" => {
				write!(&mut w, r#"PBBytes.from(TE.encode("{}"))"#, self.inner.get_string()).unwrap();
				true
			}
			"U32" | "U16" | "U8" | "I32" => {
				write!(&mut w, r#"{name}.from({})"#, self.inner.get_integer()).unwrap();
				true
			}
			"U64" | "I64" => {
				write!(&mut w, r#"{name}.from({}n)"#, self.inner.get_integer()).unwrap();
				true
			}
			"F32" | "F64" => {
				let gotten = self.inner.get_float();
				if gotten.fract() == 0. {
					write!(&mut w, r#"{name}.from({}.0)"#, gotten).unwrap();
				} else {
					write!(&mut w, r#"{name}.from({})"#, gotten).unwrap();
				}
				true
			}
			"Array" => {
				if self.depth >= 5 {
					write!(&mut w, r#"new PBArray([])"#).unwrap();
					return true;
				}
				write!(&mut w, r#"new PBArray(["#).unwrap();
				let generic_args = self.generic_args.clone().unwrap();
				for _ in 0..3 {
					self.depth += 1;
					self.write_ref(&mut w, &generic_args.index(0));
					self.depth -= 1;
					write!(&mut w, ", ").unwrap();
				}
				write!(&mut w, r#"])"#).unwrap();
				true
			}
			"Map" => {
				if self.depth >= 5 {
					write!(&mut w, r#"new PBMap([])"#).unwrap();
					return true;
				}
				write!(&mut w, r#"new PBMap(["#).unwrap();
				let generic_args = self.generic_args.clone().unwrap();
				for _ in 0..3 {
					write!(&mut w, r#"new KeyPair({{ key: "#).unwrap();
					self.depth += 1;
					self.write_ref(&mut w, &generic_args.index(0));
					write!(&mut w, ", value: ").unwrap();
					self.write_ref(&mut w, &generic_args.index(1));
					self.depth -= 1;
					write!(&mut w, "}}), ").unwrap();
				}
				write!(&mut w, r#"])"#).unwrap();
				true
			}
			"Boolean" => {
				if self.inner.get_bool() {
					write!(&mut w, r#"new PBBoolean.True()"#).unwrap();

				} else {
					write!(&mut w, r#"new PBBoolean.False()"#).unwrap();					
				}
				true
			}
			"Done" => {
				write!(&mut w, r#"new Done()"#).unwrap();
				true
			}
			_ => false
		}
	}
	fn write_ref(&mut self, mut w: &mut String, rf: &JsonValue) {
		// eprintln!("rf {rf}");
		let name = rf.index(0).as_str().expect("invalid Ref");
		let layer = rf.index(1).as_u32().unwrap_or(0);
		let generic_args = rf.index(2);
		let is_highest_layer = rf.index(3).as_bool().unwrap_or(true);

		let mut saved_generic_args = Some(self.inner.resolve_generic_args(
			generic_args,
			self.generic_args.as_ref(),
			&self.generic_params
		));
		mem::swap(&mut saved_generic_args, &mut self.generic_args);

		// we are generic
		if let Some((index, ..)) = self.generic_params.iter()
			.enumerate()
			.find(|(_, p)| *p == name)
		{
			let mut reference = saved_generic_args.as_ref().map(|args| args.index(index));
			if let Some(x) = reference && x.is_null() {
				reference = None;
			}
			match reference {
				Some(rf) => {
					// eprintln!("got ref at {index}: {rf}");
					self.write_ref(&mut w, rf);
					mem::swap(&mut saved_generic_args, &mut self.generic_args);
					return;
				}
				None => {
					// For now, replace unknown generics with strings
					write!(&mut w, r#"PBString.from("{}")"#, self.inner.get_string()).unwrap();
					self.generic_args = saved_generic_args;
					return;
				}
			}
		}
		// eprintln!("/parsing gen args");

		if self.write_builtin_ref(&mut w, name, layer, is_highest_layer) {
			mem::swap(&mut saved_generic_args, &mut self.generic_args);
			return;
		}

		let rs_name = get_js_ref_name(name, layer, is_highest_layer);
		let typedef = self.definition.index("types")
			.members()
			.find(|ty| get_js_name(ty) == rs_name)
			.expect("cannot find type");
		self.write_type_from_decl(w, typedef);
		// FIXME: I'm not sure if this will work, it might be impossible
		// to resolve multiple levels of references
		self.generic_args = saved_generic_args;
	}
}