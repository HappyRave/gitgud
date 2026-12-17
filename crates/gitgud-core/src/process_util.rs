use std::process::Command;

pub(crate) fn redact_credentials(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(sep) = rest.find("://") {
        let scheme = &rest[..sep];
        let scheme_len = scheme
            .bytes()
            .rev()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            .count();
        let after_sep = &rest[sep + 3..];
        let auth_end = after_sep
            .find(|c: char| matches!(c, '/' | '?' | '#' | '\'' | '"') || c.is_whitespace())
            .unwrap_or(after_sep.len());
        let authority = &after_sep[..auth_end];
        if scheme_len > 0
            && let Some(at) = authority.rfind('@')
        {
            out.push_str(&rest[..sep + 3]);
            out.push_str("***");
            out.push_str(&authority[at..]);
            rest = &after_sep[auth_end..];
            continue;
        }
        out.push_str(&rest[..sep + 3]);
        rest = after_sep;
    }
    out.push_str(rest);
    out
}

#[cfg(windows)]
pub(crate) fn no_console_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn no_console_window(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::redact_credentials;

    #[test]
    fn redacts_embedded_url_credentials() {
        assert_eq!(
            redact_credentials("fatal: https://alice:s3cr3t@github.com/org/repo.git failed"),
            "fatal: https://***@github.com/org/repo.git failed"
        );
        assert_eq!(
            redact_credentials("https://ghp_token@github.com/org/repo.git"),
            "https://***@github.com/org/repo.git"
        );
        assert_eq!(
            redact_credentials("https://user:p@ss@word@example.com/repo.git"),
            "https://***@example.com/repo.git"
        );
        assert_eq!(
            redact_credentials("git@github.com:org/repo.git and dev@example.com"),
            "git@github.com:org/repo.git and dev@example.com"
        );
        assert_eq!(redact_credentials("plain git error"), "plain git error");
    }
}
