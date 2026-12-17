//! Desktop entry `Exec` command-line processing.

/// Strips XDG desktop entry field codes (`%f`, `%u`, `%F`, `%U`, `%d`, `%D`,
/// `%n`, `%N`, `%v`, `%m`, `%i`, `%c`, `%k`), turns `%%` into `%`, and unescapes
/// `\n`, `\t`, `\r`, and `\\`.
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
            '\\' => match chars.as_str().chars().next() {
                Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('t') => {
                    chars.next();
                    out.push('\t');
                }
                Some('r') => {
                    chars.next();
                    out.push('\r');
                }
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                _ => out.push('\\'),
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
    fn unescapes_backslash_sequences() {
        assert_eq!(process_exec("echo \\n\\t\\r\\\\"), "echo \n\t\r\\");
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
