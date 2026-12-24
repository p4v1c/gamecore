//! What the server is told by its environment, as each system stores it. Spec 11 §3.4.

use anyhow::{Result, bail};

/// A line of `session.env`: read to the letter, no quotes.
pub fn plain_line(name: &str, value: &str) -> Result<String> {
    Ok(format!("{name}={}", one_line(name, value)?))
}

/// A line of a systemd unit, which reads quotes, backslashes and `%`.
pub fn systemd_line(name: &str, value: &str) -> Result<String> {
    let value = one_line(name, value)?.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    Ok(format!("Environment=\"{name}={value}\""))
}

/// A value with a line break would write a second variable, or a second order of the unit.
fn one_line<'a>(name: &str, value: &'a str) -> Result<&'a str> {
    if value.contains(char::is_control) {
        bail!("{name} holds a line break or another character nobody can type");
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R10
    #[test]
    fn a_key_reaches_the_server_unchanged() {
        let key = r#"a b"c\d%e'"#;
        assert_eq!(plain_line("KEY", key).unwrap(), format!("KEY={key}"));
        assert_eq!(systemd_line("KEY", key).unwrap(), r#"Environment="KEY=a b\"c\\d%%e'""#);
    }

    // spec 11 R11
    #[test]
    fn a_key_with_a_line_break_is_refused() {
        assert!(plain_line("KEY", "a\nEVIL=1").is_err());
        assert!(systemd_line("KEY", "a\nExecStart=/evil").is_err());
    }
}
