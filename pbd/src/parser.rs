use std::collections::HashMap;
use std::mem;
use std::{iter::Peekable, slice::Iter, vec};

use crate::errors::{
	ErrorInfo, PunybufError, parser_err, pb_err, pb_warn,
};

use crate::lexer::{LexerOutput, Span, Token, TokenData};

#[derive(Debug)]
#[allow(unused)]
pub(crate) enum ValueReference {
	Reference {
		name: String,
		name_span: Span,
		generics: Vec<ValueReference>,
		generic_span: Span,
	},
	InlineDeclaration {
		symbol: String,
		name_span: Span,
		attributes: HashMap<String, Option<String>>,
		decl: FlexibleDeclarationValue,
		decl_span: Span,
		/// Whether this is tied to its owner
		private: bool
	}
}
impl ValueReference {
	pub(crate) fn get_name(&self) -> &str {
		match &self {
			ValueReference::InlineDeclaration { symbol, .. } => symbol,
			ValueReference::Reference { name, .. } => name
		}
	}
	pub(crate) fn get_name_span(&self) -> &Span {
		match &self {
			ValueReference::InlineDeclaration { name_span, .. } => name_span,
			ValueReference::Reference { name_span, ..} => name_span
		}
	}
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) struct FieldFlag {
	pub(crate) name: String,
	pub(crate) name_span: Span,
	pub(crate) value: Option<ValueReference>,
	pub(crate) attrs: HashMap<String, Option<String>>,
	pub(crate) doc: String,
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) struct Field {
	pub(crate) name: String,
	pub(crate) name_span: Span,
	pub(crate) value: ValueReference,
	pub(crate) anonymous: bool,
	pub(crate) flags: Option<Vec<FieldFlag>>,
	pub(crate) attrs: HashMap<String, Option<String>>,
	pub(crate) doc: String,
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) struct EnumVariant {
	pub(crate) name: String,
	pub(crate) name_span: Span,
	pub(crate) discriminant: u8,
	pub(crate) value: Option<ValueReference>,
	pub(crate) attrs: HashMap<String, Option<String>>,
	pub(crate) doc: String,
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) struct ValueEnumVariant {
	pub(crate) discriminant: u8,
	pub(crate) value: ValueReference,
	pub(crate) attrs: HashMap<String, Option<String>>,
	pub(crate) doc: String,
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) enum FlexibleDeclarationValue {
	StructDeclaration {
		layer: u32,
		fields: Vec<Field>,
	},
	EnumDeclaration {
		layer: u32,
		variants: Vec<EnumVariant>
	},
	ValueEnumDeclaration {
		layer: u32,
		variants: Vec<ValueEnumVariant>
	},
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) enum CommandArgument {
	None,
	Reference(ValueReference),
	Struct {
		fields: Vec<Field>
	}
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) enum DeclarationValue {
	Flexible {
		val: FlexibleDeclarationValue,
		val_span: Span,
		generic_params: Vec<String>,
		generic_span: Span,
	},
	AliasDeclaration {
		generic_params: Vec<String>,
		generic_span: Span,
		layer: u32,
		alias: Box<ValueReference>,
	},
	CommandDeclaration {
		argument: CommandArgument,
		argument_span: Span,
		layer: u32,
		ret: Box<ValueReference>,
		/// Only enums allowed
		err: Option<Box<FlexibleDeclarationValue>>,
		err_span: Span,
	},
}

#[derive(Debug)]
#[allow(unused)]
pub(crate) struct Declaration {
	pub(crate) symbol: String,
	pub(crate) symbol_span: Span,
	pub(crate) value: DeclarationValue,
	pub(crate) attrs: HashMap<String, Option<String>>,
	pub(crate) doc: String
}

struct ParserContext {
	warnings: Vec<PunybufError>
}

impl ParserContext {
	fn new() -> Self {
		Self { warnings: vec![] }
	}
}

pub struct Parser<'parser> {
	peekable: Peekable<Iter<'parser, Token>>,
	context: ParserContext,
}

impl<'parser> Parser<'parser> {
	pub(crate) fn new(tokens: &'parser LexerOutput) -> Self {
		Self {
			peekable: tokens.tokens.iter().peekable(),
			context: ParserContext::new(),
		}
	}
	pub(crate) fn parse(&mut self) -> Result<Vec<Declaration>, PunybufError> {
		let mut decls = Vec::new();
		let mut nextdoc: Option<(&str, &Span)> = None;
		let mut next_attrs = HashMap::<&String, (&Option<String>, &Span)>::new();

		let mut layer = 0u32;

		self.context = ParserContext::new();
		let cx = &mut self.context;

		// TODO: make these errors just as pretty everywhere
		while let Some(tk) = self.peekable.next() {
			match &tk.data {
				TokenData::Attribute(attr, val) => {
					if let Some((_, first_span)) = next_attrs.insert(&attr, (&val, &tk.span)) {
						return Err(pb_err!(
							tk.span,
							format!("attribute {attr} defined twice"),
							ErrorInfo::instead(vec![
								diagnostic!(Info,
									first_span.clone(),
									format!("attribute defined here first...")
								),
								diagnostic!(Error,
									tk.span.clone(),
									format!("...then defined here again")
								)
							])
						));
					}
				}
				TokenData::Docs(doc) => {
					if let Some((_, first_span)) = nextdoc {
						return Err(pb_err!(
							tk.span,
							format!("documentation defined twice"),
							ErrorInfo::instead(vec![
								diagnostic!(Info,
									first_span.clone(),
									format!("documentation defined here first...")
								),
								diagnostic!(Error,
									tk.span.clone(),
									format!("...then defined here again")
								),
							])
						));
					}
					nextdoc = Some((doc, &tk.span));
				}
				TokenData::Symbol(name) => {
					let mut equals_or_colon = self.peekable.next().ok_or(
						parser_err!(tk.span, "unexpected EOF")
					)?;
					let mut generic_arguments = Vec::new();
					let mut generic_span = Span::impossible();

					match &equals_or_colon.data {
						TokenData::AngleBrackets(inner) => {
							let mut inner_peekable = inner.iter().peekable();
							generic_span = equals_or_colon.span.clone();

							while let Some(token) = inner_peekable.next() {
								match &token.data {
									TokenData::Symbol(generic) => {
										let next = inner_peekable.next();
										match next {
											None => {},
											Some(next) => {
												if next.data != TokenData::Comma {
													return Err(parser_err!(
														next.span,
														"generic arguments must be \
														separated by a comma (`,`)"
													));
												}
											}
										}
										generic_arguments.push(generic.to_string());
									}
									_ => {
										return Err(parser_err!(
											token.span,
											"expected an identifier, got `{token}`"
										));
									}
								}
							}
							equals_or_colon = self.peekable.next().ok_or(
								parser_err!(tk.span, "unexpected EOF")
							)?;
						}
						_ => {}
					}

					let value: DeclarationValue;
					match equals_or_colon.data {
						TokenData::Equals => {
							let next = self.peekable.peek();
							match next {
								Some(Token { data: TokenData::Symbol(_), span: _ }) => {
									let refr = cx.parse_reference(
										&mut self.peekable, &equals_or_colon.span, layer
									)?;
									value = DeclarationValue::AliasDeclaration {
										generic_params: generic_arguments,
										generic_span, layer,
										alias: Box::new(refr)
									};
								}
								_ => {
									let (flex, val_span) = cx.parse_decl(
										&mut self.peekable, &equals_or_colon.span,
										false, false, layer,
									)?;
									value = DeclarationValue::Flexible {
										val: flex,
										val_span,
										generic_span,
										generic_params: generic_arguments
									};
								}
							}
						},
						TokenData::Colon => {
							if generic_span != Span::impossible() {
								return Err(parser_err!(generic_span, "commands may not be generic"));
							}

							let next = self.peekable.peek().ok_or(parser_err!(
								equals_or_colon.span,
								"unexpected EOF"
							))?;
							let argument_span = next.span.clone();

							let variable_because_rust_sucks = parser_err!(
								// jk, rust is cool but just annoying as hell sometimes <3
								next.span,
								"expected an `->` for the command return type, \
								got EOF; if the command doesn't return anything, use `Void`"
							);

							let argument = match &next.data {
								TokenData::Symbol(_) => {
									let refr = cx.parse_reference(
										&mut self.peekable, &equals_or_colon.span, layer
									)?;
									CommandArgument::Reference(refr)
								}
								TokenData::CurlyBraces(inside) => {
									if inside.is_empty() {
										self.peekable.next();
										CommandArgument::None
									} else {
										// TODO: holy nesting
										let decl = cx.parse_decl(
											&mut self.peekable, &equals_or_colon.span,
											false, false, layer
										)?;
										match decl {
											(FlexibleDeclarationValue::StructDeclaration {
												fields, ..
											}, _span) => {
												CommandArgument::Struct { fields }
											},
											_ => {
												return Err(parser_err!(
													decl.1,
													"only struct definitions (`{{ ... }}`) \
													and references are allowed as command arguments"
												));
											}
										}
									}
								}
								TokenData::Parentheses(inside) => {
									let next = self.peekable.next().unwrap();
									// Safe, beacuse `next` was peeked
									if !inside.is_empty() {
										return Err(
											pb_err!(
												next.span,
												format!(
													"expected either `{{ ... }}`, empty `()`, \
													or an identifier, got {next}"
												),
												after_error: vec![
													diagnostic!(
														Tip,
														Span::impossible(),
														format!(
															"if this is intended to be a value-enum \
															declaration, put the name of the value-enum \
															before the parentheses"
														)
													)
												]
											));
									}
									CommandArgument::None
								}
								_ => {
									return Err(parser_err!(
										next.span,
										"expected either `{{ ... }}`, empty `()`, \
										or an identifier, got {next}"
									));
								}
							};

							let arrow = self.peekable.next().ok_or(variable_because_rust_sucks)?;
							if arrow.data != TokenData::Arrow {
								return Err(parser_err!(
									arrow.span,
									"expected an `->` for the command return type, got `{arrow}`; \
									if the command doesn't return anything, use `Void`"
								));
							}

							let ret = cx.parse_reference(&mut self.peekable, &arrow.span, layer)?;

							let mut err = None;
							let mut err_span = Span::impossible();

							match self.peekable.peek() {
								Some(Token { data: TokenData::Bang, span }) => {
									self.peekable.next();

									let (decl, decl_span) = cx.parse_decl(
										&mut self.peekable, span,
										false, true, layer
									)?;

									match decl {
										FlexibleDeclarationValue::StructDeclaration { .. } => {
											return Err(pb_err!(
												span.extend(&decl_span),
												format!("all errors must be enums (or value-enums)"),
												after_error: vec![
													diagnostic!(Tip,
														decl_span.clone(),
														format!(
															"give a name to this struct and declare \
															it inline as part of a value-enum, \
															like `!(ErrorName {{ ... }})`"
														)
													)
												]
											));
										}
										_ => {}
									}

									err = Some(Box::new(decl));
									err_span = span.extend(&decl_span);
								}
								_ => {}
							}

							value = DeclarationValue::CommandDeclaration {
								argument, argument_span, layer,
								ret: Box::new(ret),
								err, err_span
							}
						},
						_ => {
							return Err(parser_err!(
								equals_or_colon.span,
								"unexpected token `{}`; in a declaration, \
								an identifier should be followed by either `=` or `:`",
								equals_or_colon
							));
						}
					}
					decls.push(Declaration {
						symbol: name.to_string(),
						symbol_span: tk.span.clone(),
						value,
						// TODO?: this is ugly
						attrs: next_attrs.iter().map(|(attr, (val, _))|
							(attr.to_string(), val.as_ref().map(|n| n.to_string()))
						).collect(),
						doc: nextdoc.unwrap_or(("", &Span::impossible())).0.to_string()
					});
					nextdoc = None;
					next_attrs = HashMap::new();
				},
				TokenData::LayerKeyword => {
					match self.peekable.next() {
						Some(Token { data: TokenData::Numeric(layer_decl), span }) => {
							layer = *layer_decl;
							match self.peekable.next() {
								Some(Token { data: TokenData::Colon, span: _ }) => {},
								Some(t) => {
									return Err(parser_err!(
										t.span,
										"expected a colon (`:`) after the layer declaration, got `{t}`"
									));
								}
								None => {
									return Err(parser_err!(
										tk.span.extend(&span),
										"expected a colon (`:`) after the layer declaration"
									));
								}
							}
						}
						Some(t) => {
							return Err(parser_err!(
								t.span,
								"expected a number for the layer declaration, got `{t}`"
							));
						}
						_ => {
							return Err(parser_err!(
								tk.span,
								"expected a number for the layer declaration"
							));
						}
					}
				}
				_ => {
					return Err(parser_err!(
						tk.span,
						"expected `#[ ... ]`, a layer declaration or an identifier, got `{tk}`"
					));
				}
			}
		}

		Ok(decls)
	}
	#[allow(unused)]
	pub(crate) fn warnings(&self) -> &Vec<PunybufError> {
		&self.context.warnings
	}
	#[allow(unused)]
	pub(crate) fn take_warnings(&mut self) -> Vec<PunybufError> {
		mem::take(&mut self.context.warnings)
	}
}

impl ParserContext {
	fn parse_generics(&mut self, tokens: &Vec<Token>, layer: u32) -> Result<Vec<ValueReference>, PunybufError> {
		let mut generics = Vec::new();
		let mut peekable = tokens.iter().peekable();

		while let Some(_) = peekable.peek() {
			let refr = self.parse_reference(&mut peekable, &Span::impossible(), layer)?;
			let comma = peekable.next();
			match comma {
				Some(Token { data: TokenData::Comma, span: _ }) => {}
				Some(tk) => {
					return Err(parser_err!(
						tk.span,
						"unexpected token `{tk}`; generic parameters must be separated by a comma (`,`)"
					));
				}
				_ => {}
			}
			generics.push(refr);
		}

		Ok(generics)
	}

	/// Consumes the next token, which is expected to be (), {} or []
	fn parse_decl(&mut self, 
		peekable: &mut Peekable<Iter<Token>>, before_decl: &Span,
		is_private_inline: bool, start_at_one: bool, layer: u32
	) -> Result<(FlexibleDeclarationValue, Span), PunybufError> {
		let brackets = peekable.next().ok_or(parser_err!(
			before_decl, "this situation should be impossible, lol"
		))?;
		match &brackets.data {
			TokenData::CurlyBraces(inside) => Ok((
				self.parse_struct_decl(
					inside,
					if is_private_inline { Some(before_decl) } else { None },
					layer
				)?,
				brackets.span.clone()
			)),
			TokenData::SquareBrackets(inside) => Ok((
				self.parse_enum_decl(inside, start_at_one, layer)?,
				brackets.span.clone()
			)),
			TokenData::Parentheses(inside) => {
				// TODO:1.0: deprecate value enums and get rid of
				// the distiction on the AST level

				// self.warnings.push(pb_warn!(
				// 	brackets.span,
				// 	format!("value enums are deprecated")
				// ));
				Ok((
					self.parse_value_enum_decl(inside, start_at_one, layer)?,
					brackets.span.clone()
				))
			}
			_ => {
				Err(parser_err!(
					brackets.span,
					"expected one of `()`, `{{}}` or `[]`, got `{brackets}`"
				))
			}
		}
	}

	fn parse_struct_decl(&mut self, tokens: &Vec<Token>, before_inline_decl: Option<&Span>, layer: u32)
		-> Result<FlexibleDeclarationValue, PunybufError>
	{
		let mut fields = vec![];
		let mut peekable = tokens.iter().peekable();

		let mut anonymous_flags_number = 0;
		let mut next_doc: Option<&str> = None;
		let mut next_attrs = HashMap::new();
		while let Some(token) = peekable.next() {
			match &token.data {
				TokenData::Attribute(attr, val) => {
					if let Some(_) = next_attrs.insert(attr.clone(), val.clone()) {
						return Err(parser_err!(token.span, "attribute {attr} defined twice"));
					}
				}
				TokenData::Docs(doc) => {
					if let Some(_) = next_doc {
						return Err(parser_err!(token.span, "documentaion description defined twice"));
					}
					next_doc = Some(doc);
				}
				TokenData::Symbol(field_name) => {
					let next = peekable.next().ok_or(parser_err!(
						token.span,
						"expected a `:`, found nothing"
					))?;
					match next.data {
						TokenData::Question => {
							if let Some(before_inline_decl) = before_inline_decl {
								return Err(pb_err!(
									next.span,
									"expected a `:` after the field name, got `?`".to_string(),
									after_error: vec![
										diagnostic!(Tip,
											before_inline_decl.clone(),
											format!(
												"if this is inteded to be a flag, \
												put a dot (`.`) after this inline declaration's identifier"
											)
										)
									]
								));
							} else {
								return Err(parser_err!(
									next.span, 
									"expected a `:` after the field name, \
									got `?`; optional fields may only be defined \
									on flag fields"
								));
							}
						}
						TokenData::AngleBrackets(_) => {
							if let Some(
								Token { data: TokenData::Dot, span: _ }
							) = peekable.next() {
								return Err(pb_err!(
									next.span,
									"generic parameters cannot be defined on the type of \
									anonymous flags".to_string(),
									after_error: vec![
										diagnostic!(Tip,
											Span::impossible(),
											format!(
												"this is a technichal limitation of the \
												pbd compiler; try writing `flags: {}<...>.{{ ... }}`",
												field_name
											)
										)
									]
								));
							} else {
								return Err(parser_err!(
									next.span,
									"expected a `:` after the field name for its type, got `{next}`"
								));
							}
						}
						TokenData::Dot => {
							let refr = ValueReference::Reference {
								name: field_name.clone(),
								name_span: token.span.clone(),
								generics: vec![],
								generic_span: Span::impossible()
							};
							let Some(curly) = peekable.next() else {
								return Err(parser_err!(
									token.span,
									"expected `{{}}` after `{}.`, \
									found nothing - remove the period? (`.`)",
									refr.get_name()
								));
							};
							let inner = match &curly.data {
								TokenData::CurlyBraces(x) => x,
								_ => {
									return Err(parser_err!(
										curly.span,
										"expected `{{}}` after `{}.` - \
										remove the period? (`.`)",
										refr.get_name()
									));
								}
							};
							let flags = Some(self.parse_flags(&inner, layer)?);
							fields.push(Field {
								name: format!("{anonymous_flags_number}_flags"),
								name_span: token.span.clone(),
								anonymous: true,
								value: refr,
								flags,
								attrs: next_attrs,
								doc: next_doc.unwrap_or("").to_string()
							});
							next_doc = None;
							next_attrs = HashMap::new();
							anonymous_flags_number += 1;
						}
						TokenData::Colon => {
							let refr = self.parse_reference(&mut peekable, &next.span, layer)?;
							let mut field_flags = None;
							match peekable.peek() {
								None => {},
								Some(dot) => {
									if dot.data == TokenData::Dot {
										peekable.next();
										let Some(curly) = peekable.next() else {
											return Err(parser_err!(
												token.span,
												"expected `{{}}` after `{}.`, \
												found nothing - remove the period? (`.`)",
												refr.get_name()
											));
										};
										let inner = match &curly.data {
											TokenData::CurlyBraces(x) => x,
											_ => {
												return Err(parser_err!(
													curly.span,
													"expected `{{}}` after `{}.` - \
													remove the period? (`.`)",
													refr.get_name()
												));
											}
										};
										let flags = self.parse_flags(&inner, layer)?;
										field_flags = Some(flags);
									}
								}
							}
							fields.push(Field {
								name: field_name.to_string(),
								name_span: token.span.clone(),
								anonymous: false,
								value: refr,
								flags: field_flags,
								attrs: next_attrs,
								doc: next_doc.unwrap_or("").to_string()
							});
							next_doc = None;
							next_attrs = HashMap::new();
						},
						_ => {
							return Err(parser_err!(
								next.span,
								"expected a `:` after the field name for its type, got `{next}`"
							));
						}
					}	
				}
				_ => {
					return Err(parser_err!(
						token.span,
						"unexpected token `{token}`; \
						a field name should be followed by `:` and its type"
					));
				}
			}
		}

		Ok(FlexibleDeclarationValue::StructDeclaration { fields, layer })
	}

	fn parse_enum_decl(&mut self, tokens: &Vec<Token>, start_at_one: bool, layer: u32)
		-> Result<FlexibleDeclarationValue, PunybufError>
	{
		let mut variants = vec![];
		let mut peekable = tokens.iter().peekable();

		let mut counter: u8 = if start_at_one { 1 } else { 0 };
		let mut next_doc: Option<&str> = None;
		let mut next_attrs = HashMap::new();
		while let Some(tk) = peekable.next() {
			match &tk.data {
				TokenData::Attribute(attr, val) => {
					if let Some(_) = next_attrs.insert(attr.clone(), val.clone()) {
						return Err(parser_err!(tk.span, "attribute {attr} defined twice"));
					}
				}
				TokenData::Docs(doc) => {
					if let Some(_) = next_doc {
						return Err(parser_err!(tk.span, "documentation description defined twice"));
					};
					next_doc = Some(doc);
				}
				TokenData::Symbol(name) => {
					let mut value = None;

					match peekable.peek() {
						Some(Token { data: TokenData::Colon, span }) => {
							peekable.next(); // Consume the colon
							value = Some(self.parse_reference(&mut peekable, span, layer)?);
						}
						_ => {}
					}

					variants.push(EnumVariant {
						name: name.to_string(), name_span: tk.span.clone(),
						discriminant: counter,
						value,
						attrs: next_attrs,
						doc: next_doc.unwrap_or("").to_string()
					});
					next_doc = None;
					next_attrs = HashMap::new();
					counter += 1;
					match peekable.next() {
						None | Some(Token { data: TokenData::Comma, span: _ }) => {},
						Some(Token { data: _, span }) => {
							return Err(parser_err!(
								span,
								"expected a comma (`,`) to separate enum variants"
							));
						}
					}
				}
				_ => {
					return Err(parser_err!(
						tk.span,
						"unexpected token `{tk}`, enum variants must be separated by `,`"
					));
				}
			}
		}

		Ok(FlexibleDeclarationValue::EnumDeclaration { variants, layer })
	}

	fn parse_value_enum_decl(&mut self, tokens: &Vec<Token>, start_at_one: bool, layer: u32)
		-> Result<FlexibleDeclarationValue, PunybufError>
	{
		let mut variants = vec![];
		let mut peekable = tokens.iter().peekable();

		let mut counter: u8 = if start_at_one { 1 } else { 0 };
		let mut next_doc: Option<&str> = None;
		let mut next_attrs = HashMap::new();
		while let Some(tk) = peekable.peek() {
			match &tk.data {
				TokenData::Attribute(attr, val) => {
					if let Some(_) = next_attrs.insert(attr.clone(), val.clone()) {
						return Err(parser_err!(tk.span, "attribute {attr} defined twice"));
					}
				}
				TokenData::Docs(doc) => {
					if let Some(_) = next_doc {
						return Err(parser_err!(tk.span, "documentation description defined twice"));
					};
					next_doc = Some(doc);
				}
				TokenData::Symbol(_) => {
					let refr = self.parse_reference(&mut peekable, &Span::impossible(), layer)?;
					variants.push(ValueEnumVariant {
						discriminant: counter,
						value: refr,
						attrs: next_attrs,
						doc: next_doc.unwrap_or("").to_string()
					});
					next_doc = None;
					next_attrs = HashMap::new();
					counter += 1;
					match peekable.next() {
						None | Some(Token { data: TokenData::Comma, span: _ }) => {},
						Some(Token { data: _, span }) => {
							return Err(parser_err!(
								span, "expected a comma (`,`) to separate value-enum variants"
							));
						}
					}
				}
				_ => {
					return Err(parser_err!(
						tk.span,
						"unexpected token `{tk}`, value-enum variants must be separated by `,`"
					));
				}
			}
		}

		Ok(FlexibleDeclarationValue::ValueEnumDeclaration { variants, layer })
	}

	fn parse_flags(&mut self, tokens: &Vec<Token>, layer: u32)
		-> Result<Vec<FieldFlag>, PunybufError>
 	{
		let mut peekable = tokens.iter().peekable();
		let mut flags = Vec::new();

		let mut next_doc: Option<&str> = None;
		let mut next_attrs = HashMap::new();

		while let Some(token) = peekable.next() {
			match &token.data {
				TokenData::Attribute(attr, val) => {
					if let Some(_) = next_attrs.insert(attr.clone(), val.clone()) {
						return Err(parser_err!(token.span, "attribute {attr} defined twice"));
					}
				}
				TokenData::Docs(doc) => {
					if let Some(_) = next_doc {
						return Err(parser_err!(
							token.span,
							"documentaion description defined twice"
						));
					}
					next_doc = Some(doc);
				}
				TokenData::Symbol(flag_name) => {
					let question = peekable.next().ok_or(parser_err!(
						token.span, "expected a `?`, found nothing"
					))?;
					if question.data != TokenData::Question {
						return Err(parser_err!(
							token.span, "expected a `?` after the optional field's name"
						));
					}

					let mut refr = None;
					match peekable.peek() {
						Some(Token { data: TokenData::Colon, span }) => {
							peekable.next(); // Consumes the colon

							refr = Some(self.parse_reference(&mut peekable, span, layer)?);
							match peekable.peek() {
								Some(Token { data: TokenData::Dot, span: dot_span }) => {
									return Err(pb_err!(
										token.span,
										"flags (optional fields) cannot contain flag fields".to_string(),
										after_error: vec![
											diagnostic!(Tip,
												dot_span.clone(),
												format!(
													"try removing this period \
													to make `{flag_name}` into a regular field"
												)
											),
											diagnostic!(Tip,
												// if this is reached, refr is always `Some(...)`
												refr.unwrap().get_name_span().clone(),
												format!(
													"...or try defining `{flag_name}`'s \
													type so that it contains a flag field"
												)
											),
										]
									));
								}
								_ => {}
							}
						}
						_ => {}
					}
					flags.push(FieldFlag {
						name: flag_name.to_string(),
						name_span: token.span.clone(),
						value: refr,
						attrs: next_attrs,
						doc: next_doc.unwrap_or("").to_string()
					});
					next_doc = None;
					next_attrs = HashMap::new();
				}
				TokenData::Question => {
					return Err(parser_err!(
						token.span,
						"misplaced `?` (expected an identifier) - \
						have you forgotten to define a type for the previous flag?"
					));
				}
				_ => {
					return Err(parser_err!(
						token.span,
						"expected an identifier for a flag name, got `{token}`; \
						a flag identifier should be have a `?` at the end"
					));
				}
			}
		}

		Ok(flags)
	}

	/// Consumes the next token, which is expected to be a Symbol
	fn parse_reference(&mut self, peekable: &mut Peekable<Iter<Token>>, before_sym: &Span, layer: u32)
		-> Result<ValueReference, PunybufError>
	{
		let mut thing = peekable.next().ok_or(parser_err!(
			before_sym,
			"expected an identifier, got nothing"
		))?;
		let mut attrs = HashMap::new();
		let name = loop {
			match &thing.data {
				TokenData::Symbol(x) => break x,
				TokenData::Attribute(attr, value) => {
					thing = peekable.next().ok_or(parser_err!(
						before_sym,
						"expected an identifier, got nothing"
					))?;
					attrs.insert(attr.to_owned(), value.to_owned());
				}
				_ => {
					return Err(parser_err!(thing.span, "expected an identifier, got `{thing}`"));
				}
			}
		};

		// TODO:1.0: allow `=` before inline decls to make it greppable
		match &peekable.peek() {
			Some(Token { data, span }) => {
				match data {
					TokenData::AngleBrackets(inside) => {
						peekable.next();
						let generics = self.parse_generics(&inside, layer)?;
						match peekable.peek() {
							Some(Token { data: TokenData::CurlyBraces(_), span: braces_span }) => {
								return Err(pb_err!(
									braces_span,
									format!(
										"unexpected `{{ ... }}`; \
										you cannot define generic parameters \
										for inline declarations, such as `{name}`"
									),
									after_error: vec![
										diagnostic!(Info,
											span.clone(),
											format!("generics for `{name}` defined here")
										)
									]
								));
							}
							_ => {}
						};
						return Ok(ValueReference::Reference {
							name: name.to_string(),
							name_span: thing.span.clone(),
							generics, generic_span: span.clone(),
						});
					}
					TokenData::Equals => {
						peekable.next();
						if let Some(Token {
							data: TokenData::Symbol(..),
							span: symbol_span
						}) = peekable.peek() {
							return Err(parser_err!(
								thing.span.extend(symbol_span),
								"aliases cannot be declared inline"
							));
						}
						let (decl, decl_span) = self.parse_decl(
							peekable,
							&thing.span,
							false, false, layer
						)?;
						return Ok(ValueReference::InlineDeclaration {
							symbol: name.to_string(),
							name_span: thing.span.clone(),
							attributes: attrs,
							decl, decl_span,
							private: false
						});
					}
					TokenData::CurlyBraces(_) |
					TokenData::Parentheses(_) |
					TokenData::SquareBrackets(_) => {
						let (decl, decl_span) = self.parse_decl(
							peekable,
							&thing.span,
							true, false, layer
						)?;
						self.warnings.push(pb_warn!(
							span,
							format!("private inline declarations are deprecated"),
							after_error: vec![
								diagnostic!(Tip,
									thing.span.clone(),
									format!(
										"tip: put a `=` after `{name}`, which \
										will allow {name} to be referenced from anywhere"
									)
								)
							]
						));
						return Ok(ValueReference::InlineDeclaration {
							symbol: name.to_string(),
							name_span: thing.span.clone(),
							attributes: attrs,
							decl, decl_span,
							private: true
						});
					}
					_ => {}
				}
			}
			_ => {}
		};

		if !attrs.is_empty() {
			return Err(pb_err!(
				thing.span,
				format!(
					"attributes cannot be defined on references"
				),
				after_error: vec![
					diagnostic!(Tip,
						thing.span.clone(),
						format!(
							"perhaps you meant to declare `{}` inline?",
							name
						)
					)
				]
			));
		}

		Ok(ValueReference::Reference {
			name: name.to_string(),
			name_span: thing.span.clone(),
			generics: vec![],
			generic_span: Span::impossible()
		})
	}
}