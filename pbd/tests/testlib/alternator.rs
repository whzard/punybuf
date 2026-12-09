#[allow(deprecated)]
use std::{hash::{Hasher, SipHasher}, ops::Index};

use json::JsonValue;

// TODO: abstract away all the JSON IR handling so the codegens
// can focus only on generating code

const TEST_NUMS: &[u8] = &[
	0, 32, 64, 127
];
const TEST_FLOATS: &[f32] = &[
	0., 1., 123., -225., 0.6767,
	3.14159265, -0.98112,
];

const TEST_UINTS: &[u64] = &[
	0, 32, 64, 127, 128, 129,
	16511, 16512, 16513,
	2113663, 2113664, 2113665,
	68721590399, 68721590400, 68721590401,
	1152921573328437375
];

const TEST_STRINGS: &[&str] = &[
	"Hello, world!", "Witaj, świecie",
	"Привіт, світ", "你好世界",
	"ಹಲೋ ವರ್ಲ್ಡ್", "emoji \u{2764} \u{1F63A}"
];

/// Used to keep test results deterministic per file.
/// Will alternate between different values for strings, numbers, bytes
/// and so on
pub struct Alternator {
	// The deprecated SipHasher is used here because it allows us
	// to output deterministic but random-looking output
	#[allow(deprecated)]
	hasher: SipHasher
}

use crate::*;

#[allow(deprecated)]
impl Alternator {
	pub fn new() -> Self {
		Self {
			hasher: SipHasher::new_with_keys(24, 42),
		}
	}
	pub fn select_enum<'j>(&mut self, ty: &'j JsonValue, depth: usize) -> &'j JsonValue {
		let variants = ty.index("variants");
		let num_vars = variants.len();
		self.hasher.write(b"enum");
		let n = self.hasher.finish() as usize;
		// eprintln!("{num_vars} {ty}");
		let mut selected_variant = variants.index(n % num_vars);
		if depth >= 5 {
			let mut found = false;
			// Try to select a variant that doesn't go deeper
			for candidate in variants.members() {
				if candidate.index("value").is_null() {
					selected_variant = candidate;
					found = true;
					break;
				}
			}
			if !found {
				// Try one that isn't circular (4th index is `is_circular`)
				for candidate in variants.members() {
					let value = candidate.index("value");
					if !value.index(4).as_bool()
							.is_some_and(|b| b) {
						selected_variant = candidate;
						found = true;
						break;
					}
				}
			}
			if !found {
				eprintln!(
					"{YELLOW}warning in test generation: \
					failed to select a variant of `{}` \
					that doesn't recurse.{NORMAL}",
					ty.index("name")
				)
			}
		}
		selected_variant
	}
	pub fn get_bool(&mut self) -> bool {
		self.hasher.write(b"boolean");
		let n = self.hasher.finish() as usize;
		if n % 2 == 0 {
			true
		} else {
			false				
		}
	}
	pub fn get_string(&mut self) -> &'static str {
		self.hasher.write(b"string");
		let n = self.hasher.finish() as usize;
		let string = TEST_STRINGS[n % TEST_STRINGS.len()];
		string
	}
	pub fn get_integer(&mut self) -> u8 {
		self.hasher.write(b"integer");
		let n = self.hasher.finish() as usize;
		let number = TEST_NUMS[n % TEST_NUMS.len()];
		number
	}
	pub fn get_float(&mut self) -> f32 {
		self.hasher.write(b"float");
		let n = self.hasher.finish() as usize;
		let float = TEST_FLOATS[n % TEST_FLOATS.len()];
		float
	}
	pub fn get_uint(&mut self) -> u64 {
		self.hasher.write(b"uint");
		let n = self.hasher.finish() as usize;
		let uint = TEST_UINTS[n % TEST_UINTS.len()];
		uint
	}
	/// Recursively resolves generic arguments `gens` of a reference by substituting them with
	/// `generic_params`. If possible, `current_args` are used to handle cases like
	/// `Something<N, Y> = Reference<N, Other<Y>>`, to replace the `<Y>` correctly with the
	/// value passed into `Something`
	pub fn resolve_generic_args(&self, gens: &JsonValue, current_args: Option<&JsonValue>, generic_params: &[String]) -> JsonValue {
		let mut result = JsonValue::Array(vec![]);
		for g in gens.members() {
			let name = g.index(0).as_str().expect("invalid Ref");
			let generic_args = g.index(2);

			let generic_args = self.resolve_generic_args(generic_args, current_args, generic_params);

			if let Some((index, ..)) = generic_params.iter()
				.enumerate()
				.find(|(_, p)| *p == name)
			{
				let mut reference = current_args.map(|args| args.index(index));
				if let Some(x) = reference && x.is_null() {
					reference = None;
				}
				match reference {
					Some(rf) => {
						result.push(rf.clone()).unwrap();
						// end early
						continue;
					}
					None => {}
				}
			}
			let mut clone = g.clone();
			// Insert our resolved generic args back
			clone[2] = generic_args;
			result.push(clone).unwrap();
		}
		result
	}
}