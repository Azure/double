//! The banner that `azure-double` shows above its help on an interactive terminal.

use std::ffi::OsStr;

/// The Azure Double mark from `assets/azure-double.svg`: a cube tilted 25 degrees with a
/// half-filled circle on its face. `B` is the cube's blue, `W` is the circle's white, and `.` is
/// the terminal's own background. Each pixel covers a 3.49-unit square of the SVG's rotated cube,
/// whose bounding box runs from 4.1 to 59.9 units on both axes, ignoring the rounded corners. A
/// pixel is `.` when most of it lies outside the cube, `W` when its white area is at least 0.6
/// times its blue area, and `B` otherwise.
const MARK: [&str; 16] = [
    "..........B.....",
    "........BBBB....",
    "......BBBBBB....",
    "...BBBWWWWBBB...",
    ".BBBBWWBBWWBB...",
    "BBBBWWWBBBBWB...",
    ".BBWWWWBBBBWWB..",
    ".BBWWWWWBBBBWB..",
    "..BWWWWWBBBBWBB.",
    "..BWWWWWWBBWWBB.",
    "...BWWWWWBBWBBBB",
    "...BBWWWWWWBBBB.",
    "...BBBWWWWBBB...",
    "....BBBBBB......",
    "....BBBB........",
    ".....B..........",
];

/// The terminal rows, counted from the top of the banner, that hold the name and description.
const NAME_ROW: usize = 3;
const DESCRIPTION_ROW: usize = 4;

/// Selects color escape sequences or plain characters for the banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Palette {
    Color,
    Plain,
}

/// Decides how the banner appears. Only a terminal on standard error gets a banner, and it has
/// color unless `NO_COLOR` turns color off.
pub(super) fn palette(is_terminal: bool, no_color: bool) -> Option<Palette> {
    if !is_terminal {
        None
    } else if no_color {
        Some(Palette::Plain)
    } else {
        Some(Palette::Color)
    }
}

/// Follows the [`NO_COLOR` convention](https://no-color.org/): a value turns color off unless it
/// is empty.
pub(super) fn no_color(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

impl Palette {
    /// Returns the escape sequence that selects a foreground and background, or nothing in plain
    /// output. The plain palette shows only the cube, so the circle appears as a cutout.
    fn select(self, foreground: Pixel, background: Pixel) -> &'static str {
        match (self, foreground, background) {
            (Self::Plain, ..) => "",
            (Self::Color, Pixel::Blue, Pixel::White) => "\x1b[38;5;32;48;5;231m",
            (Self::Color, Pixel::White, Pixel::Blue) => "\x1b[38;5;231;48;5;32m",
            (Self::Color, Pixel::Blue, _) => "\x1b[0;38;5;32m",
            (Self::Color, Pixel::White, _) => "\x1b[0;38;5;231m",
            (Self::Color, Pixel::Clear, _) => "\x1b[0m",
        }
    }

    fn pixel(self, code: u8) -> Pixel {
        match (self, code) {
            (_, b'B') => Pixel::Blue,
            (Self::Color, b'W') => Pixel::White,
            _ => Pixel::Clear,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Color => "\x1b[1mAzure Double\x1b[0m",
            Self::Plain => "Azure Double",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pixel {
    Clear,
    Blue,
    White,
}

/// Renders the banner, ending with a blank line that separates it from the help.
pub(super) fn render(palette: Palette) -> String {
    let mut banner = String::new();
    for (row, [upper, lower]) in MARK.as_chunks::<2>().0.iter().enumerate() {
        render_row(&mut banner, palette, upper.as_bytes(), lower.as_bytes());
        let text = match row {
            NAME_ROW => palette.name(),
            DESCRIPTION_ROW => env!("CARGO_PKG_DESCRIPTION"),
            _ => "",
        };
        if !text.is_empty() {
            banner.push_str("  ");
            banner.push_str(text);
        }
        banner.push('\n');
    }
    banner.push('\n');
    banner
}

/// Draws two rows of pixels as one row of half-block characters.
fn render_row(banner: &mut String, palette: Palette, upper: &[u8], lower: &[u8]) {
    let mut current = (Pixel::Clear, Pixel::Clear);
    for (&top, &bottom) in upper.iter().zip(lower) {
        let (top, bottom) = (palette.pixel(top), palette.pixel(bottom));
        let (glyph, foreground, background) = match (top, bottom) {
            (Pixel::Clear, Pixel::Clear) => (' ', Pixel::Clear, Pixel::Clear),
            (Pixel::Clear, _) => ('▄', bottom, Pixel::Clear),
            (_, Pixel::Clear) => ('▀', top, Pixel::Clear),
            _ if top == bottom => ('█', top, Pixel::Clear),
            _ => ('▀', top, bottom),
        };
        if (foreground, background) != current {
            current = (foreground, background);
            banner.push_str(palette.select(foreground, background));
        }
        banner.push(glyph);
    }
    if current != (Pixel::Clear, Pixel::Clear) {
        banner.push_str(palette.select(Pixel::Clear, Pixel::Clear));
    }
}

#[cfg(test)]
mod tests {
    use super::{Palette, palette, render};

    #[test]
    fn redirected_standard_error_gets_no_banner() {
        assert_eq!(palette(false, false), None);
        assert_eq!(palette(false, true), None);
    }

    #[test]
    fn terminal_gets_color_unless_no_color_is_set() {
        assert_eq!(palette(true, false), Some(Palette::Color));
        assert_eq!(palette(true, true), Some(Palette::Plain));
    }

    #[test]
    fn color_banner_resets_the_terminal_before_the_help() {
        let banner = render(Palette::Color);
        let last_sequence = banner.rfind("\x1b[").map(|start| &banner[start..]);
        assert!(
            last_sequence.is_some_and(|sequence| sequence.starts_with("\x1b[0m")),
            "the last escape sequence is a reset: {last_sequence:?}"
        );
    }
}
