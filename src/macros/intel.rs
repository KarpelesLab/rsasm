//! Intel 8080/8085 Assembly Language Programming Manual, chapter 5,
//! pp. 5-10 to 5-11. NUL inspects macro text before expression parsing.
//! In particular, NUL X&Y must not evaluate either argument as a symbol.

pub(crate) fn args(text: &str) -> Vec<&str> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    super::split_params(text)
        .into_iter()
        .map(|p| {
            let p = p.trim();
            if p == "''" {
                ""
            } else {
                p.strip_prefix('<')
                    .and_then(|s| s.strip_suffix('>'))
                    .unwrap_or(p)
            }
        })
        .collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '?' | '@' | '$' | '.')
}

fn group(s: &str) -> (&str, &str) {
    s.split_at(s.find(|c| !word(c) && c != '&').unwrap_or(s.len()))
}

// Strip an ampersand only next to a dummy parameter of this macro.
// In quotes the ampersand also opts that parameter into substitution.
fn append(out: &mut String, group: &str, bindings: &[(String, String)], quoted: bool) {
    if quoted && !group.contains('&') {
        out.push_str(group);
        return;
    }
    let mut substituted = false;
    for (i, part) in group.split('&').enumerate() {
        let value = bindings
            .iter()
            .find(|(p, _)| p.eq_ignore_ascii_case(part))
            .map(|(_, v)| v.as_str());
        if i > 0 && !substituted && value.is_none() {
            out.push('&');
        }
        out.push_str(value.unwrap_or(part));
        substituted = value.is_some();
    }
}

pub(crate) fn expand(body: &str, bindings: &[(String, String)]) -> String {
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        let mut rest = line;
        let mut quote = None;
        while let Some(c) = rest.chars().next() {
            if c == ';' && quote.is_none() {
                out.push_str(rest);
                break;
            }
            if word(c) || c == '&' {
                let (token, tail) = group(rest);
                rest = tail;
                if quote.is_none()
                    && token.eq_ignore_ascii_case("NUL")
                    && tail.starts_with([' ', '\t'])
                {
                    let (operand, after) = group(tail.trim_start_matches([' ', '\t']));
                    if !operand.is_empty() {
                        let start = out.len();
                        append(&mut out, operand, bindings, false);
                        let is_null = out.len() == start;
                        out.truncate(start);
                        out.push_str(if is_null { "0FFFFH" } else { "0" });
                        rest = after;
                        continue;
                    }
                }
                append(&mut out, token, bindings, quote.is_some());
                continue;
            }
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() && matches!(c, '\'' | '"') {
                quote = Some(c);
            }
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}
