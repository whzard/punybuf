use std::{fmt::Display, ops::Add};

use crate::lexer::Span;

/// A `PunybufError` means that the Punybuf definition is
/// faulty or invalid. The primary interface to that error
/// is the `Debug` implementation, although one can also call
/// `error` and `iter` to get the diagnostics inside that error.
///
/// You may construct this value from either a `String` or from
/// a ready `Diagnostic` using [`From`].
#[derive(Debug)]
pub struct PunybufError {
	pub(crate) display_error: bool,
	pub(crate) error: Diagnostic,
	pub(crate) before_error: Vec<Diagnostic>,
	pub(crate) after_error: Vec<Diagnostic>,
}

#[allow(dead_code)]
impl PunybufError {
	pub(crate) fn default() -> Self {
		Self {
			error: Diagnostic {
				content: "".into(), span: Span::impossible(), level: InfoLevel::Info
			},
			display_error: true, before_error: vec![], after_error: vec![]
		}
	}
	pub(crate) fn wrap_before(self, mut wrapper: PunybufError) -> PunybufError {
		for d in self.before_error {
			wrapper.before_error.push(d);
		}
		wrapper.before_error.push(self.error);
		for d in self.after_error {
			wrapper.before_error.push(d);
		}

		wrapper
	}
	pub(crate) fn wrap_after(self, mut wrapper: PunybufError) -> PunybufError {
		for d in self.before_error {
			wrapper.after_error.push(d);
		}
		wrapper.after_error.push(self.error);
		for d in self.after_error {
			wrapper.after_error.push(d);
		}

		wrapper
	}
	/// Produce a human-readable string for the terminal explaining
	/// where the error happened.
	pub fn explain(&self) -> String {
		let mut result = String::new();
		for (i, info) in self.before_error.iter().enumerate() {
			if i != 0 {
				result.push_str("\n\n");
			}
			result.push_str(&info.explain());
		}
		
		if self.display_error {
			if !self.before_error.is_empty() {
				result.push_str("\n\n");
			}
			result.push_str(&self.error.explain());
		}

		for info in &self.after_error {
			result.push_str("\n\n");
			result.push_str(&info.explain());
		}

		result
	}
	/// The actual error diagnostic. Note that this might be different to
	/// how the error is displayed in the console. For that, use the
	/// `Display` impl of this type.
	pub fn error(&self) -> &Diagnostic {
		&self.error
	}
	/// Iterate over all diagnostics in the error.
	/// The iterator returns the diagnostics by reference, but they may
	/// be cloned.
	pub fn iter(&self) -> PunybufErrorIter<'_> {
		PunybufErrorIter { error: self, n: 0 }
	}
	/// Add a diagnostic that's supposed to appear after the error,
	/// and return self
	pub fn then(mut self, diag: Diagnostic) -> Self {
		self.after_error.push(diag);
		self
	}
}

impl From<Diagnostic> for PunybufError {
	fn from(value: Diagnostic) -> Self {
		Self {
			error: value,
			..Self::default()
		}
	}
}

impl From<String> for PunybufError {
	/// Warning: this sets the `span` to [`Span::impossible`],
	/// which causes slightly ugly output in the terminal.
	fn from(value: String) -> Self {
		Self {
			error: Diagnostic {
				content: value, span: Span::impossible(),
				level: InfoLevel::Error
			},
			..Self::default()
		}
	}
}

impl Display for PunybufError {
	/// Formats this error nicely for terminal output.
	/// Calls [`Self::explain`].
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}\n{}", self.error.content, self.explain())
	}
}

/// Iterator over a Punybuf diagnostic message
pub struct PunybufErrorIter<'e> {
	n: usize,
	error: &'e PunybufError
}

impl<'e> Iterator for PunybufErrorIter<'e> {
	type Item = &'e Diagnostic;
	fn next(&mut self) -> Option<Self::Item> {
		let mut n = self.n;
		if n < self.error.before_error.len() {
			self.n += 1;
			return Some(&self.error.before_error[n]);
		}
		n -= self.error.before_error.len();
		if n == 0 && self.error.display_error {
			self.n += 1;
			return Some(&self.error.error);
		}
		if self.error.display_error {
			n -= 1;
		}
		if n < self.error.after_error.len() {
			self.n += 1;
			return Some(&self.error.after_error[n]);
		}
		None
	}
}

pub(crate) const RED: &str = "\x1b[91m";
pub(crate) const BLUE: &str = "\x1b[94m";
pub(crate) const YELLOW: &str = "\x1b[93m";
pub(crate) const NORMAL: &str = "\x1b[0m";
pub(crate) const GRAY: &str = "\x1b[37m";
#[allow(unused)] // this is not true, this constant is used in main.rs
pub(crate) const GREEN: &str = "\x1b[32m";
#[allow(unused)]
pub(crate) const INTENSE: &str = "\x1b[97m";
pub(crate) const BOLD: &str = "\x1b[1m";


#[derive(Debug, Clone)]
pub enum InfoLevel {
	Error, Warning, Tip, Info
}
impl InfoLevel {
	fn get_ansi_color(&self) -> &str {
		match self {
			Self::Error => RED,
			Self::Tip | Self::Info => BLUE,
			Self::Warning => YELLOW
		}
	}
	fn get_symbol(&self) -> &str {
		match self {
			Self::Error | Self::Warning => "~",
			Self::Tip | Self::Info => "-",
		}
	}
}

fn byte_index(string: &str, idx: usize) -> usize {
	string.char_indices().nth(idx).unwrap_or((string.len(), ' ')).0
}

// TODO: rework this whole system because it's really
// crappy. Ideally make `PunybufError` just a case of
// `InfoExplanation`
/// A Punybuf diagnostic message.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Diagnostic {
	/// The actual content of the diagnostic message
	pub content: String,
	/// The place in the source code at which the diagnostic occurred
	pub span: Span,
	pub level: InfoLevel,
}
impl Diagnostic {
	#[allow(dead_code)]
	pub fn new(span: Span, level: InfoLevel, content: String) -> Self {
		Self { content, span, level }
	}
	/// Produce a human-readable string for the terminal, explaining
	/// the diagnostic and pointing at the correct place in the source
	/// code.
	pub fn explain(&self) -> String {
		// TODO: this code is a mess
		if self.span == Span::impossible() {
			let color = self.level.get_ansi_color();
			return format!(
				// help i have no idea how to make it
				// pretty
				"{color}    {BOLD}-{NORMAL}{color} {content}{NORMAL}",
				content = self.content
			)
		}
		let contents = self.span.file_contents.clone();

		let color = self.level.get_ansi_color();
		let symbol = self.level.get_symbol();

		// This code is useless because it only affects the case when
		// both the start and the end on the same line.
		let mut max_line_len = self.span.loc_start.col.add(1)
			.max(self.span.loc_end.col);
		let mut line_spaces = self.span.loc_start.col
			.min(self.span.loc_end.col.saturating_sub(1));

		let mut digits = 3;

		let single_line = self.span.loc_start.row == self.span.loc_end.row;

		let mut lines = String::new();
		for (row, line) in contents.lines().enumerate().skip(self.span.loc_start.row) {
			if row > self.span.loc_end.row { break }
			let num_whitespace = line.chars().take_while(|c| c.is_whitespace()).count();
			let mut fmt_line = line.replace("\t", " ");
			if row == self.span.loc_start.row {
				fmt_line.insert_str(
					byte_index(&fmt_line, self.span.loc_start.col),
					color
				);
			} else {
				fmt_line.insert_str(0, color);
			}
			if row == self.span.loc_end.row {
				fmt_line.insert_str(
					byte_index(&fmt_line, self.span.loc_end.col + color.len()),
					NORMAL
				);
			}
			lines.push_str(&format!(
				"{BLUE}{row: >3} | {NORMAL}{line}\n",
				row = row + 1,
				line = fmt_line
			));
			let row_digits = (row as f64).log10().abs() as usize + 1;
			if row_digits > digits {
				digits = row_digits;
			}
			if
				!single_line &&
				line_spaces > num_whitespace
			{
				line_spaces = num_whitespace;
			}
			let len = line.chars().count();
			if
				!single_line &&
				row != self.span.loc_end.row &&
				len > max_line_len
			{
				max_line_len = len;
			}
		}

		if lines.is_empty() {
			lines.push_str(&
				("?".to_string() + &".".repeat(self.span.loc_end.col.saturating_sub(1)) + "\n")
				.replace("\t", " ")
			);
		}

		format!(
			"\
			{BLUE}--> {GRAY}{file}:{row}:{col}\n\
			{BLUE}{digit_spaces} |\n\
			{NORMAL}{lines}\
			{BLUE}{digit_spaces} | {spaces}{BOLD}{color}{symbol}{NORMAL}{color} {content}{NORMAL}\
			",
			file = self.span.file_name,
			row = self.span.loc_start.row + 1,
			digit_spaces = " ".repeat(digits),
			col = self.span.loc_start.col + 1,
			spaces = " ".repeat(line_spaces),
			symbol = symbol.repeat(max_line_len - line_spaces),
			content = self.content
		)
	}
}

#[derive(Debug)]
pub(crate) struct ErrorInfo {
	// Can't make these pub(self) because of macros
	pub(crate) before_error: Vec<Diagnostic>,
	pub(crate) after_error: Vec<Diagnostic>,
	pub(crate) explain_error: bool
}
#[allow(unused)]
impl ErrorInfo {
	pub(crate) fn empty() -> Self {
		Self {
			before_error: Vec::new(),
			after_error: Vec::new(),
			explain_error: true
		}
	}
	pub(crate) fn and_error(before_error: Vec<Diagnostic>) -> Self {
		Self {
			before_error,
			after_error: Vec::new(),
			explain_error: true
		}
	}
	pub(crate) fn error_and(after_error: Vec<Diagnostic>) -> Self {
		Self {
			before_error: Vec::new(),
			after_error,
			explain_error: true
		}
	}
	pub(crate) fn instead(vec: Vec<Diagnostic>) -> Self {
		Self {
			before_error: vec,
			after_error: Vec::new(),
			explain_error: false
		}
	}
}

macro_rules! diagnostic {
	($level:ident, $span:expr, $content:expr) => {
		crate::errors::Diagnostic {
			level: crate::errors::InfoLevel::$level,
			span: $span,
			content: $content,
		}
	};
}

pub(crate) use diagnostic;

/// (span: Span, error: String, info: ErrorInfo)
macro_rules! pb_err {
	($span:expr, $err:expr, $expl:expr) => {
		{
			use crate::errors::diagnostic;
			let e = $expl;
			PunybufError {
				before_error: e.before_error,
				after_error: e.after_error,
				display_error: e.explain_error,
				error: diagnostic!(Error,
					$span.clone(),
					$err
				),
			}
		}
	};
	($span:expr, $err:expr, $($prop_name:ident: $prop:expr),+) => {
		{
			use crate::errors::diagnostic;
			PunybufError {
				error: diagnostic!(Error,
					$span.clone(),
					$err
				),
				$($prop_name: $prop),+,
				..PunybufError::default()
			}
		}
	};
	($span:expr, $err:expr) => {
		PunybufError {
			before_error: vec![],
			after_error: vec![],
			display_error: true,
			error: crate::errors::diagnostic!(Error,
				$span.clone(),
				$err
			),
		}
	};
}

pub(crate) use pb_err;

/// (span: Span, error: String, info: ErrorInfo)
macro_rules! pb_warn {
	($span:expr, $err:expr, $expl:expr) => {
		{
			use crate::errors::diagnostic;
			let e = $expl;
			PunybufError {
				before_error: e.before_error,
				after_error: e.after_error,
				display_error: e.explain_error,
				error: diagnostic!(Warning,
					$span.clone(),
					$err
				),
			}
		}
	};
	($span:expr, $err:expr, $($prop_name:ident: $prop:expr),+) => {
		{
			use crate::errors::diagnostic;
			PunybufError {
				error: diagnostic!(Warning,
					$span.clone(),
					$err
				),
				$($prop_name: $prop),+,
				..PunybufError::default()
			}
		}
	};
	($span:expr, $err:expr) => {
		PunybufError {
			before_error: vec![],
			after_error: vec![],
			display_error: true,
			error: crate::errors::diagnostic!(Warning,
				$span.clone(),
				$err
			),
		}
	};
}

pub(crate) use pb_warn;


macro_rules! parser_err {
	($span:expr, $string:literal, $($rpt:expr),+) => {
		crate::errors::pb_err!(
			$span.clone(),
			format!($string, $($rpt),+)
		)
	};
	($span:expr, $string:literal) => {
		crate::errors::pb_err!(
			$span.clone(),
			format!($string)
		)
	};
}

pub(crate) use parser_err;