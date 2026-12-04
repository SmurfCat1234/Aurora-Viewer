//! The Android test-variable file: `AURORA_*` variables read from the app's
//! private files folder, because an APK has no shell to set them.
//!
//! The parser is pure and builds on every system, so its tests run in the
//! desktop CI; only `android.rs` applies the result, and only on a
//! debuggable build (the only kind `adb shell run-as` can write the file to).

/// Name of the optional file, in the app's private files folder
/// (`Context.getFilesDir()`), that holds `AURORA_*` variables for the launch.
/// See docs/TESTING.md, "Android".
pub(crate) const ENV_FILE: &str = "aurora-env.txt";

/// One line of an [`ENV_FILE`] that is not applied, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Skipped {
    /// 1-based line number.
    pub line: usize,
    pub reason: &'static str,
}

/// The variables of an [`ENV_FILE`] and the lines it ignores.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct EnvFile {
    /// `(key, value)` in file order. A key given twice keeps its last value,
    /// as a shell would, and appears once, at its last line.
    pub vars: Vec<(String, String)>,
    pub skipped: Vec<Skipped>,
}

/// Parses an [`ENV_FILE`]: one `KEY=VALUE` per line, `#` comments and blank
/// lines ignored, Windows (CRLF) line ends and a UTF-8 byte order mark
/// accepted, spaces around the key and the value trimmed, one pair of
/// matching quotes around the value removed, an optional `export ` prefix
/// allowed. Only keys made of `AURORA_` and at least one more character of
/// `A-Z`, `0-9` or `_` are kept, and a value may not hold a NUL character:
/// `std::env::set_var` panics on those.
pub(crate) fn parse(text: &str) -> EnvFile {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = EnvFile::default();
    for (index, raw) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            out.skipped.push(Skipped {
                line: line_no,
                reason: "no '='",
            });
            continue;
        };
        let key = key.trim();
        if !valid_key(key) {
            out.skipped.push(Skipped {
                line: line_no,
                reason: "not an AURORA_* name",
            });
            continue;
        }
        let value = unquote(value.trim());
        if value.contains('\0') {
            out.skipped.push(Skipped {
                line: line_no,
                reason: "NUL in the value",
            });
            continue;
        }
        out.vars.retain(|(k, _)| k != key);
        out.vars.push((key.to_owned(), value.to_owned()));
    }
    out
}

fn valid_key(key: &str) -> bool {
    key.strip_prefix("AURORA_")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'))
}

/// Removes one pair of matching `"` or `'` around `value`.
fn unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = value.strip_prefix(quote).and_then(|v| v.strip_suffix(quote)) {
            return inner;
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(text: &str) -> Vec<(String, String)> {
        parse(text).vars
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn android_env_basic_pairs() {
        assert_eq!(
            vars("AURORA_DEMO=1\nAURORA_DEMO_MAP=1\n"),
            pairs(&[("AURORA_DEMO", "1"), ("AURORA_DEMO_MAP", "1")])
        );
    }

    #[test]
    fn android_env_comments_and_blank_lines() {
        let parsed = parse("# a comment\n\n   \n  # indented comment\nAURORA_DEMO=1\n");
        assert_eq!(parsed.vars, pairs(&[("AURORA_DEMO", "1")]));
        assert!(parsed.skipped.is_empty());
    }

    #[test]
    fn android_env_other_names_are_skipped() {
        let parsed = parse("PATH=/x\nLD_PRELOAD=/data/x.so\naurora_demo=1\nAURORA_=1\nAURORA_DEMO=1\n");
        assert_eq!(parsed.vars, pairs(&[("AURORA_DEMO", "1")]));
        assert_eq!(parsed.skipped.iter().map(|s| s.line).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn android_env_bad_key_characters_are_skipped() {
        // set_var panics on a NUL in the key; spaces or lower case are not ours.
        let parsed = parse("AURORA_DE\0MO=1\nAURORA_DE MO=1\nAURORA_demo=1\n");
        assert!(parsed.vars.is_empty());
        assert_eq!(parsed.skipped.len(), 3);
    }

    #[test]
    fn android_env_nul_in_value_is_skipped() {
        let parsed = parse("AURORA_DEMO=1\0\n");
        assert!(parsed.vars.is_empty());
        assert_eq!(
            parsed.skipped,
            [Skipped {
                line: 1,
                reason: "NUL in the value"
            }]
        );
    }

    #[test]
    fn android_env_equals_in_value() {
        assert_eq!(
            vars("AURORA_DEMO_SPLASH=shaders:23/61=x\n"),
            pairs(&[("AURORA_DEMO_SPLASH", "shaders:23/61=x")])
        );
    }

    #[test]
    fn android_env_empty_value_is_kept() {
        assert_eq!(vars("AURORA_DEMO=\n"), pairs(&[("AURORA_DEMO", "")]));
    }

    #[test]
    fn android_env_whitespace_is_trimmed() {
        assert_eq!(
            vars("  AURORA_DEMO  =  1  \n\tAURORA_FOG\t=\toff\t\n"),
            pairs(&[("AURORA_DEMO", "1"), ("AURORA_FOG", "off")])
        );
    }

    #[test]
    fn android_env_crlf_and_bom() {
        assert_eq!(
            vars("\u{feff}AURORA_DEMO=1\r\nAURORA_DEMO_MAP=1\r\n"),
            pairs(&[("AURORA_DEMO", "1"), ("AURORA_DEMO_MAP", "1")])
        );
    }

    #[test]
    fn android_env_quotes_are_removed_once() {
        assert_eq!(
            vars("AURORA_A=\"a b\"\nAURORA_B='c'\nAURORA_C=\"d'\nAURORA_D=\"\"e\"\"\n"),
            pairs(&[("AURORA_A", "a b"), ("AURORA_B", "c"), ("AURORA_C", "\"d'"), ("AURORA_D", "\"e\"")])
        );
    }

    #[test]
    fn android_env_export_prefix() {
        assert_eq!(vars("export AURORA_DEMO=1\n"), pairs(&[("AURORA_DEMO", "1")]));
    }

    #[test]
    fn android_env_duplicate_key_keeps_last() {
        assert_eq!(
            vars("AURORA_DEMO=1\nAURORA_FOG=off\nAURORA_DEMO=0\n"),
            pairs(&[("AURORA_FOG", "off"), ("AURORA_DEMO", "0")])
        );
    }

    #[test]
    fn android_env_line_without_equals_is_skipped() {
        let parsed = parse("AURORA_DEMO\n");
        assert!(parsed.vars.is_empty());
        assert_eq!(parsed.skipped, [Skipped { line: 1, reason: "no '='" }]);
    }
}
