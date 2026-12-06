//! Values with their own rules, checked as they are read so an error carries its location.

use std::borrow::Cow;

use jiff::SignedDuration;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;

/// A name: lowercase ASCII letters and digits in words joined by single hyphens, such as `unit-tests`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Name(String);

const NAME_PATTERN: &str = "^[a-z0-9]+(-[a-z0-9]+)*$";

/// A time in RFC 3339, as `jiff` writes a timestamp: a date, a time with optional fractional
/// seconds and an offset. `format: date-time` alone describes a value without a validator having to
/// check it, so a schema gives this pattern beside it.
pub(crate) const RFC_3339_PATTERN: &str =
    "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\\.[0-9]+)?(Z|[+-][0-9]{2}:[0-9]{2})$";

impl TryFrom<String> for Name {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let well_formed = value.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        });
        if well_formed {
            Ok(Self(value))
        } else {
            Err(format!(
                "`{value}` is not a name: use lowercase letters and digits joined by single hyphens"
            ))
        }
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl JsonSchema for Name {
    fn schema_name() -> Cow<'static, str> {
        "Name".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": NAME_PATTERN,
            "description": "Lowercase letters and digits joined by single hyphens."
        })
    }
}

/// A command line, run with `sh -c` at the checkout's root. It must not be blank.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Run(String);

impl TryFrom<String> for Run {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.trim().is_empty() {
            Err("`run` is blank")
        } else {
            Ok(Self(value))
        }
    }
}

impl AsRef<str> for Run {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl JsonSchema for Run {
    fn schema_name() -> Cow<'static, str> {
        "Run".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "minLength": 1,
            "pattern": "\\S",
            "description": "A command line, run with `sh -c` at the checkout's root."
        })
    }
}

/// A beginning a scope may have, such as `api:` or `unit:payments/`: text that is not empty and holds
/// no whitespace, since no scope does.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct ScopePrefix(String);

impl ScopePrefix {
    /// Whether `scope` begins with it.
    #[must_use]
    pub fn begins(&self, scope: &str) -> bool {
        scope.starts_with(&self.0)
    }
}

impl TryFrom<String> for ScopePrefix {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty() {
            Err("a scope prefix is empty".to_owned())
        } else if value.contains(char::is_whitespace) {
            Err(format!(
                "scope prefix `{value}` holds whitespace, which no scope does"
            ))
        } else {
            Ok(Self(value))
        }
    }
}

impl AsRef<str> for ScopePrefix {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl JsonSchema for ScopePrefix {
    fn schema_name() -> Cow<'static, str> {
        "ScopePrefix".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^\\S+$",
            "description": "A beginning a scope may have: text that is not empty and holds no whitespace.",
            "examples": ["api:", "unit:payments/"]
        })
    }
}

/// How long a command may run: a positive duration with units, such as `90s`, `10m` or `1h 30m`.
/// Ten minutes when absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Timeout(SignedDuration);

impl Timeout {
    /// The duration.
    #[must_use]
    pub fn duration(self) -> SignedDuration {
        self.0
    }
}

impl Default for Timeout {
    fn default() -> Self {
        Self(SignedDuration::from_mins(10))
    }
}

impl TryFrom<String> for Timeout {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.parse::<SignedDuration>() {
            Ok(duration) if duration.is_positive() => Ok(Self(duration)),
            Ok(_) => Err(format!("timeout `{value}` is not positive")),
            Err(_) => Err(format!(
                "timeout `{value}` is not a duration with units, such as `90s`, `10m` or `1h 30m`"
            )),
        }
    }
}

impl JsonSchema for Timeout {
    fn schema_name() -> Cow<'static, str> {
        "Timeout".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "description": "A positive duration with units, such as `90s`, `10m` or `1h 30m`.",
            "default": "10m",
            "examples": ["90s", "10m", "1h 30m"]
        })
    }
}

/// A path outside the workdir that the agent CLI's commands may write, from the home directory
/// (`~/.cargo/registry`) or from the file system's root, as both agent CLIs' sandboxes read it. A
/// directory stands for everything beneath it. A trailing `/` is accepted and dropped. The home
/// directory and the root themselves are refused, since opening either leaves the sandbox nothing to
/// keep, and so are a relative path, a pattern, and an empty, `.` or `..` component.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct WritablePath(String);

impl TryFrom<String> for WritablePath {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let path = value.strip_suffix('/').unwrap_or(&value);
        let problem = if value.is_empty() {
            Some("it is empty")
        } else if path.is_empty() {
            Some("it is the whole file system; name the directory a tool writes")
        } else if path == "~" {
            Some("it is the whole home directory; name the directory a tool writes")
        } else if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix('/')) {
            if rest.contains('\\') {
                Some("it holds `\\`; separate its components with `/`")
            } else if rest.contains(['*', '?', '[']) {
                Some("it is a pattern; name the directory a tool writes")
            } else if rest
                .split('/')
                .any(|component| component.is_empty() || component == "." || component == "..")
            {
                Some("it has an empty, `.` or `..` component")
            } else {
                None
            }
        } else {
            Some("it is relative; write it from the home directory (`~/`) or the root (`/`)")
        };
        match problem {
            None => Ok(Self(path.to_owned())),
            Some(problem) => Err(format!("`{value}` is not a writable path: {problem}")),
        }
    }
}

impl AsRef<str> for WritablePath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl JsonSchema for WritablePath {
    fn schema_name() -> Cow<'static, str> {
        "WritablePath".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^(~/|/).",
            "description": "A directory or file from the home directory (`~/`) or the root (`/`), with `/` between its components. Not the home directory or the root themselves, no `*`, `?` or `[`, and no empty, `.` or `..` component.",
            "examples": ["~/.cargo/registry", "~/Library/pnpm/store"]
        })
    }
}
