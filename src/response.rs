//! Expand GNU-style response files before processing driver options.

use std::path::Path;
use std::{fs, io};

/// Split a response file into arguments. Quotes can appear within an
/// argument. As in libiberty, inside double quotes a backslash only quotes
/// a backslash, double quote, dollar, backtick or newline.
fn split(text: &str) -> Result<Vec<String>, &'static str> {
    let mut args = Vec::new();
    let mut arg = String::new();
    let mut started = false;
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\0' => return Err("unexpected NUL byte"),
            c if Some(c) == quote => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(ch),
            '\\' if quote.is_none()
                || (quote == Some('"')
                    && matches!(chars.peek(), Some('\\' | '"' | '$' | '`' | '\n' | '\r'))) =>
            {
                match chars.next() {
                    None => return Err("trailing backslash"),
                    Some('\0') => return Err("unexpected NUL byte"),
                    Some('\n') => continue,
                    Some('\r') if chars.next_if_eq(&'\n').is_some() => continue,
                    Some(c) => arg.push(c),
                }
            }
            c if quote.is_none() && c.is_ascii_whitespace() => {
                if started {
                    args.push(std::mem::take(&mut arg));
                    started = false;
                }
                continue;
            }
            c => arg.push(c),
        }
        started = true;
    }
    if quote.is_some() {
        return Err("unterminated quote");
    }
    if started {
        args.push(arg);
    }
    Ok(args)
}

/// Nested response files share the driver's working directory. Expand
/// iteratively so a chain cannot use up the call stack. A total cap also
/// bounds repeated inclusions in the absence of a cycle.
pub fn expand(args: Vec<String>) -> Result<Vec<String>, String> {
    if !args.iter().any(|s| s.starts_with('@')) {
        return Ok(args);
    }
    let mut out = Vec::new();
    let mut stack = vec![(None, args.into_iter())];
    let mut files = 0;
    let mut literal = false;
    while let Some((_, pending)) = stack.last_mut() {
        let Some(arg) = pending.next() else {
            stack.pop();
            continue;
        };
        literal |= arg == "--";
        let Some(name) = arg.strip_prefix('@').filter(|s| !literal && !s.is_empty()) else {
            out.push(arg);
            continue;
        };
        let path = Path::new(name);
        let error = |e: io::Error| format!("cannot read response file `{name}`: {e}");
        let metadata = match path.metadata() {
            // A missing file leaves @name as an ordinary input path.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                out.push(arg);
                continue;
            }
            other => other.map_err(error)?,
        };
        if !metadata.is_file() {
            return Err(format!("response file `{name}` is not a regular file"));
        }
        let key = path.canonicalize().map_err(error)?;
        if stack.iter().any(|(p, _)| p.as_ref() == Some(&key)) {
            return Err(format!("recursive response file `{name}`"));
        }
        files += 1;
        if files > 2000 {
            return Err("too many response files".into());
        }
        let text = fs::read_to_string(path).map_err(error)?;
        let args = split(&text).map_err(|e| format!("response file `{name}`: {e}"))?;
        stack.push((Some(key), args.into_iter()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_words_preserve_escapes_and_empty_arguments() {
        let text = r#"ab"c d"ef a\ b 'c\d' "e\f\$g\"" "" ''"#;
        assert_eq!(
            split(text).unwrap(),
            ["abc def", "a b", "c\\d", "e\\f$g\"", "", ""]
        );
        assert_eq!(split("a\\\nb\\\r\nc\r\n d").unwrap(), ["abc", "d"]);
        assert!(split("  \r\n").unwrap().is_empty());
        for bad in ["\0", "arg\\", "'unfinished", "x\""] {
            assert!(split(bad).is_err(), "{bad:?}");
        }
    }
}
