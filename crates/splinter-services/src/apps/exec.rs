//! Desktop entry `Exec` command-line processing.

/// Strips XDG desktop entry field codes (`%f`, `%u`, `%F`, `%U`, `%d`, `%D`,
/// `%n`, `%N`, `%v`, `%m`, `%i`, `%c`, `%k`) and turns `%%` into `%`.
///
/// `raw` is the value `freedesktop-desktop-entry` returns, which has already decoded the
/// string escapes (`\\`, `\n`, ...). Unlike zig-shell, which read the file itself, this leaves
/// backslashes alone: decoding them again would corrupt quoted arguments.
pub fn process_exec(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();

    while let Some(c) = chars.next() {
        match c {
            '%' => match chars.as_str().chars().next() {
                Some(
                    'f' | 'u' | 'F' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' | 'i' | 'c' | 'k',
                ) => {
                    chars.next();
                }
                Some('%') => {
                    chars.next();
                    out.push('%');
                }
                _ => out.push('%'),
            },
            _ => out.push(c),
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::process_exec;

    #[test]
    fn strips_field_codes() {
        assert_eq!(process_exec("firefox %u --new-tab"), "firefox  --new-tab");
    }

    #[test]
    fn leaves_decoded_backslashes_alone() {
        // zig's test unescaped here; the library has already decoded the value.
        assert_eq!(process_exec(r#"app "C:\\" \n"#), r#"app "C:\\" \n"#);
    }

    #[test]
    fn literal_percent() {
        assert_eq!(process_exec("echo %%"), "echo %");
    }

    #[test]
    fn trailing_percent_is_preserved() {
        assert_eq!(process_exec("echo %"), "echo %");
    }

    #[test]
    fn trailing_backslash_is_preserved() {
        assert_eq!(process_exec("echo \\"), "echo \\");
    }
}
