//! RFC 6901 JSON pointers.

/// Escapes one reference token: `~` becomes `~0` and `/` becomes `~1`.
pub fn escape_token(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    for ch in token.chars() {
        match ch {
            '~' => out.push_str("~0"),
            '/' => out.push_str("~1"),
            _ => out.push(ch),
        }
    }
    out
}

/// Joins reference tokens into an absolute pointer.
///
/// The empty path is the whole document, rendered as the empty string.
pub fn join_pointer(tokens: &[String]) -> String {
    let mut out = String::new();
    for token in tokens {
        out.push('/');
        out.push_str(&escape_token(token));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{escape_token, join_pointer};

    #[test]
    fn tokens_escape_tilde_and_slash() {
        assert_eq!(escape_token("a/b~c"), "a~1b~0c");
        assert_eq!(escape_token("plain"), "plain");
    }

    #[test]
    fn an_empty_path_is_the_document_root() {
        assert_eq!(join_pointer(&[]), "");
        assert_eq!(
            join_pointer(&["VLAN".to_string(), "Vlan100".to_string()]),
            "/VLAN/Vlan100"
        );
    }
}
