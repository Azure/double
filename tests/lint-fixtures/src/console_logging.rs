//! Console output used as logging, the C# `Console.WriteLine` habit.
// expect-lint: clippy::dbg_macro
// expect-lint: clippy::print_stderr
// expect-lint: clippy::print_stdout

/// Saves a setting and reports progress on the console.
pub fn save(key: &str, value: &str) {
    println!("saving {key}");
    eprintln!("value length {}", value.len());
    dbg!(value);
}
