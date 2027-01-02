use anyhow::{Result, ensure};
use std::{ops::Range, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Source {
    #[default]
    Zsh,
    Zprofile,
    Bash,
    BashProfile,
    Ssh,
}
impl Source {
    pub const ALL: [Self; 5] = [
        Self::Zsh,
        Self::Zprofile,
        Self::Bash,
        Self::BashProfile,
        Self::Ssh,
    ];
    pub fn zsh(self) -> bool {
        matches!(self, Self::Zsh | Self::Zprofile)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Zsh => ".zshrc",
            Self::Zprofile => ".zprofile",
            Self::Bash => ".bashrc",
            Self::BashProfile => ".bash_profile",
            Self::Ssh => "SSH",
        }
    }
    pub fn path(self) -> Result<PathBuf> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| anyhow::anyhow!("Home directory unavailable"))?;
        if self == Self::Ssh {
            return Ok(home.join(".ssh/config"));
        }
        let dir = if self.zsh() {
            std::env::var_os("ZDOTDIR")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or(home)
        } else {
            home
        };
        ensure!(dir.is_absolute(), "Relative ZDOTDIR is unsupported");
        Ok(dir.join(self.label()))
    }
}

#[derive(Clone, Default)]
pub(super) struct Form {
    pub values: [String; 5],
    pub index: Option<usize>,
}
pub(super) struct Entry {
    pub name: String,
    pub kind: &'static str,
    pub editable: bool,
    pub connect: bool,
    range: Range<usize>,
    pub values: [String; 5],
}
impl Entry {
    fn new(name: &str, kind: &'static str, range: Range<usize>) -> Self {
        let mut values: [String; 5] = Default::default();
        values[0] = name.into();
        Self {
            name: name.into(),
            kind,
            range,
            values,
            editable: false,
            connect: false,
        }
    }
}
pub(super) fn host(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
fn simple(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-:@/+".contains(&c))
}
const KEYS: [&str; 5] = ["Host", "HostName", "User", "Port", "IdentityFile"];
fn pair(line: &str) -> (&str, &str) {
    let s = line.split('#').next().unwrap().trim();
    let i = s.find([' ', '\t', '=']).unwrap_or(s.len());
    (&s[..i], s[i..].trim_start_matches([' ', '\t', '=']))
}
fn field_ok(n: usize, s: &str) -> bool {
    match n {
        0 => host(s),
        1 => simple(s) && !s.contains(['@', '/', '+']),
        2 => host(s),
        3 => s.parse::<u16>().is_ok_and(|n| n != 0) && s.bytes().all(|b| b.is_ascii_digit()),
        4 => {
            simple(s.strip_prefix('~').unwrap_or(s)) && (s.starts_with("~/") || s.starts_with('/'))
        }
        _ => false,
    }
}

pub(super) fn entries(source: Source, text: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    let mut at = 0;
    let mut simple_context = true;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if source == Source::Ssh {
            let (k, v) = pair(line);
            if k.eq_ignore_ascii_case("host") || k.eq_ignore_ascii_case("match") {
                let connect = k.eq_ignore_ascii_case("host") && host(v);
                let mut entry = Entry::new(
                    if k.eq_ignore_ascii_case("host") {
                        v
                    } else {
                        "Match rule"
                    },
                    if connect { "SSH host" } else { "Advanced" },
                    start..at,
                );
                entry.connect = connect;
                entry.editable = connect && !line.contains('#');
                out.push(entry);
            } else if let Some(entry) = out.last_mut() {
                entry.range.end = at;
                if let Some(n) = KEYS.iter().position(|key| key.eq_ignore_ascii_case(k))
                    && field_ok(n, v)
                    && entry.values[n].is_empty()
                {
                    entry.values[n] = v.into();
                } else {
                    entry.editable = false;
                }
                if line.contains('#') {
                    entry.editable = false;
                }
            }
            continue;
        }
        // Index names without evaluating values. Never patch the interior of an
        // unknown shell construct (including heredocs and multi-line quotes).
        if let Some(rest) = trimmed.strip_prefix("alias ")
            && let Some((name, value)) = rest.split_once('=')
            && host(name)
        {
            let mut entry = Entry::new(name, "Alias", start..at);
            if simple_context
                && line.starts_with("alias ")
                && let Some(body) = alias_body(value)
            {
                entry.values[1] = body.into();
                entry.editable = true;
            } else if alias_body(value).is_none() {
                simple_context = false;
            }
            out.push(entry);
        } else {
            if let Some(rest) = trimmed.strip_prefix("export ")
                && let Some((name, _)) = rest.split_once('=')
                && host(name)
            {
                out.push(Entry::new(name, "Environment variable", start..at));
            } else if let Some(name) = trimmed
                .strip_prefix("function ")
                .and_then(|s| s.split([' ', '(']).next())
                .or_else(|| trimmed.split_once("()").map(|(name, _)| name.trim()))
                && host(name)
            {
                out.push(Entry::new(name, "Function", start..at));
            }
            let plain_assignment = trimmed
                .strip_prefix("export ")
                .unwrap_or(trimmed)
                .split_once('=')
                .is_some_and(|(name, value)| host(name) && alias_body(value).is_some());
            if !plain_assignment
                && (!trimmed.split_whitespace().all(simple)
                    || matches!(
                        trimmed.split_whitespace().next(),
                        Some(
                            "if" | "case"
                                | "for"
                                | "while"
                                | "until"
                                | "select"
                                | "function"
                                | "repeat"
                        )
                    ))
            {
                simple_context = false;
            }
        }
    }
    if source == Source::Ssh {
        for entry in &mut out {
            let body = &text[entry.range.clone()];
            if body
                .lines()
                .any(|line| line.trim().is_empty() || line.contains('#'))
            {
                entry.editable = false;
            }
        }
    }
    out
}
fn alias_body(s: &str) -> Option<&str> {
    if let Some(body) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
        && !body.contains('\'')
    {
        return Some(body);
    }
    if let Some(body) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
        && !body.contains(['"', '$', '\x60', '\\', '!'])
    {
        return Some(body);
    }
    simple(s).then_some(s)
}
pub(super) fn change(source: Source, text: &str, form: &Form, remove: bool) -> Result<String> {
    let items = entries(source, text);
    let existing = if let Some(index) = form.index {
        Some(
            items
                .get(index)
                .filter(|e| e.editable)
                .ok_or_else(|| anyhow::anyhow!("Edit this entry in the source file"))?,
        )
    } else {
        None
    };
    let mut result = text.to_owned();
    if remove {
        let entry = existing.ok_or_else(|| anyhow::anyhow!("Choose an entry"))?;
        result.replace_range(entry.range.clone(), "");
        return Ok(result);
    }
    let name = &form.values[0];
    ensure!(
        host(name),
        "Use a simple name with letters, digits, dots, underscores or hyphens"
    );
    ensure!(
        !items
            .iter()
            .enumerate()
            .any(|(n, e)| Some(n) != form.index && e.name.eq_ignore_ascii_case(name)),
        "That name already exists"
    );
    let mut body = String::new();
    if source == Source::Ssh {
        for (n, v) in form.values.iter().enumerate() {
            if v.is_empty() && n > 1 {
                continue;
            }
            ensure!(
                field_ok(n, v),
                "Check {}. Use a literal value without spaces or expansions",
                KEYS[n]
            );
            body.push_str(&format!(
                "{}{} {}\n",
                if n == 0 { "" } else { "    " },
                KEYS[n],
                v
            ));
        }
    } else {
        let cmd = &form.values[1];
        ensure!(
            !cmd.trim().is_empty() && !cmd.contains('\'') && !cmd.chars().any(char::is_control),
            "Use a single line without single quotes. For complex commands, open the source"
        );
        body = format!("alias {name}='{cmd}'\n");
    }
    if text.contains("\r\n") {
        body = body.replace('\n', "\r\n")
    }
    if let Some(e) = existing {
        if !text[e.range.clone()].ends_with('\n') {
            body.truncate(body.trim_end_matches(['\n', '\r']).len());
        }
        result.replace_range(e.range.clone(), &body)
    } else if source == Source::Ssh {
        let at = items.first().map_or(text.len(), |e| e.range.start);
        if at > 0 && !text[..at].ends_with('\n') {
            body.insert(0, '\n')
        }
        if at < text.len() {
            body.push('\n')
        }
        result.insert_str(at, &body)
    } else {
        if !text.is_empty() && !text.ends_with('\n') {
            result.push('\n')
        }
        result.push_str(&body)
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ssh_preserves_complex_sections_and_rejects_directive_injection() {
        let tail = "# Keep\nHost *.internal\n    ProxyJump bastion\nMatch exec \"false\"\n    IdentityFile ~/.ssh/work\n";
        let text = format!("Include extra\nHost gantry\n    HostName private.test\n\n{tail}");
        let rows = entries(Source::Ssh, &text);
        assert!(rows[0].editable && rows[0].connect && !rows[1].editable && !rows[2].connect);
        let mut form = Form {
            values: rows[0].values.clone(),
            index: Some(0),
        };
        form.values[3] = "2202".into();
        let next = change(Source::Ssh, &text, &form, false).unwrap();
        assert!(next.ends_with(tail) && next.contains("Port 2202"));
        assert_eq!(
            change(Source::Ssh, &text, &form, true).unwrap(),
            format!("Include extra\n\n{tail}")
        );
        for invalid in ["22\nProxyCommand test", "0", "99999"] {
            form.values[3] = invalid.into();
            assert!(change(Source::Ssh, &text, &form, false).is_err());
        }
        assert!(!host("-oProxyCommand"));
        assert!(
            !entries(
                Source::Ssh,
                "Host foo\n IdentityFile ~/.ssh/foo\n IdentityFile ~/.ssh/bar"
            )[0]
            .editable
        );
    }
    #[test]
    fn only_literal_aliases_are_rewritten() {
        let text = "# comment\nalias ll='ls'\nexport TOKEN=secret\nalias msg=\"$HOME\"\n";
        let rows = entries(Source::Zsh, text);
        assert!(rows[0].editable && !rows[1].editable && !rows[2].editable);
        assert!(!rows[1].values.join("").contains("secret"));
        let mut form = Form {
            index: Some(0),
            values: rows[0].values.clone(),
        };
        form.values[1] = "ls -lah".into();
        assert_eq!(
            change(Source::Zsh, text, &form, false).unwrap(),
            text.replace("'ls'", "'ls -lah'")
        );
        form.values[1] = "x'; touch /bad".into();
        assert!(change(Source::Zsh, text, &form, false).is_err());
        assert!(!entries(Source::Bash, "cat <<EOF\nalias nope='pwd'\nEOF")[0].editable);
    }
}
