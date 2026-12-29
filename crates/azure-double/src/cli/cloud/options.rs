//! The options of `azure-double cloud`, declared once in `options.json`. `azure-double cloud
//! --help` lists them as text, and `cargo xtask pages` writes them as the option table of the CLI
//! guide, `docs/cli.md`.

mod declarations;

pub(super) use declarations::CloudOption;

/// The options in `options.json`, in its order.
pub(super) fn options() -> Vec<CloudOption> {
    declarations::parse(include_str!("options.json"))
        .expect("options.json declares each option's usage and summary")
}

/// The column where a help line's summary starts.
const INDENT: usize = 11;
/// The widest help line.
const WIDTH: usize = 96;

/// The `Options:` section of the help: each usage, then its summary as plain text, wrapped, and
/// last `--help`, as every command's help ends. A usage short enough to leave a gap before the
/// summary's column shares its first line.
pub(super) fn help(options: &[CloudOption]) -> String {
    let mut text = "Options:\n".to_owned();
    for option in options {
        let mut line = format!("  {}", option.usage);
        if line.len() + 3 > INDENT {
            text.push_str(&line);
            text.push('\n');
            line.clear();
        }
        for word in plain(&option.summary).split(' ') {
            if line.len() + 1 + word.len() > WIDTH {
                text.push_str(&line);
                text.push('\n');
                line.clear();
            }
            if line.len() < INDENT {
                line = format!("{line:INDENT$}{word}");
            } else {
                line.push(' ');
                line.push_str(word);
            }
        }
        text.push_str(&line);
        text.push('\n');
    }
    text.push_str("  --help   Show this help.\n");
    text
}

/// `markdown` as a terminal shows it: each link as its text, and code without backticks.
fn plain(markdown: &str) -> String {
    let mut text = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|at| open + at) else {
            break;
        };
        let Some(end) = rest[close..].find(')').map(|at| close + at) else {
            break;
        };
        text.push_str(&rest[..open]);
        text.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    text.push_str(rest);
    text.replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(usage: &str, summary: &str) -> CloudOption {
        CloudOption {
            usage: usage.to_owned(),
            summary: summary.to_owned(),
        }
    }

    #[test]
    fn the_help_wraps_each_summary_under_its_usage() {
        let declared = [
            option(
                "--portal <url>",
                "With [settings](#print-client-settings), the address. Default: `http://127.0.0.1:7400/`.",
            ),
            option("--output json", "Print JSON."),
        ];
        assert_eq!(
            help(&declared),
            "Options:\n  --portal <url>\n           With settings, the address. Default: http://127.0.0.1:7400/.\n  --output json\n           Print JSON.\n  --help   Show this help.\n"
        );
        for line in help(&options()).lines() {
            assert!(line.len() <= WIDTH, "{line}");
        }
    }

    #[test]
    fn each_declared_option_has_a_usage_and_a_summary() {
        let usages: Vec<String> = options().into_iter().map(|option| option.usage).collect();
        assert_eq!(
            usages,
            ["--portal <url>", "--client <client>", "--output json"]
        );
        let error = |text| declarations::parse(text).err().unwrap_or_default();
        assert_eq!(
            error(
                r#"{"options": [{"usage": "--portal <url>", "summary": "S."}, {"usage": "--help"}]}"#
            ),
            "its option 2 has no `summary`"
        );
        assert_eq!(
            error(r#"{"options": {"usage": "--help", "summary": "Help."}}"#),
            "it has no `options` array"
        );
        assert!(error("").starts_with("it isn't JSON: "));
    }
}
