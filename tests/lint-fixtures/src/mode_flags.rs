//! Boolean parameters as mode flags, the C# `bool` option habit.
// expect-lint: clippy::fn_params_excessive_bools

/// Formats a resource name for display.
#[must_use]
pub fn format_name(name: &str, trim: bool, upper: bool, quote: bool, pad: bool) -> String {
    let mut text = if trim { name.trim() } else { name }.to_owned();
    if upper {
        text = text.to_uppercase();
    }
    if quote {
        text = format!("\"{text}\"");
    }
    if pad {
        text = format!(" {text} ");
    }
    text
}
