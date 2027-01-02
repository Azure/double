//! The fixer's command line.

pub(crate) const USAGE: &str =
    "usage: pr-fix watch [--skip NUMBER]... [--dry-run] [--once] [--interval SECONDS]";

/// The shortest `--interval`, so the fixer doesn't call GitHub in a tight loop.
const SHORTEST: u64 = 30;

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Options {
    /// Pull requests the fixer leaves alone.
    pub(crate) skip: Vec<u64>,
    /// Log the reruns and fixes without starting them.
    pub(crate) dry_run: bool,
    pub(crate) once: bool,
    pub(crate) interval: u64,
}

/// Parses the arguments after the program's name.
pub(crate) fn parse(args: &[String]) -> Result<Options, String> {
    let mut args = args.iter();
    if args.next().map(String::as_str) != Some("watch") {
        return Err("the command is `watch`".to_owned());
    }
    let mut options = Options {
        skip: Vec::new(),
        dry_run: false,
        once: false,
        interval: 300,
    };
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .cloned()
                .ok_or_else(|| format!("`{arg}` needs a value"))
        };
        match arg.as_str() {
            "--skip" => options.skip.push(number(arg, &value()?)?),
            "--dry-run" => options.dry_run = true,
            "--once" => options.once = true,
            "--interval" => {
                options.interval = number(arg, &value()?)?;
                if options.interval < SHORTEST {
                    return Err(format!("`--interval` is at least {SHORTEST} seconds"));
                }
            }
            _ => return Err(format!("`{arg}` isn't an option of `watch`")),
        }
    }
    Ok(options)
}

fn number(option: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|error| format!("`{option}` takes a whole number, not `{value}`: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn watch_takes_its_options() {
        let options = parse(&args(
            "watch --skip 1129 --skip 7 --dry-run --once --interval 60",
        ))
        .unwrap();
        assert_eq!(options.skip, [1129, 7]);
        assert_eq!((options.once, options.interval), (true, 60));
        assert!(options.dry_run);
        let options = parse(&args("watch")).unwrap();
        assert_eq!((options.once, options.interval), (false, 300));
        assert!(!options.dry_run);
    }

    #[test]
    fn wrong_arguments_are_refused() {
        for line in [
            "look",
            "watch --skip",
            "watch --skip next",
            "watch --interval 29",
            "watch --trust a",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }
}
