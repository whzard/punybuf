use std::collections::HashMap;

use crate::{PunybufDefinition, flattener::{PBField, PBTypeDef, PBTypeRef, PBEnumVariant}};

pub struct JavascriptCodegen<'def> {
	buffer: String,
	def: &'def PunybufDefinition,
	import_path: String,
}

macro_rules! appendf {
	($s:ident, $x:literal, $($arg:tt)*) => {
		$s.buffer.push_str(&format!($x, $($arg)*))
	};
	($s:ident, $x:literal) => {
		$s.buffer.push_str(&format!($x))
	};
}

#[derive(Debug)]
struct ExName<'a>(&'a str, u32, bool, Option<&'a HashMap<String, Option<String>>>);
impl<'a> ExName<'a> {
	fn name(&'a self) -> &'a str {
		self.0
	}
	fn layer(&self) -> u32 {
		self.1
	}
	fn is_highest(&self) -> bool {
		self.2
	}
	fn attrs(&self) -> &'a HashMap<String, Option<String>> {
		self.3.expect("tried getting attributes of a reference")
	}
}

trait ToExName {
	fn to_ex(&self) -> ExName<'_>;
}

impl ToExName for PBTypeDef {
	fn to_ex(&self) -> ExName<'_> {
		ExName(self.get_name().0, *self.get_layer(), self.is_highest_layer(), Some(self.get_attrs()))
	}
}

impl ToExName for PBTypeRef {
	fn to_ex(&self) -> ExName<'_> {
		if !self.is_global {
			return ExName(&self.reference, 0, true, None);
		}
		ExName(
			&self.reference,
			self.resolved_layer.expect("layer not resolved"),
			self.is_highest_layer,
			None
		)
	}
}

impl<'def> JavascriptCodegen<'def> {
	pub fn new(def: &'def PunybufDefinition) -> Self {
		Self {
			def,
			buffer: String::new(),
			import_path: "punybuf-common".into(),
		}
	}
	pub fn import_path(mut self, path: impl Into<String>) -> Self {
		self.import_path = path.into();
		self
	}
	fn is_builtin(&self, name: &str) -> bool {
		match name {
			"String" | "UInt" | "Bytes" | "I32" | "I64" |
			"U8" | "U16" | "U32" | "U64" | "F32" | "F64" |
			"Array" | "Void" | "Optional" | "Map" | "KeyPair" |
			"Boolean" | "Done"
				=> true,
			_ => false,
		}
	}
	fn get_name(&self, ex_name: ExName<'_>) -> String {
		if self.def.includes_common && self.is_builtin(ex_name.name()) {
			return match ex_name.name() {
				"Array" => "PBArray".into(),
				"Bytes" => "PBBytes".into(),
				"Void" => "Done".into(), // HACK: equivalent in practice
				"String" => "PBString".into(),
				"Map" => "PBMap".into(),
				"Boolean" => "PBBoolean".into(),
				other => other.to_string()
			};
		}
		if ex_name.is_highest() {
			ex_name.name().to_string()
		} else {
			format!("{name}_Layer{layer}", name = ex_name.name(), layer = ex_name.layer())
		}
	}
	fn gen_fields_construct(&mut self, fields: &[PBField], generics: &[String]) {
		// TODO: change & refactor all of this shit so that we can 
		// use the methods on the serializer directly without always wrapping things
		appendf!(self, "  constructor(obj) {{\n");
		appendf!(self, "    super();\n");
		for field in fields {
			if let Some(flags) = &field.flags {
				for flag in flags {
					if let Some(..) = &flag.value {
						appendf!(self, "    this.{f} = (obj.{f} != undefined) ?\n", f = flag.name);
						appendf!(self, "      obj.{f} :\n",
							f = flag.name);
						appendf!(self, "      undefined;\n");
					} else {
						appendf!(self, "    this.{f} = obj.{f};\n", f = flag.name);
					}
				}
			} else {
				appendf!(self, "    this.{f} = obj.{f};\n",
					f = field.name);
			}
		}
		appendf!(self, "  }}\n"); // constructor
		appendf!(self, "  static from(obj{}) {{\n",
			self.get_generic_params_with(generics, "IDENTITY"));
		appendf!(self, "    return new this({{\n");
		for field in fields {
			if let Some(flags) = &field.flags {
				for flag in flags {
					if let Some(value) = &flag.value {
						appendf!(self, "      {f}: ((obj.{f} != undefined) ?\n", f = flag.name);
						appendf!(self, "        {}.from(obj.{f}{g}) :\n",
							self.get_name(value.to_ex()),
							f = flag.name,
							g = self.get_generic_args_construct(&value.generics));
						appendf!(self, "        undefined),\n");
					} else {
						appendf!(self, "      {f}: obj.{f},\n", f = flag.name);
					}
				}
			} else {
				appendf!(self, "      {f}: {}.from(obj.{f}{g}),\n",
					self.get_name(field.value.to_ex()),
					f = field.name,
					g = self.get_generic_args_deserialize(&field.value.generics));
			}
		}
		appendf!(self, "    }});\n"); // new this
		appendf!(self, "  }}\n"); // from
	}
	fn get_definite_serialize_ref(&self, accessor: &str, refr: &PBTypeRef) -> String {
		if self.is_builtin(&refr.reference) {
			match refr.reference.as_str() {
				"Array" => {
					format!("ser.putArray({}, el => {})",
						accessor,
						self.get_definite_serialize_ref(
							"el",
							refr.generics.first().expect("array must take one argument")
						)
					)
				}
				"Optional" => {
					format!("({accessor} != undefined) ? ser.putSome({accessor}) : ser.putNone()")
				}
				_ => {
					format!("ser.put{}({})",
						refr.reference,
						accessor,
					)
				}
			}
		} else {
			self.get_serialize_ref(accessor)
		}
	}
	fn get_serialize_ref(&self, accessor: &str) -> String {
		// if self.is_builtin(&refr.reference) {
		// 	match refr.reference.as_str() {
		// 		"Array" => {
		// 			format!("ser.putArray({}, el => {})",
		// 				accessor,
		// 				self.get_serialize_ref(
		// 					"el",
		// 					refr.generics.first().expect("array must take one argument")
		// 				)
		// 			)
		// 		}
		// 		"Optional" => {
		// 			format!("({accessor} != undefined) ? ser.putSome({accessor}) : ser.putNone()")
		// 		}
		// 		_ => {
		// 			format!("ser.put{}({})",
		// 				refr.reference,
		// 				accessor,
		// 			)
		// 		}
		// 	}
		// } else {
			format!("{}.serialize(ser)", accessor)
		// }
	}
	fn get_generic_args_deserialize(&self, generics: &[PBTypeRef]) -> String {
		generics.iter()
			.map(|g| {
				let name = self.get_name(g.to_ex());
				if g.generics.is_empty() {
					format!(", {name}")
				} else {
					format!(", generic(des => {name}.deserialize(des{}))",
						self.get_generic_args_deserialize(&g.generics))
					// TODO: could this recurse infinitely?
				}
			})
			.fold(String::new(), |mut s, n| {
				s.push_str(&n);
				s
			})
	}
	fn get_generic_args_construct(&self, generics: &[PBTypeRef]) -> String {
		generics.iter()
			.map(|g| {
				let name = self.get_name(g.to_ex());
				if g.generics.is_empty() {
					format!(", {name}")
				} else {
					format!(", generic(v => {name}.from(v{}))",
						self.get_generic_args_construct(&g.generics))
					// TODO: could this recurse infinitely?
				}
			})
			.fold(String::new(), |mut s, n| {
				s.push_str(&n);
				s
			})
	}
	fn get_deserialize_ref(&self, refr: &PBTypeRef) -> String {
		// if self.is_builtin(&refr.reference) {
		// 	if refr.reference == "Array" {
		// 		format!("des.getArray(_ => {})",
		// 			self.get_deserialize_ref(
		// 				refr.generics.first().expect("array must take one argument")
		// 			)
		// 		)
		// 	} else {
		// 		format!("des.get{}()",
		// 			refr.reference,
		// 		)
		// 	}
		// } else
		if !refr.is_global {
			assert!(refr.generics.is_empty(), "generics of non-global refr must be empty");
			format!(
				"{r}.deserialize(des)",
				r = refr.reference
			)
		} else {
			format!("{}.deserialize(des{})",
				self.get_name(refr.to_ex()),
				self.get_generic_args_deserialize(&refr.generics)
			)
		}
	}
	fn get_generic_params(&self, generics: &[String]) -> String {
		self.get_generic_params_with(generics, "")
	}
	fn get_generic_params_with(&self, generics: &[String], default: &str) -> String {
		let default = default;
		let mut out = String::new();
		for g in generics.iter() {
			out.push_str(", ");
			out.push_str(g);
			if !default.is_empty() {
				out.push_str(" = ");
				out.push_str(default);
			}
		}
		out
	}
	fn gen_fields_serialize(&mut self, ex_name: ExName<'_>, fields: &[PBField]) {
		appendf!(self, "  serialize(ser) {{\n");
		let extensible = !ex_name.attrs().contains_key("@sealed");
		let mut has_extensions = false;
		for field in fields {
			if let Some(flags) = &field.flags {
				appendf!(self, "    let flags_{} = 0n;\n", field.name);
				for (i, flag) in flags.iter().enumerate() {
					appendf!(self, "    if (this.{flag}{check}) flags_{f} = flags_{f} | (1n << {i}n);\n",
						f = field.name, flag = flag.name,
						check = if flag.value.is_some() { " != undefined" } else { "" });
				}
				appendf!(self, "    {};\n",
					// For now, we're abusing the property that
					// generic types cannot be flags
					self.get_definite_serialize_ref(
						&format!("flags_{}", field.name), &field.value
					)
				);
				for flag in flags {
					if flag.attrs.contains_key("@extension") {
						has_extensions = true;
						continue;
					}
					if let Some(..) = &flag.value {
						appendf!(self, "    if (this.{flag} != undefined) {};\n",
							self.get_serialize_ref(&format!("this.{}", flag.name)),
							flag = flag.name);
					}
				}
			} else {
				appendf!(self, "    {};\n",
					self.get_serialize_ref(&format!("this.{}", field.name))
				);
			}
		}
		if extensible && has_extensions {
			appendf!(self, "    let old_ser = ser;\n");
			appendf!(self, "    ser = new ArrayBufferSerializer();\n");
			for field in fields.iter().filter(|f| f.flags.is_some()) {
				let flags = field.flags.as_ref().expect("filtered");
				for flag in flags.iter()
					.filter(|f| f.attrs.contains_key("@extension"))
				{
					if let Some(..) = &flag.value {
						appendf!(self, "    if (this.{flag} != undefined) {};\n",
							self.get_serialize_ref(&format!("this.{}", flag.name)),
							flag = flag.name);
					}
				}
			}
			appendf!(self, "    old_ser.putBytes(new Uint8Array(\n");
			appendf!(self, "      ser.getDataView().buffer,\n");
			appendf!(self, "      0, ser.getOffset()\n");
			appendf!(self, "    ));\n"); // putBytes
		} else if extensible {
			appendf!(self, "    ser.putUInt(0);\n");
		}
		appendf!(self, "  }}\n"); // serialize
	}
	fn gen_fields_deserialize(
		&mut self, ex_name: ExName<'_>,
		generics: &[String], fields: &[PBField]
	) {
		appendf!(self, "  static deserialize(des{}) {{\n", self.get_generic_params(generics));
		let extensible = !ex_name.attrs().contains_key("@sealed");
		let mut has_extensions = false;
		for field in fields {
			appendf!(self, "    let field_{} = {};\n",
				field.name,
				self.get_deserialize_ref(&field.value),
			);
			if let Some(flags) = &field.flags {
				appendf!(self, "    let flags_{n} = BigInt(field_{n}.get());\n",
					n = field.name);
				for (i, flag) in flags.iter().enumerate() {
					if flag.attrs.contains_key("@extension") {
						has_extensions = true;
						continue;
					}
					if let Some(val) = &flag.value {
						appendf!(self, "    let flag_{f} = (flags_{n} & (1n << {i}n)) ?\n",
							f = flag.name,
							n = field.name);
						appendf!(self, "      ({}) :\n",
							self.get_deserialize_ref(val));
						appendf!(self, "      undefined;\n");
					} else {
						appendf!(self, "    let flag_{f} = flags_{n} & (1n << {i}n) ? true : false;\n",
							f = flag.name,
							n = field.name);
					}
				}
			}
		}
		if extensible && has_extensions {
			appendf!(self, "    let buf = des.getBytes();\n");
			appendf!(self, "    let old_des = des;\n");
			appendf!(self, "    des = new ArrayBufferDeserializer(buf.buffer, {{\n");
			appendf!(self, "      initialOffset: des.getOffset() - buf.byteLength\n");
			appendf!(self, "    }});\n");
			for field in fields.iter().filter(|f| f.flags.is_some()) {
				// TODO: refactor into a function
				let flags = field.flags.as_ref().expect("filtered");
				for (i, flag) in flags.iter()
					.enumerate()
					.filter(|(_, f)| f.attrs.contains_key("@extension"))
				{
					if let Some(val) = &flag.value {
						appendf!(self, "    let flag_{f} = (flags_{n} & (1n << {i}n)) ?\n",
							f = flag.name,
							n = field.name);
						appendf!(self, "      ({}) :\n",
							self.get_deserialize_ref(val));
						appendf!(self, "      undefined;\n");
					} else {
						appendf!(self, "    let flag_{f} = flags_{n} & (1n << {i}n) ? true : false;\n",
							f = flag.name,
							n = field.name);
					}
				}
			}
		} else if extensible {
			appendf!(self, "    des.skipBytes();\n");
		}
		appendf!(self, "    return new {}({{\n", self.get_name(ex_name));
		for field in fields {
			if let Some(flags) = &field.flags {
				for flag in flags {
					appendf!(self, "      {name}: flag_{name},\n",
						name = flag.name
					);
				}
			} else {
				appendf!(self, "      {name}: field_{name},\n",
					name = field.name
				);
			}
		}
		appendf!(self, "    }});\n"); // return new
		appendf!(self, "  }}\n"); // deserialize
		appendf!(self, "  get() {{\n");
		appendf!(self, "    return {{\n");
		for field in fields {
			if let Some(flags) = &field.flags {
				for flag in flags {
					if let Some(..) = flag.value {
						appendf!(self, "      {name}: this.{name}?.get(),\n",
							name = flag.name
						);
					} else {
						// Flags are otherwise booleans
						appendf!(self, "      {name}: this.{name},\n",
							name = flag.name
						);
					}
				}
			} else {
				appendf!(self, "      {name}: this.{name}.get(),\n",
					name = field.name
				);
			}
		}
		appendf!(self, "    }};\n"); // return {}
		appendf!(self, "  }}\n"); // get
	}
	fn gen_variants_subclasses(&mut self, generics: &[String], variants: &[PBEnumVariant], parent: &str) {
		for variant in variants {
			appendf!(self, "  static {name} = class extends {parent} {{\n", name = variant.name);
			appendf!(self, "    static discriminant = {};\n", variant.discriminant);
			if let Some(..) = &variant.value {
				appendf!(self, "    constructor(value) {{\n");
				appendf!(self, "      super();\n");
				appendf!(self, "      this.value = value;\n");
			} else {
				appendf!(self, "    constructor() {{\n");
				appendf!(self, "      super();\n");
			}
			appendf!(self, "    }}\n"); // constructor
			if let Some(rf) = &variant.value {
				appendf!(self, "    static from(value{}) {{\n",
					self.get_generic_params_with(generics, "IDENTITY"));
				appendf!(self, "      let v = {typ}.from(value{gen});\n",
					typ = self.get_name(rf.to_ex()),
					gen = self.get_generic_args_construct(&rf.generics));
				appendf!(self, "      return new this(v);\n");
				appendf!(self, "    }}\n"); // from
			}
			appendf!(self, "    serialize(ser) {{\n");
			appendf!(self, "      ser.putU8({});\n", variant.discriminant);
			if let Some(..) = &variant.value {
				if variant.attrs.contains_key("@extension") {
					appendf!(self, "      let old_ser = ser;\n");
					appendf!(self, "      ser = new ArrayBufferSerializer({{\n");
					appendf!(self, "        buffer: new ArrayBuffer({{ maxByteLength: 32 }})\n");
					appendf!(self, "      }});\n");
				}
				appendf!(self, "      {};\n", self.get_serialize_ref("this.value"));
				if variant.attrs.contains_key("@extension") {
					appendf!(self, "      old_ser.putBytes(new Uint8Array(\n");
					appendf!(self, "        ser.getDataView().buffer, 0, ser.getOffset()\n");
					appendf!(self, "      ));\n");
					appendf!(self, "      ser = old_ser;\n");
				}
			} else if variant.attrs.contains_key("@extension") {
				appendf!(self, "      ser.putUInt(0);\n");
			}
			appendf!(self, "    }}\n"); // serialize
			appendf!(self, "    static deserialize(des{}) {{\n", self.get_generic_params(generics));
			if let Some(rf) = &variant.value {
				if variant.attrs.contains_key("@extension") {
					appendf!(self, "      des.getUInt();\n");
				}
				appendf!(self, "      let v = {};\n", self.get_deserialize_ref(rf));
				appendf!(self, "      return new this(v);\n");
			} else {
				appendf!(self, "      return new this();\n");
			}
			appendf!(self, "    }}\n"); // deserialize
			appendf!(self, "    get() {{\n");
			if let Some(..) = &variant.value {
				appendf!(self, "      return [this.discriminant, this.value.get()];\n");
			} else {
				appendf!(self, "      return [this.discriminant, undefined];\n");
			}
			appendf!(self, "    }}\n"); // get
			appendf!(self, "  }};\n"); // class
		}
	}
	pub fn codegen(mut self) -> String {
		if !self.def.includes_common {
			panic!("javascript codegen without `include common` is not implemented")
		}
		appendf!(self, "// Notice: Javascript code generation is currently very\n");
		appendf!(self, "// barebones and may break.\n");
		appendf!(self, "//\n");
		appendf!(self, "// This file was automatically generated by pbd.\n");
		appendf!(self, "// It's best you don't change anything.\n\n");
		appendf!(self, "import {{\n");
		appendf!(self, "  ArrayBufferSerializer, ArrayBufferDeserializer,\n");
		appendf!(self, "  PBType, UInt, U8, U16, U32, I32, U64, I64,\n");
		appendf!(self, "  F32, F64, PBString, PBBytes, PBArray, Optional,\n");
		appendf!(self, "  PBBoolean, PBMap, KeyPair, Done, generic\n");
		appendf!(self, "}} from \"{}\";\n\n", self.import_path); // import

		for ty in &self.def.types {
			if ty.get_attrs().contains_key("@builtin") || self.is_builtin(ty.get_name().0) {
				continue;
			}
			let type_name = self.get_name(ty.to_ex());
			// TODO: allow for non-common support
			match ty {
				PBTypeDef::Struct { fields, generic_params, .. } => {
					appendf!(self, "export class {type_name} extends PBType {{\n");
					self.gen_fields_construct(fields, generic_params);
					appendf!(self, "\n");
					self.gen_fields_serialize(ty.to_ex(), fields);
					appendf!(self, "\n");
					self.gen_fields_deserialize(ty.to_ex(), generic_params, fields);
					appendf!(self, "\n");
					appendf!(self, "}}\n"); // class
				}
				PBTypeDef::Enum { variants, generic_params, .. } => {
					appendf!(self, "export class {type_name} extends PBType {{\n");
					self.gen_variants_subclasses(generic_params, variants, &type_name);
					appendf!(self, "\n");
					appendf!(self, "  constructor() {{\n");
					appendf!(self, "    super();\n");
					appendf!(self, "    if (new.target == {type_name})\n");
					appendf!(self, "      throw new TypeError(\"Enum class is not constructable\");\n");
					appendf!(self, "  }}\n");
					appendf!(self, "  serialize() {{\n");
					appendf!(self, "    throw new TypeError(\"Enum class is not serializable\");\n");
					appendf!(self, "  }}\n");
					appendf!(self, "  static deserialize(des{}) {{\n",
						self.get_generic_params(generic_params));
					appendf!(self, "    let discriminant = des.getU8();\n");
					appendf!(self, "    switch (discriminant) {{\n");
					let mut default = None;
					for variant in variants {
						if variant.attrs.contains_key("@default") {
							default = Some(variant);
						}
						appendf!(self, "      case {}: {{\n", variant.discriminant);
						if variant.value.is_some() {
							appendf!(self, "        return {type_name}.{}.deserialize(des{});\n",
								variant.name,
								self.get_generic_params(generic_params));
						} else {
							appendf!(self, "        return new {type_name}.{}();\n",
								variant.name);
						}
						appendf!(self, "      }};\n"); // case
					}
					appendf!(self, "      default: {{\n");
					if let Some(def) = default {
						appendf!(self, "        des.skipBytes();\n");
						appendf!(self, "        return new {type_name}.{}();\n",
							def.name);
					} else {
						appendf!(self,
							"        throw new RangeError(\"Invalid discriminant; enum is not extensible\")\n");
					}
					appendf!(self, "      }};\n"); // case
					appendf!(self, "    }}\n"); // switch
					appendf!(self, "  }}\n"); // deserialize
					appendf!(self, "}}\n"); // class
				}
				PBTypeDef::Alias { alias, generic_params, .. } => {
					let alias_name = self.get_name(alias.to_ex());
					appendf!(self, "// Important: this is an alias, so you might need to use\n");
					appendf!(self, "// the boxing values instead of providing them directly\n");
					appendf!(self, "export class {type_name} extends {alias_name} {{\n");
					appendf!(self, "  constructor(...things) {{\n");
					appendf!(self, "    super(...things);\n");
					appendf!(self, "  }}\n"); // constructor
					appendf!(self, "  static deserialize(des{}) {{\n",
						self.get_generic_params(generic_params));
					appendf!(self, "    return Object.setPrototypeOf(\n");
					appendf!(self, "      {alias_name}.deserialize(des{}),\n",
						self.get_generic_args_deserialize(&alias.generics));
					appendf!(self, "      {type_name}.prototype\n");
					appendf!(self, "    );\n"); // setPrototypeOf
					appendf!(self, "  }}\n"); // deserialize
					appendf!(self, "}}\n"); // class
				}
			}
		}

		self.buffer
	}
}