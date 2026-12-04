//! How Multica tells repositories apart, so that the forms one repository's URL takes (https, ssh,
//! the scp shorthand, with or without a user name, a default port or `.git`) name it once.

use std::fmt;

/// A repository as Multica tells repositories apart: the host in lower case, without the port its
/// scheme implies, then `/` and the path without its slashes at either end and a trailing `.git`.
/// The path keeps its case, since a forge may tell paths apart by it. A URL that names no host,
/// such as a local path, is its own identity and is the same only as itself.
///
/// The rule is Multica's, which its daemon (`repoIdentity`) and web (`repositoryIdentity`) apply
/// to refuse a repository twice; Steprail compares only identities it made itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepositoryIdentity(String);

/// The port each scheme implies when a URL names none.
const DEFAULT_PORTS: [(&str, &str); 4] = [
    ("http", "80"),
    ("https", "443"),
    ("ssh", "22"),
    ("git", "9418"),
];

impl RepositoryIdentity {
    /// The identity of the repository `url` names.
    #[must_use]
    pub fn of_url(url: &str) -> Self {
        let url = url.trim();
        Self(host_and_path(url).unwrap_or_else(|| url.to_owned()))
    }

    /// As recorded and shown, such as `github.com/acme/api`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// An identity read back as it was recorded.
    #[must_use]
    pub fn recorded(identity: &str) -> Self {
        Self(identity.to_owned())
    }
}

impl fmt::Display for RepositoryIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `host/path` for a URL that names a host and a path, else `None`.
fn host_and_path(url: &str) -> Option<String> {
    let (host, path) = if url.contains("://") {
        with_scheme(url)?
    } else {
        scp_like(url)?
    };
    let path = path.trim_matches('/');
    let path = match path.len().checked_sub(4) {
        Some(stem)
            if stem > 0
                && path.is_char_boundary(stem)
                && path[stem..].eq_ignore_ascii_case(".git") =>
        {
            &path[..stem]
        }
        _ => path,
    };
    (!host.is_empty() && !path.is_empty()).then(|| format!("{}/{path}", host.to_lowercase()))
}

/// The host, with its port unless the scheme implies it, and the path of `scheme://authority/path`
/// (RFC 3986), or `None` for a scheme or port that is not one.
fn with_scheme(url: &str) -> Option<(String, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let mut letters = scheme.chars();
    let valid_scheme = letters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && letters
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '+' | '-' | '.'));
    if !valid_scheme {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, rest) = rest.split_at(end);
    let path = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host_port)| host_port);
    let (host, port) = match host_port.strip_prefix('[') {
        Some(bracketed) => {
            let (host, after) = bracketed.split_once(']')?;
            (host, after.strip_prefix(':'))
        }
        None => match host_port.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        },
    };
    let port = port.filter(|port| !port.is_empty());
    if port.is_some_and(|port| !port.bytes().all(|byte| byte.is_ascii_digit())) {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let implied = DEFAULT_PORTS
        .iter()
        .find_map(|(name, port)| (*name == scheme).then_some(*port));
    Some(match port {
        Some(port) if Some(port) != implied => (format!("{host}:{port}"), path),
        _ => (host.to_owned(), path),
    })
}

/// The host and path of the scp shorthand `[user@]host:path`, whose host holds no `/`, `:` or
/// space, or `None` for anything else.
fn scp_like(url: &str) -> Option<(String, &str)> {
    let (before, path) = url.split_once(':')?;
    let no_space_or_slash = |part: &str| {
        !part.is_empty() && !part.contains(|letter: char| letter == '/' || letter.is_whitespace())
    };
    let host = match before.split_once('@') {
        Some((user, host)) if no_space_or_slash(user) => host,
        _ => before,
    };
    (no_space_or_slash(host) && !path.is_empty() && !path.contains('\n'))
        .then(|| (host.to_owned(), path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(url: &str) -> String {
        RepositoryIdentity::of_url(url).to_string()
    }

    #[test]
    fn the_forms_of_one_repository_s_url_are_one_identity_as_multica_tells_them() {
        assert_eq!(
            identity("https://GitHub.com/Acme/Repo.git"),
            "github.com/Acme/Repo"
        );
        assert_eq!(
            identity("git@github.com:acme/repo.git"),
            "github.com/acme/repo"
        );
        assert_eq!(
            identity("https://user:secret@github.com/acme/repo/"),
            "github.com/acme/repo"
        );
        assert_eq!(
            identity("https://git.example.com:443/acme/api.git"),
            identity("git@git.example.com:acme/api.git")
        );
        assert_eq!(
            identity("ssh://git@git.example.com:22/acme/api.git"),
            identity("git@git.example.com:acme/api.git")
        );
        assert_eq!(
            identity("git://example.com:9418/acme/api"),
            "example.com/acme/api"
        );
        assert_ne!(
            identity("https://git.example.com:8443/acme/api.git"),
            identity("https://git.example.com:9443/acme/api.git")
        );
        assert_eq!(
            identity("https://git.example.com:8443/acme/api.git"),
            "git.example.com:8443/acme/api"
        );
        assert_eq!(
            identity("ssh://git@[::1]:2222/acme/api.git"),
            "::1:2222/acme/api"
        );
        assert_eq!(
            identity("https://example.com/acme/api.GIT?ref=x#y"),
            "example.com/acme/api"
        );
    }

    #[test]
    fn a_url_naming_no_host_is_the_same_only_as_itself() {
        assert_eq!(identity(" /srv/git/api.git \n"), "/srv/git/api.git");
        assert_eq!(
            identity("file:///srv/git/api.git"),
            "file:///srv/git/api.git"
        );
        assert_eq!(identity("https://example.com/"), "https://example.com/");
        assert_eq!(
            identity("https://example.com:http/acme/api"),
            "https://example.com:http/acme/api"
        );
        assert_eq!(
            identity("1https://example.com/acme/api"),
            "1https://example.com/acme/api"
        );
    }
}
