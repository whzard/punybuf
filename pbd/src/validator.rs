use std::{collections::HashMap, fmt::Display, u32};

use crate::{
	errors::{
		Diagnostic, ErrorInfo, PunybufError, diagnostic, parser_err, pb_err
	}, flattener::{
		PB_CRC, PBCommandArg, PBCommandDef, PBEnumVariant,
		PBField, PBFieldFlag, PBTypeDef, PBTypeRef, PunybufDefinition,
		maybe_anon
	}, lexer::Span,
};

const COMMON_TYPES: [&str; 16] = [
	"Void",
	"U8",
	"U16",
	"U32",
	"U64",
	"I32",
	"I64",
	"UInt",
	"Array",
	"Bytes",
	"String",
	"Map",
	"KeyPair",
	"Done",
	"Boolean",
	"Optional",
];

enum FlagsAttrError<'a> {
	NoAttribute(&'a PBTypeDef),
	AliasGeneric {
		typedef: &'a PBTypeDef,
		ref_to_generic: (&'a String, &'a Span)
	},
	Other(PunybufError)
}

enum ReferenceDefinition<'a> {
	TopLevelDecl(&'a PBTypeDef),
	GenericParam(Span)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThingKind {
	Command,
	Type
}

pub enum Owner<'a> {
	TypeOwner(&'a PBTypeDef),
	CommandOwner(&'a PBCommandDef)
}

impl<'a> Owner<'a> {
	fn get_name(&self) -> (&str, &Span) {
		match self {
			Owner::CommandOwner(cmd) => (&cmd.name, &cmd.name_span),
			Owner::TypeOwner(tp) => tp.get_name()
		}
	}
	fn get_inline_owner(&self) -> Option<&(String, Span)> {
		match self {
			Owner::TypeOwner(tp) => tp.get_inline_owner(),
			Owner::CommandOwner(_) => None
		}
	}
	fn get_attrs(&self) -> &HashMap<String, Option<String>> {
		match self {
			Owner::TypeOwner(tp) => tp.get_attrs(),
			Owner::CommandOwner(cmd) => &cmd.attrs
		}
	}
	fn get_layer(&self) -> &u32 {
		match self {
			Self::TypeOwner(tp) => tp.get_layer(),
			Self::CommandOwner(cmd) => &cmd.layer
		}
	}
}

#[derive(PartialEq, Eq)]
enum SeenNameType {
	Field, Flag
}

impl Display for SeenNameType {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(match self {
			Self::Field => "field",
			Self::Flag => "flag"
		})?;
		Ok(())
	}
}

pub struct PunybufValidator<'pbd> {
	pub definition: &'pbd PunybufDefinition,
	context_generic_params: Vec<(&'pbd str, &'pbd Span)>,
	max_layer: u32,
}

impl<'d> PunybufValidator<'d> {
	/// Returns Ok(maximum amount of flags)
	fn follow_to_flags_attr<'a>(
		&'a self, decl: &'a PBTypeDef,
		owner: &Owner, tries: usize
	) -> Result<usize, FlagsAttrError<'a>> {
		if tries >= 200 {
			return Err(FlagsAttrError::Other(
				pb_err!(
					owner.get_name().1,
					format!("reached limit for `@flags` evaluation for a field in this struct - \
					either you have ~200 aliases, which is cursed, ..."),
					after_error: vec![
						diagnostic!(Error,
							decl.get_name().1.clone(),
							format!("...or `{}` is part of a cyclic alias", decl.get_name().0)
						)
					]
				)
			));
		}
		match decl {
			PBTypeDef::Enum { attrs, .. } |
			PBTypeDef::Struct { attrs, ..} => {
				let Some(n) = attrs.get(&"@flags".to_string()) else {
					return Err(FlagsAttrError::NoAttribute(decl));
				};
				let Some(Ok(n)) = n.as_ref().map(|x| x.trim().parse::<usize>()) else {
					return Err(FlagsAttrError::Other(
						pb_err!(
							decl.get_name().1,
							format!("the `@flags` attribute on this type doesn't put a limit on how many flags are possible"),
							after_error: vec![
								diagnostic!(Info,
									owner.get_name().1.clone(),
									format!("`{}` is mentioned here", decl.get_name().0)
								)
							]
						)
					));
				};
				Ok(n)
			}
			PBTypeDef::Alias { attrs, alias, generic_params, generic_span, .. } => {
				if let Some(n) = attrs.get(&"@flags".to_string()) {
					let Some(Ok(n)) = n.as_ref().map(|x| x.trim().parse::<usize>()) else {
						return Err(FlagsAttrError::Other(
							pb_err!(
								decl.get_name().1,
								format!("the `@flags` attribute on this type must put a limit on how many flags are possible"),
								after_error: vec![
									diagnostic!(Info,
										owner.get_name().1.clone(),
										format!("`{}` is mentioned here", decl.get_name().0)
									)
								]
							)
						));
					};
					Ok(n)
				} else if attrs.contains_key(&"@builtin".to_string()) {
					return Err(FlagsAttrError::NoAttribute(decl));
				} else {
					let generics = generic_params.iter().map(|n| (n.as_str(), generic_span)).collect();

					// Aliases cannot resolve to `Void` anyway
					let def = self.validate_reference_void(
						alias,
						owner,
						Some(&generics)
					).map_err(|pbe| FlagsAttrError::Other(pbe))?;

					match def {
						ReferenceDefinition::GenericParam(_) => {
							Err(FlagsAttrError::AliasGeneric {
								typedef: &decl,
								ref_to_generic: (&alias.reference, &alias.reference_span)
							})
						}
						ReferenceDefinition::TopLevelDecl(decl) => {
							self.follow_to_flags_attr(decl, owner, tries + 1)
						}
					}
				}
			}
		}
	}
	/// Finds the type with the name `name` and the highest layer, at most
	/// `limit_layer`. Note that `limit_layer` may be a layer never appearing in
	/// the definition, like `u32::MAX`.
	fn find_type_by_name(&self, name: &str, limit_layer: u32) -> Option<&PBTypeDef> {
		let mut candidate: Option<&PBTypeDef> = None;
		for ty in &self.definition.types {
			if ty.get_name().0 != name { continue }
			if ty.get_layer() == &limit_layer {
				return Some(ty)
			}
			if limit_layer >= self.max_layer && ty.get_layer() == &self.max_layer {
				return Some(ty)
			}
			if let Some(current) = candidate && ty.get_layer() > current.get_layer() {
				candidate = Some(ty)
			}
			if let None = candidate && *ty.get_layer() <= limit_layer {
				candidate = Some(ty)
			}
		}
		candidate
	}
	/// Validates a reference that cannot be `Void`. Returns either that
	/// the reference is a generic parameter or a top-level declaration.
	fn validate_reference(&self, refr: &PBTypeRef, owner: &Owner) -> 
		Result<ReferenceDefinition<'_>, PunybufError> 
	{
		if refr.reference == "Void" {
			return Err(parser_err!(
				refr.reference_span,
				"the reserved type `Void` is only allowed in command returns"
			));
		}
		self.validate_reference_void(refr, owner, None)
	}
	/// Validates a reference that may be `Void`. Returns either that
	/// the reference is a generic parameter or a top-level declaration.
	fn validate_reference_void(
		&self, refr: &PBTypeRef,
		owner: &Owner, override_generic_params: Option<&Vec<(&str, &Span)>>
	) -> Result<ReferenceDefinition<'_>, PunybufError> {
		let generic_params = override_generic_params.unwrap_or(&self.context_generic_params);

		if let Some(generic_ref) = generic_params.iter().find(|g| *g.0 == refr.reference) {
			if !refr.generics.is_empty() {
				return Err(pb_err!(
					refr.generic_span,
					format!("cannot provide generic arguments to a generic parameter"),
					after_error: vec![
						diagnostic!(Info,
							generic_ref.1.clone(),
							format!("generic parameters defined here")
						)
					]
				));
			}

			if let Some(decl) = self.find_type_by_name(&refr.reference, u32::MAX) {
				match decl {
					PBTypeDef::Alias { .. } => {},
					PBTypeDef::Enum { inline_owner, .. } |
					PBTypeDef::Struct { inline_owner, .. } => 'block: {
						let Some(inline_owner) = inline_owner else {
							break 'block;
						};
						if inline_owner.0 != *owner.get_name().0 {
							break 'block;
						}

						return Err(pb_err!(
							refr.reference_span,
							format!(
								"private declaration of `{}` conflicts with a generic parameter",
								refr.reference
							),
							after_error: vec![
								diagnostic!(Info,
									generic_ref.1.clone(),
									format!(
										"generic parameters, including `{}`, are defined here...",
										refr.reference
									)
								),
								diagnostic!(Info,
									decl.get_name().1.clone(),
									format!("...but `{}` is also declared inline here", refr.reference)
								)
							]
						));
					}
				}
			}
			return Ok(ReferenceDefinition::GenericParam(generic_ref.1.clone()));
		}

		match self.find_type_by_name(&refr.reference, *owner.get_layer()) {
			Some(decl) => {
				match decl {
					PBTypeDef::Alias { .. } => {
						// aliases cannot be declared inline
					}
					PBTypeDef::Enum { inline_owner, name_span, .. } |
					PBTypeDef::Struct { inline_owner, name_span, .. } => {
						match inline_owner {
							Some((valid_owner, valid_owner_span)) => {
								if valid_owner != owner.get_name().0 {
									let mut explanation = vec![
										diagnostic!(Info,
											valid_owner_span.clone(),
											format!("inside `{valid_owner}`...")
										),
										diagnostic!(Info,
											name_span.clone(),
											format!("...`{}` is declared privately...", refr.reference)
										),
										diagnostic!(Info,
											owner.get_name().1.clone(),
											format!("...but inside `{}`...", owner.get_name().0)
										),
										diagnostic!(Error,
											refr.reference_span.clone(),
											format!(
												"...`{}` is referenced, outside of `{valid_owner}`",
												refr.reference
											)
										)
									];

									match owner.get_inline_owner() {
										None => {}
										Some(owner_of_owner) => if owner_of_owner.0 == refr.reference ||
											owner_of_owner.0 == *valid_owner
										{
											explanation.push(diagnostic!(Info,
												owner_of_owner.1.clone(),
												format!("info: even though inside `{}`...", owner_of_owner.0)
											));
											explanation.push(diagnostic!(Info,
												owner.get_name().1.clone(),
												format!(
													"...`{}` is also declared privately...",
													owner.get_name().0
												)
											));
											explanation.push(diagnostic!(Error,
												refr.reference_span.clone(),
												format!(
													"...you may reference `{}` only directly from inside `{valid_owner}`, \
													not from `{}`",
													refr.reference, owner.get_name().0
												)
											));
										}
									}

									explanation.push(diagnostic!(Tip,
										name_span.clone(),
										format!(
											"tip: put `=` after `{}` \
											to let it be used in other places",
											refr.reference
										)
									));

									return Err(pb_err!(
										refr.reference_span,
										format!(
											"type `{}` is private and cannot be referenced outside `{valid_owner}`",
											refr.reference
										),
										ErrorInfo::instead(explanation)
									));
								}
							}
							None => {}
						}
					},
				}

				let (decl_generic_params, decl_generic_span) = decl.get_generics();
				if decl_generic_params.len() > refr.generics.len() {
					let not_provided = decl_generic_params.split_at(refr.generics.len()).1;
					return Err(pb_err!(
						if refr.generic_span == Span::impossible() { refr.reference_span.clone() }
						else { refr.generic_span.clone() },

						format!(
							"type `{}` takes {} generic arguments, but only {} were provided",
							refr.reference, decl_generic_params.len(), refr.generics.len()
						),

						ErrorInfo::instead(vec![
							diagnostic!(Info,
								decl_generic_span.clone(),
								format!("generic parameters for `{}` are defined here", refr.reference)
							),
							if refr.generic_span == Span::impossible() {
								diagnostic!(Error,
									refr.reference_span.clone(),
									format!("no generic arguments (`< ... >`) provided at all")
								)
							} else {
								diagnostic!(Error,
									refr.generic_span.clone(),
									format!("missing generic arguments: `{}`", not_provided.join("`, `"))
								)
							},
						])
					));
				}
				if decl_generic_params.len() < refr.generics.len() {
					return Err(pb_err!(
						if refr.generic_span == Span::impossible() { refr.reference_span.clone() }
						else { refr.generic_span.clone() },
						format!(
							"type `{}` takes only {} generic arguments, but {} were provided",
							refr.reference, decl_generic_params.len(), refr.generics.len()
						),
						after_error: vec![
							if *decl_generic_span == Span::impossible() {
								diagnostic!(Info,
									decl.get_name().1.clone(),
									format!("`{}` takes no generics (`< ... >`)", refr.reference)
								)
							} else {
								diagnostic!(Info,
									decl_generic_span.clone(),
									format!("generic parameters for `{}` are defined here", refr.reference)
								)
							},
						]
					));
				}

				for x in &refr.generics {
					self.validate_reference_void(x, owner, override_generic_params)?;
				}

				Ok(ReferenceDefinition::TopLevelDecl(decl))
			},
			None => {
				if let Some(decl) = self.find_type_by_name(&refr.reference, u32::MAX) {
					return Err(pb_err!(
						refr.reference_span,
						format!("type `{}` cannot be referenced from a lower layer", refr.reference),
						ErrorInfo::instead(vec![
							diagnostic!(Info,
								owner.get_name().1.clone(),
								format!(
									"`{}` is declared at layer {}...",
									owner.get_name().0, owner.get_layer()
								)
							),
							diagnostic!(Error,
								refr.reference_span.clone(),
								format!("...and references `{}`...", refr.reference)
							),
							diagnostic!(Info,
								decl.get_name().1.clone(),
								format!(
									"...but `{}` is first declared at layer {} and doesn't exist at layer {}",
									decl.get_name().0,
									decl.get_layer(),
									owner.get_layer()
								)
							),
						])
					));
				}
				if COMMON_TYPES.iter().find(|x| *x == &refr.reference).is_some() {
					return Err(pb_err!(
						refr.reference_span,
						format!(
							"cannot find type `{}` in scope, perhaps you forgot to `include common`?",
							refr.reference
						)
					));
				}
				if let Some(cmd) = self.definition.commands.iter()
					.find(|c| c.name == refr.reference)
				{
					return Err(pb_err!(
						refr.reference_span,
						format!(
							"cannot find type `{}` in scope",
							refr.reference
						),
						after_error: vec![
							diagnostic!(Tip,
								cmd.name_span.clone(),
								format!(
									"tip: `{}` is defined here as a command, \
									but types cannot reference commands",
									cmd.name
								)
							)
						]
					));
				}
				Err(pb_err!(
					refr.reference_span,
					format!("cannot find type `{}` in scope", refr.reference)
				))
			}
		}
	}
	/// Validates that each generic parameter is declared only one time
	pub fn validate_generic_params(params: &Vec<String>, span: &Span) -> Result<(), PunybufError> {
		let mut declared_params: Vec<&str> = vec![];
		for ga in params {
			if declared_params.contains(&ga.as_str()) {
				return Err(pb_err!(
					span,
					format!("generic parameter `{ga}` defined multiple times")
				));
			}
			declared_params.push(ga);
		}
		Ok(())
	}
	fn validate_flags<'n, 'f: 'n>(
		&self, owner: &Owner, field: &PBField,
		// TODO: maybe just unwrap the flags from the field?
		flags: &'f Vec<PBFieldFlag>,
		non_exhausted_field: Option<&PBField>,
		seen_names: &mut Vec<(&'n str, &'n Span, SeenNameType)>
	)
		-> Result<(), PunybufError>
	{
		let is_sealed = owner.get_attrs().contains_key("@sealed");
		let mut extension_begin = None::<(&str, &Span)>;

		for flag in flags {
			if let Some(dupe) = seen_names.iter().find(|n| *n.0 == flag.name) {
				let mut expl = ErrorInfo::instead(vec![
					diagnostic!(Info,
						dupe.1.clone(),
						format!(
							"{} `{}` defined here first",
							dupe.2,
							dupe.0
						)
					),
					diagnostic!(Error,
						flag.name_span.clone(),
						format!("`{}` defined here again", dupe.0)
					),
				]);
				if dupe.2 != SeenNameType::Flag {
					expl.after_error.push(diagnostic!(Info,
						owner.get_name().1.clone(),
						format!(
							"note: flags and struct fields share the namespace `{}`",
							owner.get_name().0
						)
					));
				}
				return Err(pb_err!(
					flag.name_span,
					format!("name `{}` defined multiple times", flag.name),
					expl
				));
			}
			seen_names.push((&flag.name, &flag.name_span, SeenNameType::Flag));

			if is_sealed && flag.attrs.contains_key("@extension") {
				return Err(pb_err!(
					flag.name_span,
					format!("tried to extend a `@sealed` struct"),
					display_error: false, 
					before_error: (vec![
						diagnostic!(Info,
							owner.get_name().1.clone(),
							format!("`{}` marked as `@sealed` here...", owner.get_name().0)
						),
						diagnostic!(Error,
							flag.name_span.clone(),
							format!("...but contains an `@extension` flag here")
						),
						diagnostic!(Info,
							Span::impossible(),
							format!("note: `@extension` and `@sealed` are incompatible")
						)
					])
				));
			}

			if flag.attrs.contains_key("@extension") {
				if owner.get_attrs().contains_key("@extension_flags") {
					return Err(pb_err!(
						flag.name_span,
						format!("an `@extension` flag cannot be defined on an \
						`@extension_flags` field."),
						after_error: vec![
							diagnostic!(Info,
								owner.get_name().1.clone(),
								format!("`@extension_flags` marked here")
							)
						]
					));
				}
				if let Some(non_ex) = non_exhausted_field && flag.value.is_some() {
					return Err(pb_err!(
						non_ex.name_span,
						format!(
							"blocked extending of {}",
							maybe_anon!(non_ex, "flag field `{}`", "an anonymous flag field")
						),
						ErrorInfo::instead(vec![
							diagnostic!(Info,
								non_ex.name_span.clone(),
								format!(
									"this flag field is not exhausted, \
									meaning more `@extension`s can be \
									added to it"
								)
							),
							diagnostic!(Info,
								field.name_span.clone(),
								format!(
									"in this flag field..."
								)
							),
							diagnostic!(Error,
								flags.last()
									.map(|x| x.name_span.clone())
									.unwrap_or(Span::impossible()),
								format!(
									"...this `@extension` means that {} cannot be \
									extended in a backwards compatible way",
									maybe_anon!(non_ex, "`{}`", "the previous flag field")
								)
							),
							diagnostic!(Tip,
								non_ex.name_span.clone(),
								format!(
									"tip: add the extensions to this \
									flag field instead or mark it \
									`@sealed` to prevent further extensions \
									on it"
								)
							),
						])
					));
				}
				extension_begin = Some((&flag.name, &flag.name_span));
			} else if let Some((_, ext_span)) = extension_begin {
				return Err(pb_err!(
					flag.name_span,
					format!("a regular flag cannot follow an `@extension` flag"),
					after_error: vec![
						diagnostic!(Info,
							ext_span.clone(),
							format!("this `@extension` flag is before `{}`", flag.name)
						)
					]
				));
			}

			if let Some(refr) = &flag.value {
				self.validate_reference(refr, owner)?;
			}
		}
		Ok(())
	}
	pub fn validate_struct(&mut self, owner: &Owner, fields: &Vec<PBField>) -> Result<(), PunybufError> {
		let mut seen_names: Vec<(&str, &Span, SeenNameType)> = vec![];
		let mut non_exhausted_field: Option<&PBField> = None;
		for field in fields {
			if field.attrs.contains_key("@extension") {
				return Err(pb_err!(
					field.name_span,
					format!("`@extension`s are only allowed to be defined on flags")
				));
			}
			if let Some(already_decl) = seen_names.iter().find(|n| *n.0 == field.name) {
				let mut expl = ErrorInfo::instead(vec![
					diagnostic!(Info,
						already_decl.1.clone(),
						format!(
							"{} `{}` defined here first",
							already_decl.2,
							already_decl.0
						)
					),
					diagnostic!(Error,
						field.name_span.clone(),
						format!("`{}` defined here again", already_decl.0)
					),
				]);
				if already_decl.2 != SeenNameType::Field {
					expl.after_error.push(diagnostic!(Info,
						owner.get_name().1.clone(),
						format!(
							"note: flags and struct fields share the namespace `{}`",
							owner.get_name().0
						)
					));
				}
				return Err(pb_err!(
					already_decl.1,
					format!("name `{}` defined multiple times", already_decl.0),
					expl
				));
			}
			seen_names.push((&field.name, &field.name_span, SeenNameType::Field));

			let field_ref_def = self.validate_reference(&field.value, owner)?;
			if let Some(flags) = &field.flags {
				let field_ref_decl = match field_ref_def {
					ReferenceDefinition::TopLevelDecl(x) => x,
					ReferenceDefinition::GenericParam(span) => {
						return Err(pb_err!(
							field.value.reference_span,
							format!("flag fields' types must be marked `@flags`, \
							but `{}` is a generic parameter and cannot be constrained", field.value.reference),
							after_error: vec![
								diagnostic!(Info,
									span.clone(),
									format!("generic parameters for `{}` defined here", owner.get_name().0)
								)
							]
						));
					}
				};
				let decl_span = match field_ref_decl {
					PBTypeDef::Alias { name_span, .. } |
					PBTypeDef::Struct { name_span, .. } |
					PBTypeDef::Enum { name_span, .. } => name_span,
				};
				// TODO: this code is ugly
				let mut prev_non_exhausted_field = None;
				match self.follow_to_flags_attr(field_ref_decl, owner, 0) {
					Ok(max_amount) => if flags.len() > max_amount {
						return Err(pb_err!(
							field.name_span,
							format!(
								"too many flags ({}); maximum amount of flags for `{}` is {max_amount}",
								flags.len(),
								field.value.reference
							),
							after_error: vec![
								diagnostic!(Info,
									field.value.reference_span.clone(),
									format!(
										"the maximum amount of flags is bounded by type `{}`",
										field.value.reference
									)
								)
							]
						));
					} else if flags.len() < max_amount &&
						!field.attrs.contains_key("@extension_flags") &&
						!field.attrs.contains_key("@sealed")
					{
						prev_non_exhausted_field = non_exhausted_field;
						non_exhausted_field = Some(field);
					}
					Err(FlagsAttrError::Other(pbe)) => return Err(pbe),
					Err(FlagsAttrError::NoAttribute(decl)) => {
						let mut after_error: Vec<Diagnostic> = vec![
							diagnostic!(Info,
								decl_span.clone(),
								format!(
									"`{}` is defined here, without the `@flags` attribute",
									field.value.reference
								)
							)
						];
						if *decl.get_name().0 != field.value.reference {
							after_error.push(
								diagnostic!(Info,
									decl.get_name().1.clone(),
									format!(
										"...this alias leads to `{}`, also without the `@flags` attribute",
										decl.get_name().0
									)
								)
							);
						}
						return Err(pb_err!(
							field.value.reference_span,
							format!(
								"flag fields' types must be marked `@flags`, `{}` is not",
								field.value.reference
							),
							after_error: after_error
						))
					}
					Err(FlagsAttrError::AliasGeneric { typedef, ref_to_generic }) => {
						let mut after_error: Vec<Diagnostic> = vec![
							diagnostic!(Info,
								decl_span.clone(),
								format!(
									"`{}` is defined here, without the `@flags` attribute...",
									field.value.reference
								)
							)
						];
						if *typedef.get_name().0 != field.value.reference {
							after_error.push(
								diagnostic!(Info,
									typedef.get_name().1.clone(),
									format!(
										"...this alias leads to `{}`, also without the `@flags` attribute...",
										typedef.get_name().0
									)
								)
							);
						}
						after_error.push(
							diagnostic!(Info,
								typedef.get_generics().1.clone(),
								format!("...which defines its generic parameters here...")
							)
						);
						after_error.push(
							diagnostic!(Info,
								ref_to_generic.1.clone(),
								format!(
									"...and later aliases to `{}`, which cannot be constrained as `@flags`",
									ref_to_generic.0
								)
							)
						);
						return Err(pb_err!(
							field.value.reference_span.extend(&field.value.generic_span),
							format!(
								"flag fields' types must be marked `@flags`, cannot verify if `{}< ... >` is",
								field.value.reference
							),
							after_error: after_error
						))
					},
				}
				self.validate_flags(
					owner, field, flags,
					prev_non_exhausted_field, &mut seen_names
				)?;
			}
		}

		let sealed = owner.get_attrs().contains_key("@sealed");
		for (i, field) in fields.iter().enumerate() {
			if field.attrs.contains_key("@extension_flags") {
				if sealed {
					return Err(pb_err!(
						field.name_span,
						format!(
							"tried to extend a `@sealed` struct"
						),
						ErrorInfo::instead(vec![
							diagnostic!(Info,
								owner.get_name().1.clone(),
								format!(
									"`{}` marked as `@sealed` here...",
									owner.get_name().0
								)
							),
							diagnostic!(Error,
								field.name_span.clone(),
								format!(
									"...but contains an `@extension_flags` \
									field here",
								)
							),
							diagnostic!(Info,
								Span::impossible(),
								format!(
									"note: `@extension_flags` and \
									`@sealed` are incompatible",
								)
							),
						])
					))
				}
				if i < fields.len() - 1 {
					// This also prevents users from defining
					// multiple @extension_flags
					return Err(pb_err!(
						field.name_span,
						format!(
							"`@extension_flags` must always be the \
							last field in the struct, {} is not",
							maybe_anon!(field, "`{}`", "this anonymous field")
						)
					))
				}
				if let Some(non_ex) = non_exhausted_field {
					return Err(pb_err!(
						field.name_span,
						format!(
							"cannot mark {} as \
							@extension_flags, because not all flag \
							fields on `{}` are exhausted",
							maybe_anon!(field, "field `{}`", "this anonymous field"),
							owner.get_name().0
						),
						after_error: vec![
							diagnostic!(Info,
								owner.get_name().1.clone(),
								format!(
									"`{}` is defined here", owner.get_name().0
								)
							),
							diagnostic!(Tip,
								non_ex.name_span.clone(),
								format!(
									"tip: add more `@extension` flags to \
									{}, which has not yet been exhausted, \
									or mark it `@sealed` to prevent further \
									extensions on it",
									maybe_anon!(non_ex, "`{}`", "this field")
								)
							),
						]
					));
				}
				if field.flags.is_none() {
					return Err(pb_err!(
						field.name_span,
						format!(
							"fields marked `@extension_flags` must be flag fields"
						)
					))
				}
			}
		}
		return Ok(());
	}
	pub fn validate_enum(&mut self, owner: &Owner, variants: &Vec<PBEnumVariant>) -> Result<(), PunybufError> {
		let mut default_variant = None::<&PBEnumVariant>;
		let mut extension_discriminant = None::<u8>;

		let mut seen_names: Vec<(&str, &Span)> = vec![];
		for variant in variants {
			if let Some(already_decl) = seen_names.iter().find(|n| *n.0 == variant.name) {
				return Err(pb_err!(
					variant.name_span,
					format!("enum variant `{}` defined multiple times", already_decl.0),
					ErrorInfo::instead(vec![
						diagnostic!(Info,
							already_decl.1.clone(),
							format!("`{}` defined here first", already_decl.0)
						),
						diagnostic!(Error,
							variant.name_span.clone(),
							format!("`{}` defined here again", already_decl.0)
						),
					])
				));
			}
			seen_names.push((&variant.name, &variant.name_span));

			// TODO: validate the discriminant
			// (right now, you can't set your own so it's fine)

			if variant.attrs.contains_key("@default") {
				if let Some(already_default) = default_variant {
					return Err(pb_err!(
						variant.name_span,
						format!("an enum can only have one `@default` variant"),
						ErrorInfo::instead(vec![
							diagnostic!(Info,
								already_default.name_span.clone(),
								format!("first `@default` variant defined here")
							),
							diagnostic!(Error,
								variant.name_span.clone(),
								format!("another `@default` variant defined here")
							),
						])
					));
				}
				if variant.attrs.contains_key("@extension") {
					return Err(pb_err!(
						variant.name_span,
						format!("an enum variant cannot both be `@default` and an `@extension`")
					));
				}
				if let Some(val) = &variant.value {
					return Err(pb_err!(
						variant.name_span,
						format!("a `@default` enum variant cannot have an associated type"),
						after_error: vec![
							diagnostic!(Info,
								val.reference_span.clone(),
								format!("the associated type is defined here")
							)
						]
					));
				}
				default_variant = Some(variant);
			}

			if variant.attrs.contains_key("@extension") {
				// right now, since all enum variants are
				// sequential, a @default key must always come before
				// @extensions
				if default_variant.is_none() {
					return Err(pb_err!(
						variant.name_span,
						format!("an `@extension` variant cannot be defined without a `@default` variant present")
					));
				};
				extension_discriminant = Some(variant.discriminant);

			} else if let Some(extension_discriminant) = extension_discriminant {
				if extension_discriminant < variant.discriminant {
					return Err(pb_err!(
						variant.name_span,
						format!("a regular enum variant cannot follow an `@extension` one")
					));
				}
			}

			if let Some(value) = &variant.value {
				self.validate_reference(value, owner)?;
			}
		};
		Ok(())
	}
	pub fn validate_type(&mut self, tp: &'d PBTypeDef) -> Result<(), PunybufError> {
		let (attrs, generic_params, generic_span) = match tp {
			PBTypeDef::Alias { attrs, generic_params, generic_span, .. } |
			PBTypeDef::Enum { attrs, generic_params, generic_span, .. } |
			PBTypeDef::Struct { attrs, generic_params, generic_span, .. }
				=> (attrs, generic_params, generic_span)
		};
		Self::validate_generic_params(generic_params, generic_span)?;
		if attrs.contains_key("@builtin") {
			// Builtins aren't checked because whatever you write inside them
			// doesn't matter as they're meant to be constructed outside
			// of the punybuf realm
			return Ok(());
		}

		self.context_generic_params = generic_params.iter().map(|n| (n.as_str(), generic_span)).collect();

		let mut is_alias = false;

		match tp {
			PBTypeDef::Alias { alias, .. } => {
				self.validate_reference(alias, &Owner::TypeOwner(tp))?;
				is_alias = true;
			}
			PBTypeDef::Enum { variants, .. } => {
				self.validate_enum(&Owner::TypeOwner(tp), variants)?;
			}
			PBTypeDef::Struct { fields, .. } => {
				self.validate_struct(&Owner::TypeOwner(tp), fields)?;
			}
		}

		if tp.get_attrs().contains_key("@resolve") && !is_alias {
			return Err(pb_err!(
				tp.get_name().1,
				format!("only aliases may be marked as `@resolve`")
			));
		}

		self.context_generic_params = vec![];
		Ok(())
	}
	pub fn validate_command(&mut self, cmd: &'d PBCommandDef) -> Result<(), PunybufError> {
		match &cmd.argument {
			PBCommandArg::Struct { fields } => {
				self.validate_struct(&Owner::CommandOwner(cmd), fields)?;
			}
			PBCommandArg::Ref(rf) => {
				self.validate_reference(rf, &Owner::CommandOwner(cmd))?;
			}
			PBCommandArg::None => {}
		};

		self.validate_reference_void(&cmd.ret, &Owner::CommandOwner(cmd), None)?;

		if cmd.ret.reference == "Void" && cmd.err.len() > 0 {
			return Err(pb_err!(
				cmd.err_span,
				format!("commands that return `Void` cannot respond with errors"),
				after_error: vec![
					diagnostic!(Info,
						cmd.ret.reference_span.clone(),
						format!("`{}` is said to return `Void` here", cmd.name)
					)
				]
			));
		}
		self.validate_enum(&Owner::CommandOwner(cmd), &cmd.err)?;

		Ok(())
	}
	/// Validates the Punybuf definition further, catching things like
	/// re-declarations, references to private inline declarations, and stuff like that
	/// 
	/// Known issue: does not catch self-referential types.
	pub fn validate(&mut self) -> Result<(), PunybufError> {
		let mut declared_things: Vec<(&str, &u32, &Span, ThingKind)> = vec![];
		for tp in &self.definition.types {
			if let Some(already_decl) = declared_things.iter().find(|x| x.0 == tp.get_name().0 && x.1 == tp.get_layer()) {
				return Err(pb_err!(
					already_decl.2,
					format!("`{}` declared multiple times", already_decl.0),
					ErrorInfo::instead(vec![
						diagnostic!(Info,
							already_decl.2.clone(),
							format!("`{}` declared here first", already_decl.0)
						),
						diagnostic!(Error,
							tp.get_name().1.clone(),
							format!("`{}` declared here again", already_decl.0)
						),
					])
				));
				// checking for kinds of things doesn't matter here since at that point there can't be any commands in already_decl
			}
			let attrs = tp.get_attrs();
			let name = tp.get_name();
			if name.0 == "Void" && !attrs.contains_key("@void") {
				return Err(parser_err!(
					name.1, "cannot declare a reserved type `Void`, unless the `@void` attribute is present"
				));
			}
			declared_things.push((name.0, tp.get_layer(), name.1, ThingKind::Type));
			if name.0 != "Void" {
				self.validate_type(tp)?;
			}
		}

		let mut seen_ids = HashMap::<u32, (&str, &u32, &Span)>::new();
		for cmd in &self.definition.commands {
			if let Some(already_decl) = declared_things
				.iter()
				.find(|x| x.0 == &cmd.name && (x.1 == &cmd.layer || x.3 != ThingKind::Command))
			{
				if already_decl.1 == &cmd.layer {
					return Err(pb_err!(
						already_decl.2,
						format!("`{}` declared multiple times", already_decl.0),
						ErrorInfo::instead(vec![
							diagnostic!(Info,
								already_decl.2.clone(),
								format!("`{}` declared here first", already_decl.0)
							),
							diagnostic!(Error,
								cmd.name_span.clone(),
								format!("`{}` declared here again", already_decl.0)
							),
						])
					));

				} else if already_decl.3 != ThingKind::Command {
					return Err(pb_err!(
						already_decl.2,
						format!("invalid redeclaration of `{}`; even in different layers, \
							types can't become commands (and vice versa)", already_decl.0),
						ErrorInfo::instead(vec![
							diagnostic!(Error,
								already_decl.2.clone(),
								format!(
									"`{}` declared here, in layer {}, as a type",
									already_decl.0, already_decl.1
								)
							),
							diagnostic!(Error,
								cmd.name_span.clone(),
								format!(
									"`{}` declared here, in layer {}, as a command",
									cmd.name, cmd.layer
								)
							),
						])
					));
				}
				unreachable!();
			}
			if cmd.name == "Void" {
				return Err(parser_err!(
					cmd.name_span, "cannot declare a command with the reserved name `Void`"
				));
			}
			declared_things.push((&cmd.name, &cmd.layer, &cmd.name_span, ThingKind::Command));
			self.validate_command(cmd)?;

			if let Some((other_name, other_layer, other_span)) =
				seen_ids.remove(&cmd.command_id)
			{
				#[allow(unused_parens)]
				if (
					PB_CRC.checksum(format!("{}.{}", other_name, other_layer).as_bytes()) ==
					PB_CRC.checksum(format!("{}.{}", cmd.name, cmd.layer).as_bytes())
				) {
					return Err(pb_err!(
						cmd.name_span,
						"by some miracle, two commands produce the same crc32 checksum, \
							and thus, have the same command ID".to_string(),
						ErrorInfo::instead(vec![
							diagnostic!(Info,
								other_span.clone(),
								format!("command {other_name} of layer {other_layer}: \
									`crc32(\"{other_name}.{other_layer}\") -> {}`", cmd.command_id)
							),
							diagnostic!(Error,
								other_span.clone(),
								format!("command {name} of layer {layer}: \
									`crc32(\"{name}.{layer}\") -> {}`",
									cmd.command_id, name=cmd.name, layer=cmd.layer)
							),
							diagnostic!(Tip,
								Span::impossible(),
								"tip: you can use @name or @id attributes \
								to override the ID".into()
							)
						])
					));
				}
				return Err(pb_err!(
					cmd.name_span,
					"duplicate command IDs".to_string(),
					ErrorInfo::instead(vec![
						diagnostic!(Info,
							other_span.clone(),
							format!(
								"command {other_name} of layer {other_layer} has ID {}",
								cmd.command_id
							)
						),
						diagnostic!(Error,
							cmd.name_span.clone(),
							format!(
								"command {} of layer {} also has ID {}",
								cmd.name, cmd.layer,
								cmd.command_id
							)
						),
						diagnostic!(Tip,
							Span::impossible(),
							"tip: maybe the @name or @id \
							attributes of these commands are in conflict?".into()
						)
					])
				));
			}
			seen_ids.insert(cmd.command_id, (&cmd.name, &cmd.layer, &cmd.name_span));
		}
		for cmd in &self.definition.commands {
			if
				let Some(Some(overridden_name)) = cmd.attrs.get("@name") &&
				let Some(already_decl) = declared_things
					.iter()
					.find(|x| x.0 == overridden_name && x.1 >= &cmd.layer && x.3 == ThingKind::Command)
			{
				return Err(pb_err!(
					already_decl.2,
					format!("commands `{}` and `{}` may get duplicate IDs", cmd.name, already_decl.0),
					ErrorInfo::instead(vec![
						diagnostic!(Info,
							already_decl.2.clone(),
							format!(
								"this command gets the id = \
								crc32(\"{name}.{layer}\")",
								name = already_decl.0,
								layer = already_decl.1,
							)
						),
						diagnostic!(Error,
							cmd.name_span.clone(),
							format!(
								"after layer resolution, \
								the next version of this command may get the id = \
								crc32(\"{overridden_name}.{layer}\") \
								because its name was overriden with @name",
								layer = already_decl.1,
							)
						),
						diagnostic!(Tip,
							cmd.name_span.clone(),
							format!("tip: try removing or changing the @name attribute")
						),
						diagnostic!(Info,
							Span::impossible(),
							format!(
								"info: right now, the punybuf compiler \
								is unable to tell whether any duplicate \
								ids will actually occur, so it's being \
								conservative in this case, sorry!"
							)
						)
					])
				));
			}
		}
		Ok(())
	}
}

impl PunybufDefinition {
	pub(crate) fn as_validator(&self) -> PunybufValidator<'_> {
		let mut max_layer = 0;
		for ty in &self.types {
			if ty.get_layer() > &max_layer {
				max_layer = *ty.get_layer()
			}
		}
		for cmd in &self.commands {
			if cmd.layer > max_layer {
				max_layer = cmd.layer;
			}
		}
		PunybufValidator {
			definition: self,
			context_generic_params: vec![],
			max_layer
		}
	}
	pub(crate) fn validate(&self) -> Result<(), PunybufError> {
		self.as_validator().validate()
	}
}