//! Application favourite matching and sorting.

use splinter_ipc::schema::apps::AppEntry;

/// Matches `text` against a case-sensitive glob `pattern` supporting `*` and `?`.
///
/// The pattern must match the entire `text`. `?` matches a single Unicode
/// scalar value (`char`), and `*` matches any sequence of characters.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let mut pi = 0usize;
    let mut ti = 0usize;
    let mut star: Option<(usize, usize)> = None;

    while let Some(&tc) = txt.get(ti) {
        match pat.get(pi).copied() {
            Some('?') => {
                pi += 1;
                ti += 1;
            }
            Some('*') => {
                star = Some((pi, ti));
                pi += 1;
            }
            Some(pc) if pc == tc => {
                pi += 1;
                ti += 1;
            }
            _ => {
                if let Some((sp, st)) = star {
                    pi = sp + 1;
                    let next_st = st + 1;
                    star = Some((sp, next_st));
                    ti = next_st;
                } else {
                    return false;
                }
            }
        }
    }

    while pat.get(pi) == Some(&'*') {
        pi += 1;
    }

    pi == pat.len()
}

/// Returns `true` if `name` matches any glob pattern in `patterns`.
pub fn is_favourite(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|p| glob_match(p, name))
}

/// Sorts application entries in place: favourites first, then higher launch
/// count, then `name` ascending, then `id` ascending.
pub fn sort_apps(entries: &mut [AppEntry], patterns: &[String]) {
    entries.sort_by(|a, b| {
        let a_fav = is_favourite(patterns, &a.name);
        let b_fav = is_favourite(patterns, &b.name);
        b_fav
            .cmp(&a_fav)
            .then_with(|| b.frequency.cmp(&a.frequency))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use splinter_ipc::schema::apps::AppEntry;

    use super::{glob_match, is_favourite, sort_apps};

    fn make_entry(id: &str, name: &str, frequency: i64) -> AppEntry {
        AppEntry {
            id: id.to_string(),
            name: name.to_string(),
            exec: String::new(),
            frequency,
            comment: None,
            icon: None,
            generic_name: None,
            categories: Vec::new(),
            keywords: Vec::new(),
        }
    }

    #[test]
    fn glob_wildcards_start_middle_end() {
        assert!(glob_match("*fox", "Firefox"));
        assert!(!glob_match("*fox", "Firefox Nightly"));

        assert!(glob_match("Fire*Browser", "Firefox Web Browser"));
        assert!(!glob_match("Fire*Browser", "Chrome Web Browser"));

        assert!(glob_match("Fire*", "Firefox"));
        assert!(!glob_match("Fire*", "IceFirefox"));

        assert!(glob_match("?oo", "foo"));
        assert!(glob_match("f?o", "foo"));
        assert!(glob_match("fo?", "foo"));
        assert!(!glob_match("f?o", "fooo"));
        assert!(!glob_match("Firefox", "firefox"));
    }

    #[test]
    fn glob_question_mark_matches_non_ascii_char() {
        assert!(glob_match("?", "é"));
        assert!(glob_match("a?c", "a🦀c"));
        assert!(!glob_match("??", "é"));
        assert!(!glob_match("?", "ab"));
    }

    #[test]
    fn glob_empty_pattern() {
        assert!(glob_match("", ""));
        assert!(!glob_match("", "a"));
    }

    #[test]
    fn glob_many_stars_against_long_name() {
        let long_name = "a".repeat(1000);
        let matching_pattern = format!("{}a", "*".repeat(30));
        let non_matching_pattern = format!("{}z", "*".repeat(30));

        assert!(glob_match(&matching_pattern, &long_name));
        assert!(!glob_match(&non_matching_pattern, &long_name));
    }

    #[test]
    fn favourite_matching() {
        let patterns = vec!["Firefox*".to_string(), "*Term".to_string()];
        assert!(is_favourite(&patterns, "Firefox Nightly"));
        assert!(is_favourite(&patterns, "Alacritty Term"));
        assert!(!is_favourite(&patterns, "Chromium"));
        assert!(!is_favourite(&[], "Firefox"));
    }

    #[test]
    fn sort_orders_by_all_four_keys() {
        let patterns = vec!["Fav*".to_string()];
        let mut entries = vec![
            make_entry("b.desktop", "Beta", 10),
            make_entry("a2.desktop", "Alpha", 5),
            make_entry("a1.desktop", "Alpha", 5),
            make_entry("c.desktop", "Gamma", 5),
            make_entry("fav_low.desktop", "Fav Low", 1),
            make_entry("fav_high.desktop", "Fav High", 3),
        ];

        sort_apps(&mut entries, &patterns);

        let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "fav_high.desktop",
                "fav_low.desktop",
                "b.desktop",
                "a1.desktop",
                "a2.desktop",
                "c.desktop",
            ]
        );
    }
}
