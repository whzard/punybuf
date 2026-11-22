use std::collections::{HashMap, HashSet};

use crate::{errors::{BOLD, NORMAL, YELLOW}, flattener::{
	PBCommandArg, PBCommandDef, PBEnumVariant, PBField,
	PBTypeDef, PBTypeRef, PunybufDefinition,
}};

/// Rust code generator
pub struct RustCodegen<'def> {
	use_tokio: bool,
	uses_common: bool,
	gen_docs: bool,
	loud: bool,
	
	buffer: String,
	def: &'def PunybufDefinition,
	lifetime: &'static str,
}

macro_rules! appendf {
	($s:ident, $x:literal, $($rpt:expr),*) => {
		$s.buffer.push_str(&format!($x, $($rpt),*))
	};
	($s:ident, $x:literal) => {
		$s.buffer.push_str(&format!($x))
	};
}

fn deserialize_suffix(owned: bool, is_async: bool) -> &'static str {
	if is_async {
		"_async"
	} else if owned {
		"_owned"
	} else {
		""
	}
}

fn is_in_common(name: &str) -> bool {
	match name {
		"Map" | "KeyPair" | "Optional" | "Boolean" | "Done" => true,
		_ => false
	}
}

impl<'def> RustCodegen<'def> {
	/// Create new codegen. To generate the output code,
	/// use [`Self::codegen`]. Options can be set by using
	/// other methods.
	pub fn new(def: &'def PunybufDefinition) -> Self {
		Self {
			use_tokio: false,
			uses_common: true,
			loud: false,
			gen_docs: false,
			buffer: String::new(),
			def,
			lifetime: "'x"
		}
	}
	/// Whether we should generate async definitions
	/// using tokio.
	///
	/// Default: false
	pub fn use_tokio(mut self, use_tokio: bool) -> Self {
		self.use_tokio = use_tokio;
		self
	}
	/// Whether we should generate documentation comments
	/// in the Rust source code.
	///
	/// Default: false
	pub fn generate_docs(mut self, gen_docs: bool) -> Self {
		self.gen_docs = gen_docs;
		self
	}
	/// Whether we should emit warnings to the console.
	///
	/// Default: false
	pub fn loud(mut self, loud: bool) -> Self {
		self.loud = loud;
		self
	}
	fn gen_lifetime_generics_if(&self, condition: bool) -> String {
		if condition {
			format!("<{}>", self.lifetime)
		} else {
			"".into()
		}
	}
	fn gen_lifetime_if(&self, condition: bool, comma: bool) -> String {
		if condition && comma {
			format!("{}, ", self.lifetime)
		} else if condition {
			format!("{}", self.lifetime)
		} else {
			"".into()
		}
	}
	// TODO: cache this, maybe?
	fn needs_lifetime_with_context(
		&self, name: &str, layer: u32,
		generics: &Vec<PBTypeRef>,
		path: &mut HashSet<(String, u32)>
	) -> bool {
		if !path.insert((name.into(), layer)) {
			return false;
		};

		for g in generics {
			if !g.is_global {
				continue;
			}

			let path_elem = (g.reference.clone(), g.resolved_layer.expect(
				&format!("layer of {} not resolved", g.reference)
			));
			if self.needs_lifetime_with_context(
				&g.reference,
				g.resolved_layer.expect("bad state: layer not resolved"),
				&g.generics,
				path
			) {
				return true;
			}
			path.remove(&path_elem);
		}

		let typdef = self.def.types.iter().find(|t| {
			t.get_name().0 == name &&
			t.get_layer() == &layer
		}).expect("bad state: unknown type referenced");
		if typdef.get_attrs().contains_key("@rust:needs_lifetime") {
			return true;
		}
		match typdef {
			PBTypeDef::Struct { fields, .. } => {
				for field in fields {
					if !field.value.is_global {
						continue;
					}
					let path_elem = (field.value.reference.clone(), field.value.resolved_layer.expect(
						&format!("layer of {} not resolved", field.name)
					));
					if path.contains(&path_elem) {
						continue;
					}
					let result = self.needs_lifetime_with_context(
						&field.value.reference,
						field.value.resolved_layer.expect("bad state: layer not resolved"),
						&field.value.generics,
						path
					);
					path.remove(&path_elem);
					if result { return true }
					let Some(flags) = &field.flags else { continue };
					for flag in flags {
						let Some(value) = &flag.value else { continue };
						if !value.is_global {
							continue;
						}
						let path_elem = (value.reference.clone(), value.resolved_layer.unwrap());
						if path.contains(&path_elem) {
							continue;
						}
						let result = self.needs_lifetime_with_context(
							&value.reference,
							value.resolved_layer.expect("bad state: layer not resolved"),
							&value.generics,
							path
						);
						path.remove(&path_elem);
						if result { return true }
					}
				}
			}
			PBTypeDef::Enum { variants, .. } => {
				for variant in variants {
					let Some(value) = &variant.value else { continue };
					if !value.is_global {
						continue;
					}
					let path_elem = (value.reference.clone(), value.resolved_layer.unwrap());
					if path.contains(&path_elem) {
						continue;
					}
					let result = self.needs_lifetime_with_context(
						&value.reference,
						value.resolved_layer.expect("bad state: layer not resolved"),
						&value.generics,
						path
					);
					path.remove(&path_elem);
					if result { return true }
				}
			}
			PBTypeDef::Alias { alias, .. } => {
				if !alias.is_global {
					return false;
				}
				let path_elem = (alias.reference.clone(), alias.resolved_layer.unwrap());
				if path.contains(&path_elem) {
					return false;
				}
				let result = self.needs_lifetime_with_context(
					&alias.reference,
					alias.resolved_layer.expect("bad state: layer not resolved"),
					&alias.generics,
					path
				);
				path.remove(&path_elem);
				return result;
			}
		}
		false
	}
	fn needs_lifetime_ref(&self, refr: &PBTypeRef) -> bool {
		if refr.reference == "Void" || !refr.is_global {
			return false
		}

		let mut path = HashSet::new();
		self.needs_lifetime_with_context(
			&refr.reference,
			refr.resolved_layer.expect(
				&format!("bad state: layer of {} not resolved", &refr.reference)
			),
			&refr.generics, &mut path
		)
	}
	/// Ignores whether any generics need the lifetime
	fn needs_lifetime_standalone_ref(&self, refr: &PBTypeRef) -> bool {
		if refr.reference == "Void" || !refr.is_global {
			return false
		}
		// We are deliberately ignoring the generic arguments
		// of our reference because lifetime argument would
		// appear inside those arguments if we needed them
		self.needs_lifetime(
			&refr.reference,
			refr.resolved_layer.expect(&format!("bad state: layer of {} not resolved", refr.reference))
		)
	}
	fn needs_lifetime(&self, name: &str, layer: u32) -> bool {
		let mut path = HashSet::new();
		self.needs_lifetime_with_context(name, layer, &Vec::new(), &mut path)
	}
	/// Remnant from a previous version, always
	/// returns `"fn"`.
	fn get_fn(&self) -> &str {
		if false {
			"async fn"
		} else {
			"fn"
		}
	}
	/// Remnant from a previous version, always
	/// returns `"io::Write"`.
	fn write(&self) -> &str {
		if false {
			"AsyncWriteExt + Unpin + Send"
		} else {
			"io::Write"
		}
	}
	/// Always returns `"AsyncWriteExt + Unpin + Send"`.
	fn write_async(&self) -> &str {
		"AsyncWriteExt + Unpin + Send"
	}
	/// Remnant from a previous version, always
	/// returns `"io::Read"`.
	fn read(&self) -> &str {
		if false {
			"AsyncReadExt + Unpin + Send"
		} else {
			"io::Read"
		}
	}
	/// Always returns `"AsyncReadExt + Unpin + Send"`
	fn read_async(&self) -> &str {
		"AsyncReadExt + Unpin + Send"
	}
	/// Remnant from a previous version, always
	/// returns `"read_exact({})?"`.
	fn read_exact(&self, arg: &str) -> String {
		if false {
			format!("read_exact({}).await?", arg)
		} else {
			format!("read_exact({})?", arg)
		}
	}
	/// Always returns `"read_exact({}).await?"`.
	fn read_exact_async(&self, arg: &str) -> String {
		format!("read_exact({}).await?", arg)
	}
	/* /// Gets a fully qualified reference name
	fn get_ref(&self, refr: &PBTypeRef) -> String {
		if self.uses_common {
			match refr.reference.as_str() {
				s @ (
					"U8" | "U16" | "U32" | "U64" | "I32" | "I64" | "F32" | "F64"
				) => return s.to_ascii_lowercase(),
				s @ (
					"String" | "Bytes" | "UInt"
				) => return s.to_string(),
				"Array" => return "Vec".to_string(),
				_ => {}
			}
		}
		if refr.is_highest_layer || refr.resolved_layer.is_none() {
			refr.reference.clone()
		} else {
			format!("{}Layer{}", refr.reference, refr.resolved_layer.unwrap())
		}
	} */
	/// Generates a reference, including generics & boxing
	fn gen_reference(&self, refr: &PBTypeRef, turbofish: bool) -> String {
		self.gen_reference_maybe_box(refr, turbofish, true)
	}
	// We still kind of box too much, especially if we can't tell whether
	// the surrounding type is part of a Vec, like Map<K, V> = Array<KeyPair<K, V>>.
	// This has an impact on ser/deser performance because of indirection. However,
	// tracking which types depend on which should be left to the resolver, and the
	// `is_circular` parameter currently is true for ANY circular reference even if
	// it would be "handled" in the parent type.
	fn gen_reference_maybe_box(&self, refr: &PBTypeRef, turbofish: bool, boxed: bool) -> String {
		macro_rules! should_box {
			() => { boxed && refr.is_circular }
		}
		if self.uses_common {
			match refr.reference.as_str() {
				s @ (
					"U8" | "U16" | "U32" | "U64" | "I32" | "I64" | "F32" | "F64"
				) => return s.to_ascii_lowercase(),
				s @ "UInt" => return s.to_string(),
				"Boolean" => return "bool".to_string(),
				"Bytes" => {
					return if turbofish {
						format!("Bytes::<{}>", self.lifetime)
					} else {
						format!("Bytes<{}>", self.lifetime)
					};
				}
				"String" => {
					return if turbofish {
						format!("Cow::<{}, str>", self.lifetime)
					} else {
						format!("Cow<{}, str>", self.lifetime)
					};
				}
				_ => {}
			}
		}
		// Whether this type is already boxed, like inside `Array` or `Map`.
		let mut already_boxed = false;
		let mut result = if self.uses_common && refr.reference == "Array" {
			already_boxed = true;
			"Vec".to_string()
		} else if self.uses_common && refr.reference == "Optional" {
			already_boxed = true;
			"Option".to_string()
		} else if refr.is_highest_layer || refr.resolved_layer.is_none() {
			refr.reference.clone()
		} else {
			format!("{}Layer{}", refr.reference, refr.resolved_layer.unwrap())
		};
		if self.uses_common && refr.reference == "Map" {
			already_boxed = true;
		}
		if should_box!() {
			if turbofish {
				result.insert_str(0, "Box::<");
			} else {
				result.insert_str(0, "Box<");
			}
		}
		// Generics get their own lifetime
		let needs_lifetime = self.needs_lifetime_standalone_ref(refr);
		if refr.generics.is_empty() && !needs_lifetime {
			if should_box!() {
				result.push('>');
			}
			return result;
		}

		if turbofish {
			result.push_str("::<");
		} else {
			result.push('<');
		}

		result.push_str(&self.gen_lifetime_if(needs_lifetime, !refr.generics.is_empty()));

		for (i, generics) in refr.generics.iter().enumerate() {
			if i != 0 {
				result.push_str(", ");
			}
			result.push_str(&self.gen_reference_maybe_box(
				generics, turbofish,
				!already_boxed && !should_box!()
			));
		}
		result.push('>');
		if should_box!() {
			result.push('>');
		}
		return result;
	}
	fn get_command_name(&self, cmd: &PBCommandDef) -> String {
		if cmd.is_highest_layer {
			cmd.name.clone()
		} else {
			format!("{}Layer{}", cmd.name, cmd.layer)
		}
	}
	fn gen_command_name(&self, cmd: &PBCommandDef) -> String {
		let needs_lifetime = self.command_needs_lifetime(cmd);
		if cmd.is_highest_layer && !needs_lifetime {
			cmd.name.clone()
		} else if cmd.is_highest_layer {
			format!("{}<{}>", cmd.name, self.lifetime)
		} else {
			format!("{}Layer{}{}", cmd.name, cmd.layer, self.gen_lifetime_generics_if(needs_lifetime))
		}
	}
	fn get_type_name(&self, tp: &PBTypeDef) -> String {
		let mut result = if tp.is_highest_layer() {
			tp.get_name().0.to_string()
		} else {
			format!("{}Layer{}", tp.get_name().0, tp.get_layer())
		};
		let needs_lifetime = self.needs_lifetime(tp.get_name().0, *tp.get_layer());
		if !tp.get_generics().0.is_empty() || needs_lifetime {
			let generics = tp.get_generics().0;
			result.push('<');
			result.push_str(&self.gen_lifetime_if(needs_lifetime, !generics.is_empty()));
			for (i, g) in generics.iter().enumerate() {
				if i != 0 {
					result.push_str(", ");
				}
				result.push_str(&g);
			}
			result.push('>');
		}
		result
	}
	/// Must not be used within async code
	fn get_type_impl_generics(&self, tp: &PBTypeDef) -> String {
		// we always need the lifetime here whether or not
		// the actual type needs it, since
		// we're referencing PBType and it always needs a
		// lifetime
		if tp.get_generics().0.is_empty() {
			self.gen_lifetime_generics_if(true)
		} else {
			let mut result = String::new();
			let generics = tp.get_generics().0;
			result.push('<');
			result.push_str(&self.gen_lifetime_if(true, !generics.is_empty()));
			for (i, g) in generics.iter().enumerate() {
				if i != 0 {
					result.push_str(", ");
				}
				result.push_str(&format!("{g}: PBType<'x>"));
			}
			result.push('>');
			result
		}
	}
	/// Must only be used within async code
	fn get_type_impl_generics_async(&self, tp: &PBTypeDef) -> String {
		let needs_lifetime = self.needs_lifetime(
			tp.get_name().0, *tp.get_layer()
		);
		if tp.get_generics().0.is_empty() {
			self.gen_lifetime_generics_if(needs_lifetime)
		} else {
			let mut result = String::new();
			let generics = tp.get_generics().0;
			result.push('<');
			result.push_str(&self.gen_lifetime_if(needs_lifetime, !generics.is_empty()));
			for (i, g) in generics.iter().enumerate() {
				if i != 0 {
					result.push_str(", ");
				}
				result.push_str(&format!("{g}: AsyncPBType"));
			}
			result.push('>');
			result
		}
	}
	fn gen_command_err(&self, cmd: &PBCommandDef) -> String {
		// All command errors have an `UnexpectedError(Cow<'x, str>)` variant,
		// so all of them need a lifetime
		if cmd.is_highest_layer {
			format!("{}Error{}", cmd.name, self.gen_lifetime_generics_if(true))
		} else {
			format!("{}Layer{}Error{}", cmd.name, cmd.layer, self.gen_lifetime_generics_if(true))
		}
	}
	fn get_command_err(&self, cmd: &PBCommandDef) -> String {
		if cmd.is_highest_layer {
			format!("{}Error", cmd.name)
		} else {
			format!("{}Layer{}Error", cmd.name, cmd.layer)
		}
	}
	fn command_needs_lifetime(&self, cmd: &PBCommandDef) -> bool {
		match &cmd.argument {
			PBCommandArg::None => false,
			PBCommandArg::Ref(refr) => self.needs_lifetime_ref(&refr),
			PBCommandArg::Struct { fields } => {
				fields.iter().any(|f| {
					self.needs_lifetime_ref(&f.value) ||
					f.flags.as_ref().is_some_and(|flags| {
						flags.iter().any(|flag| {
							flag.value.as_ref().is_some_and(|v|
								self.needs_lifetime_ref(v)
							)
						})
					})
				})
			},
		}
	}
	fn ref_has_circular(&self, rf: &PBTypeRef) -> bool {
		if rf.is_circular { return true }
		if rf.generics.iter().any(|g| self.ref_has_circular(g)) { return true }
		return false;
	}
	/// Does this type have circular references inside?
	/// This does not care about Vec<...>s because the Rust
	/// compiler will fail to construct the type
	fn has_circular(&self, tp: &PBTypeDef) -> bool {
		match tp {
			PBTypeDef::Struct  { fields, .. } => {
				for f in fields {
					if self.ref_has_circular(&f.value) {
						return true;
					}
					if let Some(flags) = &f.flags {
						for flag in flags {
							if flag.value.as_ref().is_some_and(|v| self.ref_has_circular(v)) {
								return true;
							}
						}
					}
				}
			},
			PBTypeDef::Enum  { variants, .. } => {
				for v in variants {
					if v.value.as_ref().is_some_and(|v| self.ref_has_circular(v)) {
						return true;
					}
				}
			},
			PBTypeDef::Alias  { alias, .. } => {
				if self.ref_has_circular(alias) {
					return true;
				}
			},
		}
		return false;
	}
	fn gen_derive(&mut self) {
		appendf!(self, "#[derive(Debug, Clone, PartialEq)]\n");
	}
	// TODO: this function is huge and unwieldy, split it up, possibly
	fn gen_command_enums(&mut self) {
		let needs_lifetime = self.def.commands.iter().any(|cmd| {
			self.command_needs_lifetime(cmd)
		});
		let ret_needs_lifetime = self.def.commands.iter().any(|cmd| {
			self.needs_lifetime_ref(&cmd.ret)
		});

		appendf!(self, "/// This is a protocol definition.\n");
		appendf!(self, "/// This type intentionally cannot be constructed.\n");
		appendf!(self, "pub enum Protocol {{}}\n\n");

		let lf = self.lifetime;
		self.lifetime = "'a";
		appendf!(self, "impl PBProtocol for Protocol {{\n");
		appendf!(self, "    type Commands<'a> = Command{};\n",
			self.gen_lifetime_generics_if(needs_lifetime));
		appendf!(self, "    type Returns<'a> = CommandReturn{};\n",
			self.gen_lifetime_generics_if(ret_needs_lifetime));
		appendf!(self, "    type Errors<'a> = CommandError<'a>;\n");
		appendf!(self, "}}\n\n"); // impl PBProtocol
		self.lifetime = lf;

		let lf = self.lifetime;
		self.lifetime = "'static";
		if self.use_tokio {
			appendf!(self, "impl AsyncPBProtocol for Protocol {{\n");
			appendf!(self, "    type AsyncCommands = Command{};\n",
				self.gen_lifetime_generics_if(needs_lifetime));
			appendf!(self, "    type AsyncReturns = CommandReturn{};\n",
				self.gen_lifetime_generics_if(ret_needs_lifetime));
			appendf!(self, "    type AsyncErrors = CommandError<'static>;\n");
			appendf!(self, "}}\n\n"); // impl AsyncPBProtocol
		}
		self.lifetime = lf;

		appendf!(self, "/// This enum contains all possible commands in the RPC definition.\n");
		self.gen_derive();
		appendf!(self, "pub enum Command{} {{\n", self.gen_lifetime_generics_if(needs_lifetime));
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self, "    {}({}),\n", self.get_command_name(cmd), self.gen_command_name(cmd));
		}
		appendf!(self, "}}\n"); // enum Command

		appendf!(self, "impl{} PBCommandSerialize for Command{} {{\n",
			self.gen_lifetime_generics_if(needs_lifetime),
			self.gen_lifetime_generics_if(needs_lifetime)
		);
		appendf!(self, "    fn id(&self) -> u32 {{\n");
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self, "            Self::{}(_) => {},\n", self.get_command_name(cmd), cmd.command_id);
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "    }}\n"); // fn id()

		appendf!(self, "    fn is_void(&self) -> bool {{\n");
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self, "            Self::{}(_) => {},\n", self.get_command_name(cmd), cmd.ret.reference == "Void");
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "    }}\n"); // fn is_void()

		appendf!(self, "    fn attributes(&self) -> &'static [(&'static str, Option<&'static str>)] {{\n");
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self, "            Self::{}(_) => {}::ATTRIBUTES,\n", self.get_command_name(cmd), self.get_command_name(cmd));
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "    }}\n"); // fn attributes()

		appendf!(self, "    fn required_capability(&self) -> Option<&'static str> {{\n");
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            Self::{}(_) => {}::REQUIRED_CAPABILITY,\n",
				self.get_command_name(cmd), self.get_command_name(cmd)
			);
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "    }}\n"); // fn required_capability()

		appendf!(self,
			"    {} serialize_self<R: {}>(&self, r: &mut R) -> Result<(), io::Error> {{\n",
			self.get_fn(), self.write()
		);
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            Self::{}(c) => c.serialize_self(r),\n",
				self.get_command_name(cmd)
			);
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "    }}\n"); // fn serialize_self()
		appendf!(self, "}}\n\n"); // impl PBCommandSerialize

		if self.use_tokio {
			appendf!(self, "impl{} AsyncPBCommandSerialize for Command{} {{\n",
				self.gen_lifetime_generics_if(needs_lifetime),
				self.gen_lifetime_generics_if(needs_lifetime)
			);
			appendf!(self, "    async fn serialize_self_async<R: {}>(&self, r: &mut R) -> Result<(), io::Error> {{\n", self.write_async());
			appendf!(self, "        match self {{\n");
			for cmd in &self.def.commands {
				if cmd.attrs.contains_key("@rust:ignore") {
					continue;
				}
				appendf!(self, "            Self::{}(c) => c.serialize_self_async(r).await,\n", self.get_command_name(cmd));
			}
			appendf!(self, "        }}\n"); // match
			appendf!(self, "    }}\n"); // fn serialize_self_async()
			appendf!(self, "}}\n\n"); // impl AsyncPBCommandSerialize
		}

		appendf!(self, "impl{} ProtocolCommands{} for Command{} {{\n\n",
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(needs_lifetime)
		);
		appendf!(self, "    fn deserialize_owned<R: {}>(r: &mut R) -> io::Result<Self> {{\n",
			self.read()
		);
		appendf!(self, "        let mut id = [0; 4];\n");
		appendf!(self, "        r.{};\n", self.read_exact("&mut id"));
		appendf!(self, "        let id = u32::from_be_bytes(id);\n");
		appendf!(self, "        Ok(match id {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            {} => Self::{}({}::deserialize_owned(r)?),\n",
				cmd.command_id, self.get_command_name(cmd), self.get_command_name(cmd)
			);
		}
		appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
		appendf!(self, "\n");
		appendf!(self, "        }})\n"); // match
		appendf!(self, "    }}\n"); // fn deserialize_owned
		appendf!(self, "    fn deserialize<'a: 'x>(r: &mut &'a [u8]) -> io::Result<Self> {{\n");
		appendf!(self, "        let (a, b) = r.split_at_checked(4)\n");
		appendf!(self, "            .ok_or(io::Error::new(io::ErrorKind::UnexpectedEof, \"buffer too small\"))?;\n");
		appendf!(self, "        let arr = a.try_into().unwrap(); // has to be 4 bytes\n");
		appendf!(self, "        let id = u32::from_be_bytes(arr);\n");
		appendf!(self, "        *r = b;\n");
		appendf!(self, "        Ok(match id {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            {} => Self::{}({}::deserialize_owned(r)?),\n",
				cmd.command_id, self.get_command_name(cmd), self.get_command_name(cmd)
			);
		}
		appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
		appendf!(self, "\n");
		appendf!(self, "        }})\n"); // match
		appendf!(self, "    }}\n"); // fn deserialize
		appendf!(self, "}}\n"); // impl ProtocolCommands

		if self.use_tokio {
			appendf!(self, "impl{} AsyncProtocolCommands for Command{} {{\n\n",
				self.gen_lifetime_generics_if(needs_lifetime),
				self.gen_lifetime_generics_if(needs_lifetime)
			);
			appendf!(self, "    async fn deserialize_async<R: {}>(r: &mut R) -> io::Result<Self> {{\n", self.read_async());
			appendf!(self, "        let mut id = [0; 4];\n");
			appendf!(self, "        r.{};\n", self.read_exact_async("&mut id"));
			appendf!(self, "        let id = u32::from_be_bytes(id);\n");
			appendf!(self, "        Ok(match id {{\n");
			for cmd in &self.def.commands {
				if cmd.attrs.contains_key("@rust:ignore") {
					continue;
				}
				appendf!(self,
					"            {} => Self::{}({}::deserialize_async(r).await?),\n",
					cmd.command_id, self.get_command_name(cmd), self.get_command_name(cmd)
				);
			}
			appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
			appendf!(self, "\n");
			appendf!(self, "        }})\n"); // match
			appendf!(self, "    }}\n"); // fn deserialize_async
			appendf!(self, "}}\n"); // AsyncProtocolCommands
		}

		// From traits:
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"impl{} TryFrom<Command{}> for {} {{\n",
				self.gen_lifetime_generics_if(needs_lifetime),
				self.gen_lifetime_generics_if(needs_lifetime),
				self.gen_command_name(cmd)
			);
			appendf!(self,
				"    /// The command contained in the enum is not the correct one.\n"
			);
			appendf!(self, "    type Error = ();\n\n");
			appendf!(self,
				"    fn try_from(value: Command{}) -> Result<Self, Self::Error> {{\n",
				self.gen_lifetime_generics_if(needs_lifetime)
			);
			appendf!(self, "        match value {{\n");
			appendf!(self,
				"            Command::{}(cmd) => Ok(cmd),\n",
				self.get_command_name(cmd)
			);
			appendf!(self, "            _ => Err(())\n");
			appendf!(self, "        }}\n"); // match
			appendf!(self, "    }}\n"); // fn try_from
			appendf!(self, "}}\n"); // TryFrom<Command>

			appendf!(self,
				"impl{} From<{}> for Command{} {{\n",
				self.gen_lifetime_generics_if(needs_lifetime),
				self.gen_command_name(cmd),
				self.gen_lifetime_generics_if(needs_lifetime)
			);
			appendf!(self,
				"    fn from(value: {}) -> Self {{\n",
				self.gen_command_name(cmd)
			);
			appendf!(self, "        Self::{}(value)\n", self.get_command_name(cmd));
			appendf!(self, "    }}\n"); // fn from
			appendf!(self, "}}\n"); // From<{}>
		}

		appendf!(self, "\n");
		appendf!(self, "/// This enum contains all possible command return types in the RPC definition.\n");
		self.gen_derive();
		appendf!(self, "pub enum CommandReturn{} {{\n", self.gen_lifetime_generics_if(ret_needs_lifetime));
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self, "    {}({}),\n", self.get_command_name(cmd), self.gen_reference(&cmd.ret, false));
		}
		appendf!(self, "}}\n"); // enum CommandReturn

		appendf!(self, "impl{} PBSerialize for CommandReturn{} {{\n",
			self.gen_lifetime_generics_if(ret_needs_lifetime),
			self.gen_lifetime_generics_if(ret_needs_lifetime)
		);

		appendf!(self, "    fn serialize<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n",
			self.write()
		);
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            Self::{}(c) => c.serialize(w)?,\n",
				self.get_command_name(cmd)
			);
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "        Ok(())\n");
		appendf!(self, "    }}\n"); // fn serialize
		appendf!(self, "}}\n"); // impl PBSerialize

		if self.use_tokio {
			appendf!(self, "impl{} AsyncPBSerialize for CommandReturn{} {{\n",
				self.gen_lifetime_generics_if(ret_needs_lifetime),
				self.gen_lifetime_generics_if(ret_needs_lifetime)
			);
			appendf!(self, "    async fn serialize_async<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.write_async());
			appendf!(self, "        match self {{\n");
			for cmd in &self.def.commands {
				if cmd.attrs.contains_key("@rust:ignore") {
					continue;
				}
				appendf!(self,
					"            Self::{}(c) => c.serialize_async(w).await?,\n",
					self.get_command_name(cmd)
				);
			}
			appendf!(self, "        }}\n"); // match
			appendf!(self, "        Ok(())\n");
			appendf!(self, "    }}\n"); // fn serialize_async
			appendf!(self, "}}\n"); // impl AsyncPBSerialize
		}

		appendf!(self, "impl{} ProtocolReturns{} for CommandReturn{} {{\n",
			// We always need the lifetime for the impl block, since
			// the `deserialize` method references them
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(ret_needs_lifetime)
		);
		appendf!(self, "    fn deserialize_owned<R: {}>(id: u32, r: &mut R) -> io::Result<Self> {{\n",
			self.read()
		);
		appendf!(self, "        Ok(match id {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            {} => Self::{}({}::deserialize_owned(r)?),\n",
				cmd.command_id, self.get_command_name(cmd),
				self.gen_reference(&cmd.ret, true)
			);
		}
		appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
		appendf!(self, "\n");
		appendf!(self, "        }})\n"); // match
		appendf!(self, "    }}\n"); // fn deserialize_owned

		appendf!(self, "    fn deserialize<'a: 'x>(id: u32, r: &mut &'a [u8]) -> io::Result<Self> {{\n");
		appendf!(self, "        Ok(match id {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            {} => Self::{}({}::deserialize(r)?),\n",
				cmd.command_id, self.get_command_name(cmd), self.gen_reference(&cmd.ret, true)
			);
		}
		appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
		appendf!(self, "\n");
		appendf!(self, "        }})\n"); // match
		appendf!(self, "    }}\n"); // fn deserialize

		appendf!(self, "    fn id(&self) -> u32 {{\n");
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            Self::{}(..) => {},\n",
				self.get_command_name(cmd), cmd.command_id
			);
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "    }}\n"); // fn id
		appendf!(self, "}}\n"); // impl ProtocolReturns

		if self.use_tokio {
			appendf!(self, "impl{} AsyncProtocolReturns for CommandReturn{} {{\n",
				self.gen_lifetime_generics_if(ret_needs_lifetime),
				self.gen_lifetime_generics_if(ret_needs_lifetime)
			);
			appendf!(self, "    async fn deserialize_async<R: {}>(id: u32, r: &mut R) -> io::Result<Self> {{\n", self.read_async());
			appendf!(self, "        Ok(match id {{\n");
			for cmd in &self.def.commands {
				if cmd.attrs.contains_key("@rust:ignore") {
					continue;
				}
				appendf!(self,
					"            {} => Self::{}({}::deserialize_async(r).await?),\n",
					cmd.command_id, self.get_command_name(cmd), self.gen_reference(&cmd.ret, true)
				);
			}
			appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
			appendf!(self, "\n");
			appendf!(self, "        }})\n"); // match
			appendf!(self, "    }}\n"); // fn deserialize_async
			appendf!(self, "}}\n"); // impl AsyncProtocolReturns
		}

		appendf!(self, "impl{} MatchID<Protocol> for CommandReturn{} {{\n",
			self.gen_lifetime_generics_if(ret_needs_lifetime),
			self.gen_lifetime_generics_if(ret_needs_lifetime));
		appendf!(self, "    fn match_id(&self, id: u32) -> bool {{\n");
		appendf!(self, "        self.id() == id\n"); // fn match_id
		appendf!(self, "    }}\n"); // fn match_id
		appendf!(self, "}}\n"); // impl MatchID

		// From traits:

		// Multiple command returns may have the same exact type.
		// We need to avoid duplicate implementations.
		let mut known_command_returns = HashMap::<&PBTypeRef, Vec<&PBCommandDef>>::new();
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			known_command_returns
				.entry(&cmd.ret)
				.and_modify(|e| {
					e.push(cmd);
				})
				.or_insert_with(|| {
					vec![cmd]
				})
			;
		}
		for (ret, cmds) in known_command_returns {
			appendf!(self,
				"impl{} TryFrom<CommandReturn{}> for {} {{\n",
				self.gen_lifetime_generics_if(ret_needs_lifetime),
				self.gen_lifetime_generics_if(ret_needs_lifetime),
				self.gen_reference(&ret, false)
			);
			appendf!(self,
				"    /// The return value contained in the enum is not from the correct command.\n"
			);
			appendf!(self, "    type Error = ();\n\n");
			appendf!(self,
				"    fn try_from(value: CommandReturn{}) -> Result<Self, Self::Error> {{\n",
				self.gen_lifetime_generics_if(ret_needs_lifetime)
			);
			appendf!(self, "        match value {{\n");
			for cmd in &cmds {
				appendf!(self,
					"            CommandReturn::{}(ret) => Ok(ret),\n",
					self.get_command_name(cmd)
				);
			}
			appendf!(self, "            _ => Err(())\n");
			appendf!(self, "        }}\n"); // match
			appendf!(self, "    }}\n"); // fn try_from
			appendf!(self, "}}\n"); // impl TryFrom<CommandReturn>

			appendf!(self, "impl{} MatchID<Protocol> for {} {{\n",
				self.gen_lifetime_generics_if(self.needs_lifetime_ref(&ret)),
				self.gen_reference(&ret, false));
			appendf!(self, "    fn match_id(&self, id: u32) -> bool {{\n");
			appendf!(self, "        match id {{\n");
			for cmd in &cmds {
				appendf!(self, "            {} => true,\n",
					cmd.command_id);
			}
			appendf!(self, "            _ => false\n");
			appendf!(self, "        }}\n"); // match
			appendf!(self, "    }}\n"); // fn match_id
			appendf!(self, "}}\n"); // impl MatchID
		}

		appendf!(self, "\n");
		appendf!(self, "/// This enum contains all possible command error types in the RPC definition.\n");
		self.gen_derive();
		appendf!(self, "pub enum CommandError{} {{\n", self.gen_lifetime_generics_if(true));
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self, "    {}({}),\n", self.get_command_name(cmd), self.gen_command_err(cmd));
		}
		appendf!(self, "}}\n"); // enum CommandError

		appendf!(self, "impl{} PBSerialize for CommandError{} {{\n",
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(true)
		);
		appendf!(self, "    fn serialize<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n",
			self.write()
		);
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            Self::{}(c) => c.serialize(w)?,\n",
				self.get_command_name(cmd)
			);
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "        Ok(())\n");
		appendf!(self, "    }}\n"); // fn serialize
		appendf!(self, "}}\n"); // impl PBSerialize

		if self.use_tokio {
			appendf!(self, "impl{} AsyncPBSerialize for CommandError{} {{\n",
				self.gen_lifetime_generics_if(true),
				self.gen_lifetime_generics_if(true)
			);
			appendf!(self, "    async fn serialize_async<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.write_async());
			appendf!(self, "        match self {{\n");
			for cmd in &self.def.commands {
				if cmd.attrs.contains_key("@rust:ignore") {
					continue;
				}
				appendf!(self,
					"            Self::{}(c) => c.serialize_async(w).await?,\n",
					self.get_command_name(cmd)
				);
			}
			appendf!(self, "        }}\n"); // match
			appendf!(self, "        Ok(())\n");
			appendf!(self, "    }}\n"); // fn serialize_async
			appendf!(self, "}}\n"); // impl AsyncPBSerialize
		}

		appendf!(self, "impl{} ProtocolErrors{} for CommandError{} {{\n",
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(true)
		);
		appendf!(self, "    fn deserialize_owned<R: {}>(id: u32, r: &mut R) -> io::Result<Self> {{\n",
			self.read()
		);
		appendf!(self, "        Ok(match id {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            {} => Self::{}({}::deserialize_owned(r)?),\n",
				cmd.command_id, self.get_command_name(cmd), self.get_command_err(cmd)
			);
		}
		appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
		appendf!(self, "\n");
		appendf!(self, "        }})\n"); // match
		appendf!(self, "    }}\n"); // fn deserialize_owned

		appendf!(self, "    fn deserialize<'a: 'x>(id: u32, r: &mut &'a [u8]) -> io::Result<Self> {{\n");
		appendf!(self, "        Ok(match id {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            {} => Self::{}({}::deserialize(r)?),\n",
				cmd.command_id, self.get_command_name(cmd), self.get_command_err(cmd)
			);
		}
		appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
		appendf!(self, "\n");
		appendf!(self, "        }})\n"); // match
		appendf!(self, "    }}\n"); // fn deserialize

		appendf!(self, "    fn id(&self) -> u32 {{\n");
		appendf!(self, "        match self {{\n");
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"            Self::{}(..) => {},\n",
				self.get_command_name(cmd), cmd.command_id
			);
		}
		appendf!(self, "        }}\n"); // match
		appendf!(self, "    }}\n"); // fn id
		appendf!(self, "}}\n"); // impl ProtocolErrors

		if self.use_tokio {
			appendf!(self, "impl{} AsyncProtocolErrors for CommandError{} {{\n",
				self.gen_lifetime_generics_if(true),
				self.gen_lifetime_generics_if(true)
			);
			appendf!(self, "    async fn deserialize_async<R: {}>(id: u32, r: &mut R) -> io::Result<Self> {{\n", self.read_async());
			appendf!(self, "        Ok(match id {{\n");
			for cmd in &self.def.commands {
				if cmd.attrs.contains_key("@rust:ignore") {
					continue;
				}
				appendf!(self,
					"            {} => Self::{}({}::deserialize_async(r).await?),\n",
					cmd.command_id, self.get_command_name(cmd), self.get_command_err(cmd)
				);
			}
			appendf!(self, r#"            _ => Err(io::Error::other("Invalid or unsupported command ID"))?"#);
			appendf!(self, "\n");
			appendf!(self, "        }})\n"); // match
			appendf!(self, "    }}\n"); // fn deserialize_async
			appendf!(self, "}}\n"); // impl AsyncProtocolErrors
		}

		appendf!(self, "impl{} MatchID<Protocol> for CommandError{} {{\n",
			self.gen_lifetime_generics_if(true),
			self.gen_lifetime_generics_if(true));
		appendf!(self, "    fn match_id(&self, id: u32) -> bool {{\n");
		appendf!(self, "        self.id() == id\n"); // fn match_id
		appendf!(self, "    }}\n"); // fn match_id
		appendf!(self, "}}\n"); // impl MatchID

		// From traits:
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			appendf!(self,
				"impl{} TryFrom<CommandError{}> for {} {{\n",
				self.gen_lifetime_generics_if(true),
				self.gen_lifetime_generics_if(true),
				self.gen_command_err(cmd)
			);
			appendf!(self,
				"    /// The error value contained in the enum is not from the correct command.\n"
			);
			appendf!(self, "    type Error = ();\n\n");
			appendf!(self,
				"    fn try_from(value: CommandError{}) -> Result<Self, Self::Error> {{\n",
				self.gen_lifetime_generics_if(true)
			);
			appendf!(self, "        match value {{\n");
			appendf!(self,
				"            CommandError::{}(ret) => Ok(ret),\n",
				self.get_command_name(cmd)
			);
			appendf!(self, "            _ => Err(())\n");
			appendf!(self, "        }}\n"); // match
			appendf!(self, "    }}\n"); // fn try_from
			appendf!(self, "}}\n"); // impl TryFrom<CommandError>

			appendf!(self,
				"impl{} From<{}> for CommandError{} {{\n",
				self.gen_lifetime_generics_if(true),
				self.gen_command_err(cmd),
				self.gen_lifetime_generics_if(true)
			);
			appendf!(self,
				"    fn from(value: {}) -> Self {{\n",
				self.gen_command_err(cmd)
			);
			appendf!(self, "        Self::{}(value)\n", self.get_command_name(cmd));
			appendf!(self, "    }}\n"); // fn from
			appendf!(self, "}}\n"); // impl From<{}>

			appendf!(self, "impl{} MatchID<Protocol> for {} {{\n",
				self.gen_lifetime_generics_if(true),
				self.gen_command_err(&cmd));
			appendf!(self, "    fn match_id(&self, id: u32) -> bool {{\n");
			appendf!(self, "        id == {}\n", cmd.command_id);
			appendf!(self, "    }}\n"); // fn match_id
			appendf!(self, "}}\n"); // impl MatchID
		}
		appendf!(self, "\n");
	}
	fn gen_fields(&mut self, fields: &Vec<PBField>) {
		for field in fields {
			if let Some(flags) = &field.flags {
				for flag in flags {
					self.gen_doc(&flag.doc, 1);
					appendf!(self, "    pub {}: ", flag.name);
					if let Some(val) = &flag.value {
						appendf!(self, "Option<{}>,", self.gen_reference(val, false));
					} else {
						appendf!(self, "bool,");
					}
					appendf!(self, " // Flag of `{}`\n", field.name);
				}
			} else {
				// Flag fields are an implementation detail and we would like
				// to hide it (so that the struct is easily constructable)
				self.gen_doc(&field.doc, 1);
				appendf!(self, "    pub {}: {},\n", field.name, self.gen_reference(&field.value, false));
			}
		}
	}
	fn gen_variants(&mut self, variants: &Vec<PBEnumVariant>) {
		for variant in variants {
			self.gen_doc(&variant.doc, 1);
			appendf!(self, "    {}", variant.name);
			if let Some(val) = &variant.value {
				appendf!(self, "({})", self.gen_reference(val, false))
			}
			appendf!(self, ",\n")
		}
	}
	fn gen_serialize_fields(&mut self, fields: &Vec<PBField>, extensible: bool, is_async: bool) {
		macro_rules! maybe_await {
			() => { if is_async { ".await" } else { "" } }
		}
		macro_rules! suffix {
			() => { if is_async { "_async" } else { "" } }
		}
		let mut has_extensions = false;
		let mut has_extension_flags = false;
		for field in fields {
			if field.attrs.contains_key("@extension_flags") {
				has_extension_flags = true;
				continue;
			}
			if let Some(flags) = &field.flags {
				appendf!(self,
					"        // If you get an error here, this type doesn't support flags.\n"
				);
				appendf!(self,
					"        let mut flags: {} = 0.try_into().unwrap();\n",
					self.gen_reference(&field.value, false)
				);
				for (i, flag) in flags.iter().enumerate() {
					if flag.value.is_some() {
						appendf!(self, "        if self.{}.is_some() {{ flags |= 1 << {i} }}\n", flag.name);
					} else {
						appendf!(self, "        if self.{} {{ flags |= 1 << {i} }}\n", flag.name);
					}
				}
				appendf!(self, "        flags.serialize{}(w){}?;\n", suffix!(), maybe_await!());
				for flag in flags {
					if flag.value.is_none() { continue }
					if flag.attrs.contains_key("@extension") {
						has_extensions = true;
						continue;
					}

					appendf!(self, "        if let Some(ref v) = self.{} {{\n", flag.name);
					appendf!(self, "            v.serialize{}(w){}?;\n", suffix!(), maybe_await!());
					appendf!(self, "        }}\n");
				}
			} else {
				appendf!(self, "        self.{}.serialize{}(w){}?;\n", field.name, suffix!(), maybe_await!());
			}
		}
		if extensible && (has_extensions || has_extension_flags) {
			// TODO: this is currently a mess.
			appendf!(self, "        let real_w = w;\n");
			appendf!(self, "        let mut bytes = Vec::new();\n");
			appendf!(self, "        let w = &mut bytes;\n");
		}
		if extensible && has_extensions {
			// Probably better to do this with a temporary Vec
			for field in fields {
				let Some(flags) = &field.flags else { continue };
				for flag in flags {
					if flag.value.is_none() || !flag.attrs.contains_key("@extension") {
						continue;
					}

					appendf!(self, "        if let Some(ref v) = self.{} {{\n", flag.name);
					appendf!(self, "            v.serialize{}(w){}?;\n", suffix!(), maybe_await!());
					appendf!(self, "        }}\n");
				}
			}
		}
		if extensible && has_extension_flags {
			let extension_flags_field = fields.iter().find(
				|f| f.attrs.contains_key("@extension_flags")
			).expect("bad state: has_extension_flags, but no extension flags present");
			appendf!(self,
				"        // If you get an error here, this type doesn't support flags.\n"
			);
			appendf!(self,
				"        let mut flags: {} = 0.try_into().unwrap();\n",
				self.gen_reference(&extension_flags_field.value, false)
			);
			let flags = extension_flags_field.flags.as_ref()
				.expect("validator error: @extension_flags has no flags");
			for (i, flag) in flags.iter().enumerate() {
				if flag.value.is_some() {
					appendf!(self,
						"        if self.{}.is_some() {{ flags |= 1 << {i} }}\n",
						flag.name
					);
				} else {
					appendf!(self,
						"        if self.{} {{ flags |= 1 << {i} }}\n",
						flag.name
					);
				}
			}
			appendf!(self, "        flags.serialize{}(w){}?;\n", suffix!(), maybe_await!());
			for flag in flags {
				if flag.value.is_none() { continue }
				appendf!(self, "        if let Some(ref v) = self.{} {{\n", flag.name);
				appendf!(self, "            v.serialize{}(w){}?;\n", suffix!(), maybe_await!());
				appendf!(self, "        }}\n");
			}
		}
		if extensible && (has_extensions || has_extension_flags) {
			appendf!(self, "        Bytes(bytes.into()).serialize{}(real_w){}?;\n", suffix!(), maybe_await!());
		} else if extensible {
			appendf!(self, "        UInt(0).serialize{}(w){}?;\n", suffix!(), maybe_await!());
		}
	}
	fn gen_deserialize_fields(&mut self, fields: &Vec<PBField>, extensible: bool, stream: bool, is_async: bool) {
		macro_rules! maybe_await {
			() => { if is_async { ".await" } else { "" } }
		}
		let suffix = deserialize_suffix(stream, is_async);
		for field in fields {
			if field.attrs.contains_key("@extension_flags") { continue }
			appendf!(self, "        let field_{} = {}::deserialize{suffix}(r){}?;\n",
				field.name, self.gen_reference(&field.value, true),
				maybe_await!()
			);
			if let Some(flags) = &field.flags {
				for (i, flag) in flags.iter().enumerate() {
					if flag.attrs.contains_key("@extension") {
						continue;
					}
					if let Some(val) = &flag.value {
						appendf!(self,
							"        let flag_{} = if (field_{} & (1 << {i})) != 0 {{\n",
							flag.name, field.name
						);
						appendf!(self,
							"            Some({}::deserialize{suffix}(r){}?)\n",
							self.gen_reference(val, true), maybe_await!()
						);
						appendf!(self,
							"        }} else {{ None }};\n"
						);
					} else {
						appendf!(self,
							"        let flag_{} = (field_{} & (1 << {i})) != 0;\n",
							flag.name, field.name
						);
					}
				}
			}
		}
		if extensible {
			appendf!(self, "        let mut _extension_bytes = Bytes::deserialize{suffix}(r){}?;\n", maybe_await!());
			appendf!(self, "        let _extension_reader = &mut &_extension_bytes.0.as_ref()[..];\n");
			for field in fields {
				let Some(flags) = &field.flags else { continue };
				for (i, flag) in flags.iter().enumerate() {
					if !flag.attrs.contains_key("@extension") {
						// fields on @extension_flags shouldn't have the @extension attribute
						continue;
					}

					if let Some(val) = &flag.value {
						appendf!(self,
							"        let flag_{} = if (field_{} & (1 << {i})) != 0 {{\n",
							flag.name, field.name
						);
						// We use deserialize_owned due to how we handle
						// the deserialization yet. We, unfortunately,
						// have to allocate and use `deserialize_owned` in order
						// to avoid the lifetime issues (because we drop
						// `_extension_bytes` at the end of the function)
						// 
						// TODO:1.0: Don't use Bytes, just read the UInt and
						// use `read_exact` or `[..len]` to read
						appendf!(self,
							"            Some({}::deserialize_owned(_extension_reader)?)\n",
							self.gen_reference(val, true)
						);
						appendf!(self,
							"        }} else {{ None }};\n"
						);

					} else {
						appendf!(self,
							"        let flag_{} = (field_{} & (1 << {i})) != 0;\n",
							flag.name, field.name
						);
					}
				}
			}

			if let Some(extension_flags_field) = fields.iter()
				.find(|f| f.attrs.contains_key("@extension_flags"))
			{
				appendf!(self, "        let field_{} = {}::deserialize{suffix}(_extension_reader){}?;\n",
					extension_flags_field.name, self.gen_reference(&extension_flags_field.value, true),
					maybe_await!()
				);
				for (i, flag) in extension_flags_field.flags.as_ref()
					.expect("validator error: @extension_flags must have flags")
					.iter().enumerate()
				{
					if let Some(val) = &flag.value {
						appendf!(self,
							"        let flag_{} = if (field_{} & (1 << {i})) != 0 {{\n",
							flag.name, extension_flags_field.name);
						appendf!(self,
							"            Some({}::deserialize_owned(_extension_reader)?)\n",
							self.gen_reference(val, true));
						appendf!(self,
							"        }} else {{ None }};\n");

					} else {
						appendf!(self,
							"        let flag_{} = (field_{} & (1 << {i})) != 0;\n",
							flag.name, extension_flags_field.name);
					}
				}
			}
		}
		appendf!(self, "        Ok(Self {{\n");
		for field in fields {
			if let Some(flags) = &field.flags {
				for flag in flags {
					appendf!(self, "            {}: flag_{},\n",
						flag.name, flag.name);
				}
			} else {
				// We don't want to expose the actual flags value in the struct
				appendf!(self, "            {}: field_{},\n",
					field.name, field.name);
			}
		}
		appendf!(self, "        }})\n");
	}
	fn gen_serialize_variants(&mut self, variants: &Vec<PBEnumVariant>, is_async: bool) {
		macro_rules! maybe_await {
			() => { if is_async { ".await" } else { "" } }
		}
		macro_rules! suffix {
			() => { if is_async { "_async" } else { "" } }
		}
		for variant in variants {
			appendf!(self, "            Self::{}", variant.name);
			if variant.value.is_some() {
				appendf!(self, "(value)");
			}
			appendf!(self, " => {{\n");
			appendf!(self, "                {}u8.serialize{}(w){}?;\n", variant.discriminant, suffix!(), maybe_await!());
			if variant.attrs.contains_key("@extension") {
				if variant.value.is_some() {
					appendf!(self, "                // Extension:\n");
					appendf!(self, "                let real_w = w;\n");
					appendf!(self, "                let mut bytes = Vec::new();\n");
					appendf!(self, "                let w = &mut bytes;\n");
				} else {
					appendf!(self, "                // Skipped extension:\n");
					appendf!(self, "                UInt(0).serialize{}(w){}?;\n", suffix!(), maybe_await!());
				}
			}
			if let Some(_) = &variant.value {
				appendf!(self, "                value.serialize{}(w){}?;\n", suffix!(), maybe_await!());
			}
			if variant.attrs.contains_key("@extension") && variant.value.is_some() {
				appendf!(self, "                Bytes(bytes.into()).serialize{}(real_w){}?;\n", suffix!(), maybe_await!());
			}
			appendf!(self, "            }}\n");
		}
	}
	fn gen_deserialize_variants(&mut self, variants: &Vec<PBEnumVariant>, stream: bool, is_async: bool) {
		macro_rules! maybe_await {
			() => { if is_async { ".await" } else { "" } }
		}
		let suffix = deserialize_suffix(stream, is_async);
		let mut default_variant = None;
		for variant in variants {
			if variant.attrs.contains_key("@default") {
				default_variant = Some(variant);
			}
			appendf!(self, "            {} => {{\n", variant.discriminant);
			if variant.attrs.contains_key("@extension") {
				appendf!(self, "                _ = UInt::deserialize{suffix}(r){};\n", maybe_await!());
			}
			if let Some(refr) = &variant.value {
				appendf!(self, "                Self::{}({}::deserialize{suffix}(r){}?)\n",
					variant.name, self.gen_reference(refr, true), maybe_await!());
			} else {
				appendf!(self, "                Self::{}\n", variant.name);
			}
			appendf!(self, "            }}\n");
		}
		if let Some(default_variant) = default_variant {
			appendf!(self, "            _ => {{\n");
			appendf!(self, "                _ = Bytes::deserialize{suffix}(r){}?;\n", maybe_await!());
			appendf!(self, "                Self::{}\n", default_variant.name);
			appendf!(self, "            }}\n");
		} else {
			appendf!(self, "            _ => {{\n");
			appendf!(self, "                Err(io::Error::other(\"Unknown enum discriminant; enum is not extensible\"))?\n");
			appendf!(self, "            }}\n");
		}
	}
	fn gen_doc(&mut self, doc: &str, indent: usize) {
		if !self.gen_docs || doc == "" {
			return;
		}
		for line in doc.lines() {
			appendf!(self, "{}", "    ".repeat(indent));
			appendf!(self, "/// {}\n", line);
		}
	}
	fn gen_commands(&mut self) {
		for cmd in &self.def.commands {
			if cmd.attrs.contains_key("@rust:ignore") {
				continue;
			}
			self.gen_doc(&cmd.doc, 0);
			self.gen_derive();
			let cmd_needs_lifetime = self.command_needs_lifetime(cmd);
			appendf!(self, "pub struct {}", self.gen_command_name(cmd));
			match &cmd.argument {
				PBCommandArg::None => {
					appendf!(self, ";\n")
				}
				PBCommandArg::Ref(refr) => {
					appendf!(self, "(pub {});\n", self.gen_reference(refr, false))
				}
				PBCommandArg::Struct { fields } => {
					if fields.is_empty() {
						appendf!(self, ";\n");
					} else {
						appendf!(self, " {{\n");
						self.gen_fields(fields);
						appendf!(self, "}}\n");
					}
				}
			}
			appendf!(self, "impl<'x> PBCommandDeserialize<'x> for {} {{\n",
				self.gen_command_name(cmd)
			);
			self.lifetime = "'a";
			appendf!(self, "    type Error<'a> = {};\n", self.gen_command_err(cmd));
			appendf!(self, "    type Return<'a> = {};\n", self.gen_reference(&cmd.ret, false));
			self.lifetime = "'x";
			appendf!(self, "    const ID: u32 = {};\n", cmd.command_id);
			if cmd.ret.reference == "Void" {
				appendf!(self, "    const IS_VOID: bool = true;\n");
			}
			if !cmd.attrs.is_empty() {
				appendf!(self, "    const ATTRIBUTES: &'static [(&'static str, Option<&'static str>)] = &[\n");
				for (name, value) in &cmd.attrs {
					appendf!(self, "        ({name:?}, {value:?}),\n");
				}
				appendf!(self, "    ];\n"); // attributes
			}
			if let Some(Some(cap)) = cmd.attrs.get("@capability") {
				appendf!(self, "    const REQUIRED_CAPABILITY: Option<&'static str> = Some(&{cap:?});\n");
			}
			appendf!(self, "    {} deserialize_owned<R: {}>(r: &mut R) -> io::Result<Self> {{\n", self.get_fn(), self.read());
			match &cmd.argument {
				PBCommandArg::None => {
					appendf!(self, "        Ok(Self)\n");
				},
				PBCommandArg::Ref(refr) => {
					appendf!(self, "        Self({}::deserialize_owned(r)?)\n", self.gen_reference(refr, true));
				},
				PBCommandArg::Struct { fields } =>
					self.gen_deserialize_fields(fields, !cmd.attrs.contains_key("@sealed"), true, false),
			}
			appendf!(self, "    }}\n"); // fn deserialize_owned
			appendf!(self, "    fn deserialize<'a: 'x>(r: &mut &'a [u8]) -> io::Result<Self> {{\n");
			match &cmd.argument {
				PBCommandArg::None => {
					appendf!(self, "        Ok(Self)\n");
				},
				PBCommandArg::Ref(refr) => {
					appendf!(self, "        Self({}::deserialize(r)?)\n", self.gen_reference(refr, true));
				},
				PBCommandArg::Struct { fields } =>
					self.gen_deserialize_fields(fields, !cmd.attrs.contains_key("@sealed"), false, false),
			}
			appendf!(self, "    }}\n"); // fn deserialize
			appendf!(self, "}}\n"); // impl PBCommandDeserialize

			if self.use_tokio {
				appendf!(self, "impl{} AsyncPBCommandDeserialize for {} {{\n",
					self.gen_lifetime_generics_if(self.command_needs_lifetime(cmd)),
					self.gen_command_name(cmd)
				);
				self.lifetime = "'static";
				appendf!(self, "    type AsyncError = {};\n", self.gen_command_err(cmd));
				appendf!(self, "    type AsyncReturn = {};\n", self.gen_reference(&cmd.ret, false));
				self.lifetime = "'x";
				appendf!(self, "    async fn deserialize_async<R: {}>(r: &mut R) -> io::Result<Self> {{\n", self.read_async());
				match &cmd.argument {
					PBCommandArg::None => {
						appendf!(self, "        Ok(Self)\n");
					},
					PBCommandArg::Ref(refr) => {
						appendf!(self, "        Self({}::deserialize_async(r).await?)\n", self.gen_reference(refr, true));
					},
					PBCommandArg::Struct { fields } =>
						self.gen_deserialize_fields(fields, !cmd.attrs.contains_key("@sealed"), true, true),
				}
				appendf!(self, "    }}\n"); // fn deserialize_owned
				appendf!(self, "}}\n"); // impl AsyncPBCommandDeserialize
			}

			appendf!(self, "impl{} PBCommandSerialize for {} {{\n",
				self.gen_lifetime_generics_if(cmd_needs_lifetime),
				self.gen_command_name(cmd)
			);
			appendf!(self, "    fn id(&self) -> u32 {{ {} }}\n", cmd.command_id);
			if cmd.ret.reference == "Void" {
				appendf!(self, "    fn is_void(&self) -> bool {{ true }}\n");
			}
			if !cmd.attrs.is_empty() {
				appendf!(self, "    fn attributes(&self) -> &'static [(&'static str, Option<&'static str>)] {{ \n");
				appendf!(self, "        Self::ATTRIBUTES\n");
				appendf!(self, "    }}\n"); // attributes
			}
			if let Some(Some(_)) = cmd.attrs.get("@capability") {
				appendf!(self, "    fn required_capability(&self) -> Option<&'static str> {{ \n");
				appendf!(self, "        Self::REQUIRED_CAPABILITY\n");
				appendf!(self, "    }}\n"); // required_capability
			}
			appendf!(self, "    {} serialize_self<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.get_fn(), self.write());
			match &cmd.argument {
				PBCommandArg::None => {},
				PBCommandArg::Ref(_) => {
					appendf!(self, "        self.0.serialize(w)?;\n");
				},
				PBCommandArg::Struct { fields } =>
					self.gen_serialize_fields(fields, !cmd.attrs.contains_key("@sealed"), false),
			}
			appendf!(self, "        Ok(())\n");
			appendf!(self, "    }}\n"); // serialize_self
			appendf!(self, "}}\n\n"); // impl PBCommandSerialize

			if self.use_tokio {
				appendf!(self, "impl{} AsyncPBCommandSerialize for {} {{\n",
					self.gen_lifetime_generics_if(cmd_needs_lifetime),
					self.gen_command_name(cmd)
				);
				appendf!(self, "    async fn serialize_self_async<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.write_async());
				match &cmd.argument {
					PBCommandArg::None => {},
					PBCommandArg::Ref(_) => {
						appendf!(self, "        self.0.serialize_async(w).await?;\n");
					},
					PBCommandArg::Struct { fields } =>
						self.gen_serialize_fields(fields, !cmd.attrs.contains_key("@sealed"), true),
				}
				appendf!(self, "        Ok(())\n");
				appendf!(self, "    }}\n"); // serialize_self_async
				appendf!(self, "}}\n\n"); // impl AsyncPBCommandSerialize
			}

			if cmd.ret.reference == "Void" {
				appendf!(self, "impl{} VoidCommand for {} {{}}\n\n",
					self.gen_lifetime_generics_if(cmd_needs_lifetime),
					self.gen_command_name(cmd));
			} else {
				appendf!(self, "impl{} ResponseCommand for {} {{}}\n\n",
					self.gen_lifetime_generics_if(cmd_needs_lifetime),
					self.gen_command_name(cmd));
			}

			self.gen_derive();
			appendf!(self, "pub enum {} {{\n", self.gen_command_err(cmd));
			// Since we have this, all error enums need a lifetime
			appendf!(self, "    UnexpectedError(Cow<'x, str>),\n");
			self.gen_variants(&cmd.err);
			appendf!(self, "}}\n"); // enum
			appendf!(self, "impl<'x> PBSerialize for {} {{\n",
				self.gen_command_err(cmd)
			);
			appendf!(self, "    {} serialize<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.get_fn(), self.write());
			appendf!(self, "        match self {{\n");
			appendf!(self, "            Self::UnexpectedError(x) => {{ 0u8.serialize(w)?; x.serialize(w)?; }}\n");
			self.gen_serialize_variants(&cmd.err, false);
			appendf!(self, "        }}\n"); // match
			appendf!(self, "        Ok(())\n");
			appendf!(self, "    }}\n"); // fn serialize
			appendf!(self, "}}\n\n"); // impl PBSerialize
			appendf!(self, "impl<'x> PBDeserialize<'x> for {} {{\n",
				self.gen_command_err(cmd)
			);
			appendf!(self, "    {} deserialize_owned<R: {}>(r: &mut R) -> io::Result<Self> {{\n", self.get_fn(), self.read());
			appendf!(self, "        let discriminant = u8::deserialize_owned(r)?;\n");
			appendf!(self, "        Ok(match discriminant {{\n");
			appendf!(self, "            0 => {{ Self::UnexpectedError(Cow::deserialize_owned(r)?) }}\n");
			self.gen_deserialize_variants(&cmd.err, true, false);
			appendf!(self, "        }})\n"); // match
			appendf!(self, "    }}\n"); // fn deserialize_owned
			appendf!(self, "    fn deserialize<'a: 'x>(r: &mut &'a [u8]) -> io::Result<Self> {{\n");
			appendf!(self, "        let discriminant = u8::deserialize(r)?;\n");
			appendf!(self, "        Ok(match discriminant {{\n");
			appendf!(self, "            0 => {{ Self::UnexpectedError(Cow::deserialize(r)?) }}\n");
			self.gen_deserialize_variants(&cmd.err, false, false);
			appendf!(self, "        }})\n"); // match
			appendf!(self, "    }}\n"); // fn deserialize
			appendf!(self, "}}\n\n"); // impl PBDeserialize

			if self.use_tokio {
				appendf!(self, "impl<'x> AsyncPBSerialize for {} {{\n",
					self.gen_command_err(cmd)
				);
				appendf!(self, "    async fn serialize_async<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.write_async());
				appendf!(self, "        match self {{\n");
				appendf!(self, "            Self::UnexpectedError(x) => {{ 0u8.serialize_async(w).await?; x.serialize_async(w).await?; }}\n");
				self.gen_serialize_variants(&cmd.err, true);
				appendf!(self, "        }}\n"); // match
				appendf!(self, "        Ok(())\n");
				appendf!(self, "    }}\n"); // fn serialize_async
				appendf!(self, "}}\n\n"); // impl AsyncPBSerialize
				appendf!(self, "impl<'x> AsyncPBDeserialize for {} {{\n",
					self.gen_command_err(cmd)
				);
				appendf!(self, "    async fn deserialize_async<R: {}>(r: &mut R) -> io::Result<Self> {{\n", self.read_async());
				appendf!(self, "        let discriminant = u8::deserialize_async(r).await?;\n");
				appendf!(self, "        Ok(match discriminant {{\n");
				appendf!(self, "            0 => {{ Self::UnexpectedError(Cow::deserialize_async(r).await?) }}\n");
				self.gen_deserialize_variants(&cmd.err, true, true);
				appendf!(self, "        }})\n"); // match
				appendf!(self, "    }}\n"); // fn deserialize_async
				appendf!(self, "}}\n\n"); // impl AsyncPBDeserialize
			}
		}
	}
	fn gen_types(&mut self) {
		for tp in &self.def.types {
			if
				tp.get_attrs().contains_key("@builtin") ||
				tp.get_attrs().contains_key("@rust:ignore") ||
				tp.get_attrs().contains_key("@resolve")
			{
				if let Some(Some(qualified)) = tp.get_attrs().get("@rust:use") {
					// treat as alias
					appendf!(self, "pub type {} = {};\n", self.get_type_name(tp), qualified);
					continue;
				}
				continue;
			}
			if self.uses_common && is_in_common(tp.get_name().0) {
				continue;
			}
			if tp.get_attrs().contains_key("@map_convertible") {
				// TODO: make this work for other types
				// appendf!(
				// 	self,
				// 	"impl<'x, K: PBType<'x> + std::hash::Hash + Eq, V: PBType<'x>> \
				// 	HashMapConvertible<K, V> for {} {{",
				// 	self.get_type_name(tp)
				// );
				// should_include_hash_map_convertible = true;
				// // TO_MAP contains a leading newline
				// appendf!(self, "{}", TO_MAP);
				// appendf!(self, "}}\n"); // impl
				if self.loud {
					eprintln!(
						"{YELLOW}{BOLD}warning:{NORMAL}\
						@map_convertible is currently unsupported"
					);
				}
			}
			match tp {
				PBTypeDef::Alias { alias, doc, .. } => {
					self.gen_doc(doc, 0);
					appendf!(self, "pub type {} = {};\n", self.get_type_name(tp), self.gen_reference(alias, false));
					// impls for aliases are generated automatically
					continue;
				}
				PBTypeDef::Struct { fields, doc, .. } => {
					self.gen_doc(doc, 0);
					self.gen_derive();
					appendf!(self, "pub struct {} {{\n", self.get_type_name(tp));
					self.gen_fields(fields);
					appendf!(self, "}}\n");
				}
				PBTypeDef::Enum { variants, doc, .. } => {
					self.gen_doc(doc, 0);
					self.gen_derive();
					appendf!(self, "pub enum {} {{\n", self.get_type_name(tp));
					self.gen_variants(variants);
					appendf!(self, "}}\n");
				}
			}
			appendf!(self, "impl{} PBSerialize for {} {{\n", self.get_type_impl_generics(tp), self.get_type_name(tp));
			if !tp.get_attrs().is_empty() {
				appendf!(self, "    fn attributes(&self) -> &'static [(&'static str, Option<&'static str>)] {{\n");
				appendf!(self, "        Self::ATTRIBUTES\n");
				appendf!(self, "    }}\n"); // fn attributes
			}
			appendf!(self, "    {} serialize<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.get_fn(), self.write());
			match tp {
				PBTypeDef::Struct { fields, attrs, .. } => {
					self.gen_serialize_fields(fields, !attrs.contains_key("@sealed"), false);
					appendf!(self, "        Ok(())\n");
				}
				PBTypeDef::Enum { variants, .. } => {
					appendf!(self, "        match self {{\n");
					self.gen_serialize_variants(variants, false);
					appendf!(self, "        }}\n");
					appendf!(self, "        Ok(())\n");
				}
				_ => unreachable!()
			}
			appendf!(self, "    }}\n"); // fn serialize
			appendf!(self, "}}\n\n"); // impl PBSerialize

			appendf!(self, "impl{} PBDeserialize<'x> for {} {{\n", self.get_type_impl_generics(tp), self.get_type_name(tp));
			if !tp.get_attrs().is_empty() {
				appendf!(self, "    const ATTRIBUTES: &'static [(&'static str, Option<&'static str>)] = &[\n");
				for (name, value) in tp.get_attrs() {
					appendf!(self, "        ({name:?}, {value:?}),\n");
				}
				appendf!(self, "    ];\n"); // fn attributes
			}
			appendf!(self, "    {} deserialize_owned<R: {}>(r: &mut R) -> io::Result<Self> {{\n", self.get_fn(), self.read());
			match tp {
				PBTypeDef::Struct { fields, attrs, .. } => {
					self.gen_deserialize_fields(fields, !attrs.contains_key("@sealed"), true, false);
				}
				PBTypeDef::Enum { variants, .. } => {
					appendf!(self, "        let discriminant = u8::deserialize_owned(r)?;\n");
					appendf!(self, "        Ok(match discriminant {{\n",);
					self.gen_deserialize_variants(variants, true, false);
					appendf!(self, "        }})\n");
				}
				_ => unreachable!()
			}
			appendf!(self, "    }}\n"); // fn deserialize_owned
			appendf!(self, "    fn deserialize<'a: 'x>(r: &mut &'a [u8]) -> io::Result<Self> {{\n");
			match tp {
				PBTypeDef::Struct { fields, attrs, .. } => {
					self.gen_deserialize_fields(fields, !attrs.contains_key("@sealed"), false, false);
				}
				PBTypeDef::Enum { variants, .. } => {
					appendf!(self, "        let discriminant = u8::deserialize(r)?;\n");
					appendf!(self, "        Ok(match discriminant {{\n",);
					self.gen_deserialize_variants(variants, false, false);
					appendf!(self, "        }})\n");
				}
				_ => unreachable!()
			}
			appendf!(self, "    }}\n"); // fn deserialize
			appendf!(self, "}}\n\n"); // impl PBDeserialize

			if self.use_tokio {
				appendf!(self, "impl{} AsyncPBSerialize for {} {{\n",
					self.get_type_impl_generics_async(tp), self.get_type_name(tp)
				);
				let has_circular = self.has_circular(tp);
				if has_circular {
					appendf!(self, "    // This async function is boxed, because the type\n");
					appendf!(self, "    // contains circular references, which would prevent\n");
					appendf!(self, "    // the Rust compiler for lowering the async function\n");
					appendf!(self, "    #[allow(refining_impl_trait)]\n");
					appendf!(self, "    fn serialize_async<'a, W: {}>(&'a self, w: &'a mut W) ->\n", self.write_async());
					appendf!(self, "        std::pin::Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'a>>\n");
					appendf!(self, "    {{ Box::pin(async move {{\n");
				} else {
					appendf!(self, "    async fn serialize_async<W: {}>(&self, w: &mut W) -> io::Result<()> {{\n", self.write_async());
				}
				match tp {
					PBTypeDef::Struct { fields, attrs, .. } => {
						self.gen_serialize_fields(fields, !attrs.contains_key("@sealed"), true);
						appendf!(self, "        Ok(())\n");
					}
					PBTypeDef::Enum { variants, .. } => {
						appendf!(self, "        match self {{\n");
						self.gen_serialize_variants(variants, true);
						appendf!(self, "        }}\n");
						appendf!(self, "        Ok(())\n");
					}
					_ => unreachable!()
				}
				if has_circular {
					appendf!(self, "    }})\n"); // Box::pin(async {})
				}
				appendf!(self, "    }}\n"); // fn serialize_async
				appendf!(self, "}}\n"); // impl AsyncPBSerialize

				appendf!(self, "impl{} AsyncPBDeserialize for {} {{\n",
					self.get_type_impl_generics_async(tp), self.get_type_name(tp)
				);
				if has_circular {
					appendf!(self, "    // This async function is boxed, because the type\n");
					appendf!(self, "    // contains circular references, which would prevent\n");
					appendf!(self, "    // the Rust compiler for lowering the async function\n");
					appendf!(self, "    #[allow(refining_impl_trait)]\n");
					appendf!(self, "    fn deserialize_async<R: {}>(r: &mut R) ->\n", self.read_async());
					appendf!(self, "        std::pin::Pin<Box<dyn Future<Output = io::Result<Self>> + Send + '_>>\n");
					appendf!(self, "    {{ Box::pin(async move {{\n");
				} else {
					appendf!(self, "    async fn deserialize_async<R: {}>(r: &mut R) -> io::Result<Self> {{\n", self.read_async());
				}
				match tp {
					PBTypeDef::Struct { fields, attrs, .. } => {
						self.gen_deserialize_fields(fields, !attrs.contains_key("@sealed"), true, true);
					}
					PBTypeDef::Enum { variants, .. } => {
						appendf!(self, "        let discriminant = u8::deserialize_async(r).await?;\n");
						appendf!(self, "        Ok(match discriminant {{\n",);
						self.gen_deserialize_variants(variants, true, true);
						appendf!(self, "        }})\n");
					}
					_ => unreachable!()
				}
				if has_circular {
					appendf!(self, "    }})\n"); // Box::pin(async {})
				}
				appendf!(self, "    }}\n"); // fn deserialize_async
				appendf!(self, "}}\n\n"); // impl AsyncPBDeserialize
			}
		}
	}
	/// Generate the Rust code
	pub fn codegen(mut self) -> String {
		appendf!(self, "#![allow(nonstandard_style)]\n");
		appendf!(self, "///! This file was automatically generated by Punybuf.\n");
		appendf!(self, "///! It's best you don't change anything.\n\n");
		appendf!(self, "use std::io;\n");
		appendf!(self, "use std::borrow::Cow;\n");

		if self.use_tokio {
			appendf!(self, "// if you get an error: tokio's \"io\" feature must be enabled.\n");
			appendf!(self, "use tokio::io::{{AsyncReadExt, AsyncWriteExt}};\n");
		}

		self.uses_common = self.def.includes_common;

		if self.def.includes_common {
			appendf!(self, "use punybuf_common::prelude::*;\n");
			if self.use_tokio {
				appendf!(self, "// if you get an error: punybuf_common's \"tokio\" feature must be enabled.\n");
				appendf!(self, "use punybuf_common::tokio::prelude::*;\n");
			}
			appendf!(self, "// Version checks. If you get an error here, there\n");
			appendf!(self, "// is a version mismatch between the `punybuf_common`\n");
			appendf!(self, "// crate and the generated code.\n");
			appendf!(self, "#[allow(unused)]\n");
			appendf!(self, "use punybuf_common::supported_versions::PRE_MAJOR_13;\n");
			appendf!(self, "#[allow(unused)]\n");
			appendf!(self, "use punybuf_common::supported_versions::MINOR_2;\n");
		}

		appendf!(self, "\n");

		if !self.def.commands.is_empty() {
			self.gen_command_enums();
		}

		if !self.def.commands.is_empty() {
			self.gen_commands();
		}

		if !self.def.types.is_empty() {
			self.gen_types();
		}

		self.buffer
	}
}