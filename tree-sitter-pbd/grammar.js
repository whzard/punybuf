/**
 * @file A definition for the punybuf serialization format
 * @author whezard
 * @license MIT
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

export default grammar({
  name: "pbd",

  extras: $ => [
    /\s+/, /\n/,
    $.comment
  ],
  rules: {
    source: $ => repeat1($.decl),

    decl: $ => choice(
      $.attr,
      $.doc,
      $.key, 
      $.typedecl,
      $.commanddecl
    ),

    curly_begin: $ => "{",
    curly_end: $ => "}",
    square_begin: $ => "[",
    square_end: $ => "]",
    paren_begin: $ => "(",
    paren_end: $ => ")",

    attr: $ => seq("@", $.attr_key_string, optional(seq("(", $.attr_value_inside, ")"))),
    attr_key_string: $ => /[^\( \n]+/,
    // attr_value: $ => seq("(", $.attr_value_inside, ")"),
    attr_value_inside: $ => choice(
      $.attr_value_string,
      seq($.attr_value_string, "(", $.attr_value_inside, ")", optional($.attr_value_string))
    ),
    attr_value_string: $ => /[^\(\)]+/,

    doc: $ => choice("#[]", seq($.doc_begin, $.doc_inside, $.doc_end)),
    doc_inside: $ => repeat1(choice($.doc_nest, $.one)),
    one: $ => token.immediate(/[^\[\]]+/),
    doc_nest: $ => seq("[", $.doc_inside, $.doc_end),
    doc_begin: $ => "#[",
    doc_end: $ => "]",

    comment: $ => token(seq("#", /[^\[]/, /.*/)),

    digit: $ => /\d/,
    symbol: $ => token(seq(/[\p{L}_]/u, /[\p{L}\p{N}_]*/u)),

    key: $ => choice($.key_include, $.key_layer),
    key_include: $ => seq("include", $.included),
    included: $ => /.*/,
    key_layer: $ => seq("layer", $.digit, ":"),
    typedecl: $ => seq($.symbol, optional($.generic_params), "=", choice($.reference, $.typedef)),
    generic_params: $ => seq(field("open", "<"), repeat(seq($.symbol, optional(","))), field("close", ">")),
    typedef: $ => choice($.struct, $.enum, $.value_enum),

    reference: $ => seq(
      repeat($.attr), $.symbol,
      optional($.generic_args),
      optional("="),
      optional($.typedef)
    ),
    generic_args: $ => seq(field("open", "<"), repeat($.reference), field("close", ">")),

    struct: $ => seq(
      $.curly_begin,
      repeat(choice($.doc, prec(2, $.attr), $.struct_field, $.anonymous_flags)),
      $.curly_end
    ),
    struct_field: $ => seq(
      $.symbol, ":", $.reference,
      optional(seq(".", $.curly_begin, repeat(choice($.doc, $.attr, $.flags)), $.curly_end))
    ),
    flags: $ => seq($.symbol, "?", optional(seq(":", $.reference))),
    anonymous_flags: $ => seq(
      $.reference, ".",
      $.curly_begin,
      repeat(choice($.doc, $.attr, $.flags)),
      $.curly_end
    ),

    enum: $ => seq(
      $.square_begin,
      repeat(seq($.enum_variant, ",")),
      optional($.enum_variant),
      $.square_end
    ),
    enum_variant: $ => seq(
      repeat(choice($.doc, $.attr)), $.symbol,
      optional(seq(":", $.reference))
    ),

    value_enum: $ => seq(
      $.paren_begin,
      repeat(seq(choice($.attr, $.doc, $.reference), ",")),
      optional(choice($.attr, $.doc, $.reference)),
      $.paren_end,
    ),

    commanddecl: $ => seq($.symbol, ":", $.command_arg, "->", $.reference, optional($.command_error)),
    command_arg: $ => choice($.struct, $.reference, seq($.paren_begin, $.paren_end)),
    command_error: $ => seq("!", choice($.enum, $.value_enum))
  }
});
