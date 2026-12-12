use std::fmt::Display;

use crate::{
	ConvertJSON,
	errors::{PunybufError, diagnostic, pb_err},
	flattener::{PBTypeDef, PBTypeRef, PunybufDefinition},
	lexer::Span
};

pub(crate) struct BinaryCompat<'a> {
	prev: PunybufDefinition,
	next: &'a PunybufDefinition
}

// TODO: make this an impl Display for PBTypeRef
fn display_reference(rf: &PBTypeRef) -> String {
	let mut result = rf.reference.clone();
	if rf.is_global && (!rf.is_highest_layer || rf.resolved_layer != Some(0)) {
		result.push_str("#");
		result.push_str(
			&rf.resolved_layer.map(|x| x.to_string())
				.unwrap_or("unknown".into())
		);
	}
	if !rf.is_global {
		result.push_str("(generic)");
	}
	if !rf.generics.is_empty() {
		result.push_str("<");
	}
	for (i, g) in rf.generics.iter().enumerate() {
		if i != 0 { result.push_str(", ") }
		result.push_str(&display_reference(g));
	}
	if !rf.generics.is_empty() {
		result.push_str(">");
	}
	result
}

fn display_layout<'a>(l: &Layout<'a>) -> String {
	if l.is_empty() {
		return "()".into();
	}
	let mut result = String::new();
	for item in l {
		if !result.is_empty() {
			result.push(' ');
		}
		result.push_str(&format!("{item}"));
	}
	result
}

#[derive(Debug)]
enum LayoutUnit<'a> {
	Simple(&'a PBTypeRef),
	Flag {
		item: &'a PBTypeRef,
		/// The index in the parent list
		flag_field_index: usize,
		flag_field_name: &'a str,
		/// The flag number in the flags field
		flag_index: usize,
	},
	/// A UInt responsible for extension guarding
	ExtensionGuard,
	EnumMarker(MaybeEnumMarker),
}

fn compare_refs(lhs: &PBTypeRef, rhs: &PBTypeRef) -> bool {
	// We don't use normal equality because we risk
	// comparing irrelevant units like `is_circular`,
	// which should only change when the bincompat is
	// broken anyways, but it produces weird errors like
	// "extected MyStruct, got MyStruct"
	lhs.is_global == rhs.is_global &&
	lhs.resolved_layer == rhs.resolved_layer &&
	lhs.generics.len() == rhs.generics.len() &&
	lhs.reference == rhs.reference &&
	lhs.generics.iter().enumerate().all(|(i, g)| compare_refs(g, &rhs.generics[i]))
}

impl<'a> PartialEq for LayoutUnit<'a> {
	fn eq(&self, other: &Self) -> bool {
		match (self, other) {
			(Self::Simple(lhs), Self::Simple(rhs)) => {
				compare_refs(lhs, rhs)
			},
			(
				Self::Flag {
					item: litem, flag_index: lindex,
					flag_field_index: lfindex, ..
				},
				Self::Flag {
					item: ritem, flag_index: rindex,
					flag_field_index: rfindex, ..
				}
			) => {
				compare_refs(litem, ritem) &&
				lindex == rindex &&
				lfindex == rfindex
			},
			(Self::EnumMarker(l0), Self::EnumMarker(r0)) => l0 == r0,
			_ => core::mem::discriminant(self) == core::mem::discriminant(other),
		}
	}
}

#[derive(Debug)]
enum MaybeEnumMarker {
	Any, Concrete(usize)
}

impl PartialEq for MaybeEnumMarker {
	fn eq(&self, rhs: &Self) -> bool {
		match (self, rhs) {
			(Self::Any, _) | (_, Self::Any) => true,
			(Self::Concrete(x), Self::Concrete(y)) => {
				x == y
			}
		}
	}
}
impl Eq for MaybeEnumMarker {}

impl From<Option<usize>> for MaybeEnumMarker {
	fn from(value: Option<usize>) -> Self {
		match value {
			None => Self::Any,
			Some(x) => Self::Concrete(x)
		}
	}
}

impl<'a> Display for LayoutUnit<'a> {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::Simple(rf) => {
				write!(f, "{{{}}}", display_reference(rf))?;
			},
			Self::Flag { item, flag_field_name, flag_index, .. } => {
				write!(f, "{flag_field_name}.{flag_index}?({})",
					display_reference(item))?;
			},
			Self::ExtensionGuard => {
				write!(f, "<extensions delimiter>")?;
			},
			Self::EnumMarker(MaybeEnumMarker::Concrete(literal)) => {
				write!(f, "[{literal}]")?;
				// literal.fmt(f)?;
			},
			Self::EnumMarker(MaybeEnumMarker::Any) => {
				write!(f, "[<unhandled enum variant>]")?;
			},
		}
		Ok(())
	}
}

impl<'a> LayoutUnit<'a> {
	fn get_ref(&self) -> Option<&PBTypeRef> {
		use LayoutUnit::*;
		match self {
			Simple(rf) => Some(rf),
			Flag { item, .. } => Some(item),
			ExtensionGuard => None,
			EnumMarker(..) => None,
		}
	}
}

type Layout<'a> = Vec<LayoutUnit<'a>>;

struct EnumVariantLayout<'a> {
	discriminant: u8,
	name: &'a str,
	layout: Layout<'a>,
}

struct EnumLayout<'a> {
	variants: Vec<EnumVariantLayout<'a>>,
	default: Option<Layout<'a>>,
}

fn compile_struct<'a>(definition: &'a PBTypeDef) -> Layout<'a> {
	let PBTypeDef::Struct { attrs, fields, .. } = definition else {
		panic!("not a struct");
	};

	let mut result = vec![];
	let mut indices = vec![];

	for field in fields {
		result.push(LayoutUnit::Simple(&field.value));
		let index = result.len() - 1;
		indices.push(index);
		if let Some(flags) = &field.flags {
			for (i, flag) in flags.iter().enumerate() {
				if flag.attrs.contains_key("@extension") {
					continue;
				}
				if let Some(val) = &flag.value {
					result.push(LayoutUnit::Flag {
						item: val,
						flag_field_index: index,
						flag_field_name: &field.name,
						flag_index: i
					});
				}
			}
		}
	}

	if attrs.contains_key("@sealed") {
		return result;
	}

	result.push(LayoutUnit::ExtensionGuard);

	for (i, field) in fields.iter().enumerate() {
		if let Some(flags) = &field.flags {
			let index = indices[i];
			for (i, flag) in flags.iter().enumerate() {
				if !flag.attrs.contains_key("@extension") {
					continue;
				}
				if let Some(val) = &flag.value {
					result.push(LayoutUnit::Flag {
						item: val,
						flag_field_index: index,
						flag_field_name: &field.name,
						flag_index: i
					});
				}
			}
		}
	}

	result
}

fn compile_enum<'a>(definition: &'a PBTypeDef) -> EnumLayout<'a> {
	let PBTypeDef::Enum { variants, .. } = definition else {
		panic!("not an enum");
	};
	let mut result = vec![];
	let mut has_default = false;
	for variant in variants {
		let mut layout = vec![LayoutUnit::EnumMarker(
			Some(variant.discriminant as _).into()
		)];
		if variant.attrs.contains_key("@extension") {
			layout.push(LayoutUnit::ExtensionGuard);
		}
		if variant.attrs.contains_key("@default") {
			has_default = true;
		}
		if let Some(rf) = &variant.value {
			layout.push(LayoutUnit::Simple(rf));
		}
		result.push(EnumVariantLayout {
			discriminant: variant.discriminant,
			name: &variant.name,
			layout
		});
	}
	EnumLayout {
		variants: result,
		default: if has_default {
			Some(vec![LayoutUnit::EnumMarker(None.into()), LayoutUnit::ExtensionGuard])
		} else {
			None
		}
	}
}

fn check_layouts<'p, 'n>(prev: &Layout<'p>, next: &Layout<'n>, strict: bool)
	-> Result<(), PunybufError>
{
	let mut reached_extensions = false;
	for (i, prev_item) in prev.iter().enumerate() {
		let span = next.get(i.wrapping_sub(1))
			.map(|x| x.get_ref())
			.flatten()
			.map(|r| r.reference_span.extend(&r.generic_span))
			.unwrap_or(Span::impossible());
		let Some(next_item) = next.get(i) else {
			return Err(pb_err!(
				span,
				format!("expected {prev_item}, got nothing at position {i}{}",
					if span == Span::impossible() { "" } else {
						" (after this type)"
					})
			));
		};
		let span = next_item.get_ref()
			.map(|r| r.reference_span.extend(&r.generic_span))
			.unwrap_or(Span::impossible());
		if prev_item != next_item {
			return Err(pb_err!(
				span,
				format!("expected {prev_item}, got {next_item} at position {i}{}",
					if span == Span::impossible() { "" } else {
						" (here)"
					})
			));
		}
		if let LayoutUnit::ExtensionGuard = prev_item {
			reached_extensions = true;
		}
	}
	if !reached_extensions || strict {
		if next.len() > prev.len() {
			let i = prev.len();
			let next_item = &next[i];
			let span = next_item.get_ref()
				.map(|r| r.reference_span.extend(&r.generic_span))
				.unwrap_or(Span::impossible());
			if let LayoutUnit::ExtensionGuard = next_item {
				return Err(pb_err!(
					span,
					format!("extensions appeared at position {i}{}",
						if span == Span::impossible() { "" } else {
							" (after this type)"
						})
				));
			}
			return Err(pb_err!(
				span,
				format!("extra type {next_item} at position {i}{}",
					if span == Span::impossible() { "" } else {
						" (here)"
					})
			));
		}
	}
	Ok(())
}

const EMPTY: &Layout = &vec![];
fn check_enums<'v, 'a>(prev: &'v EnumLayout<'a>, next: &'v EnumLayout<'a>) ->
	Result<(), (PunybufError, String, &'v Layout<'a>, &'v Layout<'a>)>
{
	for prev_var in &prev.variants {
		let Some(next_var) = next.variants
			.iter()
			.find(|v| v.discriminant == prev_var.discriminant)
		else {
			return Err((pb_err!(
				Span::impossible(),
				format!("variant .{} (= {}) disappeared", prev_var.name, prev_var.discriminant)
			), prev_var.name.to_string(), &prev_var.layout, EMPTY));
		};
		let prev_name = if prev_var.name == next_var.name {
			prev_var.name.to_string()
		} else {
			format!("{} (now .{})", prev_var.name, next_var.name)
		};
		match check_layouts(&prev_var.layout, &next_var.layout, true) {
			Ok(..) => {},
			Err(mut err) => {
				err.before_error.insert(0, diagnostic!(Warning,
					Span::impossible(),
					format!("variant .{} (= {}) changed:",
						prev_name, prev_var.discriminant)
				));
				return Err((
					err, prev_name,
					&prev_var.layout, &next_var.layout
				));
			}
		}
	}
	for next_var in next.variants
		.iter()
		.skip(prev.variants.len())
	{
		let Some(prev_default) = &prev.default else {
			return Err((
				pb_err!(
					Span::impossible(),
					format!(
						"extension variant .{} (= {}) cannot be \
						deserialized because the enum was not extensible",
						next_var.name, next_var.discriminant
					)
				),
				format!("{} (extension)", next_var.name),
				EMPTY, &next_var.layout
			));
		};
		match check_layouts(prev_default, &next_var.layout, false) {
			Ok(..) => {},
			Err(mut err) => {
				err.before_error.insert(0, diagnostic!(Warning,
					Span::impossible(),
					format!(
						"extension variant .{} (= {}) cannot be \
						coerced to the @default variant:",
						next_var.name, next_var.discriminant
					)
				));
				return Err((
					err,
					format!("{} (extension)", next_var.name),
					&prev_default, &next_var.layout
				));
			}
		}
	}
	Ok(())
}

impl<'a> BinaryCompat<'a> {
	#[allow(dead_code)]
	pub(crate) fn new(prev_json: &'a str, next: &'a PunybufDefinition) -> Result<Self, String> {
		Ok(Self {
			prev: PunybufDefinition::from_json(prev_json)?,
			next
		})
	}
	#[allow(dead_code)]
	pub(crate) fn check(&mut self) -> Vec<PunybufError> {
		let mut errors = vec![];
		for prev_ty in &self.prev.types {
			let maybe_layer = if prev_ty.is_highest_layer() { "".into() } else {
				format!("#{}", prev_ty.get_layer())
			};
			let Some(next_ty) = self.next.types.iter().find(|ty|
				ty.get_name().0 == prev_ty.get_name().0 &&
				ty.get_layer() == prev_ty.get_layer()
			) else {
				errors.push(pb_err!(
					Span::impossible(),
					format!(
						"type {}{} disappeared - cannot find it in the new version",
						prev_ty.get_name().0,
						maybe_layer
					)
				));
				continue;
			};
			if prev_ty.get_generics().0 != next_ty.get_generics().0 {
				errors.push(pb_err!(
					next_ty.get_generics().1,
					format!(
						"type `{}` got different generics",
						prev_ty.get_name().0
					)
				));
				continue;
			}
			match prev_ty {
				PBTypeDef::Struct { name, .. } => {
					let PBTypeDef::Struct { name_span, .. } = next_ty else {
						errors.push(pb_err!(
							next_ty.get_generics().1,
							format!(
								"type `{}` is no longer a struct",
								prev_ty.get_name().0
							)
						));
						continue;
					};
					let prev_lay = compile_struct(prev_ty);
					let next_lay = compile_struct(next_ty);
					if let Err(e) = check_layouts(
						&prev_lay, &next_lay, false
					).map_err(|mut er| {
						er.before_error.insert(0, diagnostic!(Warning,
							name_span.clone(),
							format!("struct {name}{} changed:", maybe_layer)
						));
						er.after_error.push(diagnostic!(Info,
							Span::impossible(),
							format!("layout was: {}", display_layout(&prev_lay))
						));
						er.after_error.push(diagnostic!(Info,
							Span::impossible(),
							format!("became:     {}", display_layout(&next_lay))
						));
						er
					}) {
						errors.push(e);
						continue;
					}
				}
				PBTypeDef::Enum { name, .. } => {
					let PBTypeDef::Enum { name_span, .. } = next_ty else {
						errors.push(pb_err!(
							next_ty.get_generics().1,
							format!(
								"type `{}` is no longer an enum",
								prev_ty.get_name().0
							)
						));
						continue;
					};
					let prev_enum = compile_enum(prev_ty);
					let next_enum = compile_enum(next_ty);
					if let Err(e) = check_enums(
						&prev_enum, &next_enum
					).map_err(|(mut er, variant_name, prev_lay, next_lay)| {
						er.before_error.insert(0, diagnostic!(Warning,
							name_span.clone(),
							format!("enum {name}{} changed:", maybe_layer)
						));
						let variant_name = format!("{name}.{variant_name}");
						er.after_error.push(diagnostic!(Info,
							Span::impossible(),
							format!("layout of {variant_name} was: {}",
								display_layout(prev_lay))
						));
						er.after_error.push(diagnostic!(Info,
							Span::impossible(),
							format!("became: {}        {}",
								" ".repeat(variant_name.len()),
								display_layout(next_lay))
						));
						er
					}) {
						errors.push(e);
						continue;
					}
				}
				PBTypeDef::Alias { .. } => {
					// TODO: actually care about aliases and don't
					// just let all of them through
				}
			}
		}
		errors
	}
}