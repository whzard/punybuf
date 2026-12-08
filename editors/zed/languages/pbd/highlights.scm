(key_layer (digit) @number) @keyword
(key_include (included) @string) @keyword
(attr) @keyword @attribute
(attr (attr_value_inside) @string)
(doc) @comment.doc
(reference (symbol) @type)
(typedecl (symbol) @type)
(typedecl (generic_params (symbol) @type))
(commanddecl (symbol) @function)
(commanddecl "->" @operator)
":" @punctuation.delimiter
"." @punctuation.delimiter
"," @punctuation.delimiter
"=" @punctuation.delimiter
"?" @operator
"!" @operator
(comment) @comment
(curly_begin) @punctuation.bracket
(curly_end) @punctuation.bracket
(paren_begin) @punctuation.bracket
(paren_end) @punctuation.bracket
(square_begin) @punctuation.bracket
(square_end) @punctuation.bracket
"<" @punctuation.bracket
">" @punctuation.bracket
(enum_variant (symbol) @variable @property @enum)
(struct_field (symbol) @variable @property)
(flags (symbol) @variable @property)