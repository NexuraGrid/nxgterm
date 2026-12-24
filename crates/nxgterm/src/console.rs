//! Line endings for text printed to a Windows console.
//!
//! nxgterm attaches to the console it was started from, and programs such as
//! `wsl.exe` leave that console with `DISABLE_NEWLINE_AUTO_RETURN` set: a bare
//! `\n` then moves down without returning to the first column. The mode is
//! shared with those programs, so instead of changing it, text written to a
//! console ends its lines with `\r\n`. Files and pipes keep `\n`.
//!
//! On Windows the macros below replace the standard ones in the whole crate,
//! so this module must be declared before the others.

/// `text` as it must be written: with `\r\n` line endings for a console,
/// unchanged otherwise.
#[cfg(any(windows, test))]
pub fn line_endings(text: String, console: bool) -> String {
    if console {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text
    }
}

#[cfg(windows)]
macro_rules! print {
    ($($arg:tt)*) => {
        ::std::print!("{}", $crate::console::line_endings(
            ::std::format!($($arg)*),
            ::std::io::IsTerminal::is_terminal(&::std::io::stdout()),
        ))
    };
}

#[cfg(windows)]
macro_rules! println {
    ($($arg:tt)*) => {
        print!("{}\n", ::std::format_args!($($arg)*))
    };
}

#[cfg(windows)]
macro_rules! eprintln {
    ($($arg:tt)*) => {
        ::std::eprint!("{}", $crate::console::line_endings(
            ::std::format!("{}\n", ::std::format_args!($($arg)*)),
            ::std::io::IsTerminal::is_terminal(&::std::io::stderr()),
        ))
    };
}

#[cfg(test)]
mod tests {
    use super::line_endings;

    #[test]
    fn a_console_gets_carriage_returns() {
        assert_eq!(
            line_endings("one\n\ntwo\n".into(), true),
            "one\r\n\r\ntwo\r\n"
        );
    }

    #[test]
    fn existing_carriage_returns_are_not_doubled() {
        assert_eq!(line_endings("one\r\ntwo\n".into(), true), "one\r\ntwo\r\n");
    }

    #[test]
    fn files_and_pipes_are_unchanged() {
        assert_eq!(line_endings("one\ntwo\n".into(), false), "one\ntwo\n");
    }
}
