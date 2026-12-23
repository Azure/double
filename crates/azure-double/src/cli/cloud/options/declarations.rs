//! Reads the options of `azure-double cloud` from `options.json`. `azure-double cloud --help`
//! and `cargo xtask pages`, which includes this file, read it by this one rule.

/// One option: how it's written, and what it does, in Markdown whose links are relative to
/// `docs/cli.md`.
pub struct CloudOption {
    /// How the option is written, such as `--portal <url>`.
    pub usage: String,
    /// What the option does, in Markdown.
    pub summary: String,
}

/// The options in the `options` array of the JSON document `text`, in its order, each with a
/// `usage` and a `summary`. Fails naming what's missing.
pub fn parse(text: &str) -> Result<Vec<CloudOption>, String> {
    let document: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("it isn't JSON: {error}"))?;
    let options = document
        .get("options")
        .and_then(serde_json::Value::as_array)
        .ok_or("it has no `options` array")?;
    options
        .iter()
        .enumerate()
        .map(|(index, option)| {
            let text = |key| {
                option
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| format!("its option {} has no `{key}`", index + 1))
            };
            Ok(CloudOption {
                usage: text("usage")?,
                summary: text("summary")?,
            })
        })
        .collect()
}
