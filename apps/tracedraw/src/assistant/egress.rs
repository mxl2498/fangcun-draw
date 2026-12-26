//! Outbound gateway domain allowlist (E38).
//!
//! The egress gateway answers one question before any outbound request:
//! may this URL leave the machine? The answer is deny by default, and
//! an allow only when the URL is `https` and its host and port are named
//! by an active rule:
//! - [`EgressPolicy`] holds the parsed rules. An empty policy (the
//!   default) denies every URL with [`DenyReason::NoRules`].
//! - Rules are written as `host`, `host:port`, `*.domain` or
//!   `*.domain:port`. A rule without a port covers the default HTTPS
//!   port 443 only, so any other port must be named. Names are ASCII
//!   domains, normalized to lower case with one trailing dot removed.
//!   Schemes, paths, queries, fragments, user info, IP literals, a bare
//!   `*` and a wildcard over a single label such as `*.com` are refused
//!   while parsing.
//! - [`EgressPolicy::allows`] accepts only `https` (never `http`; plain
//!   HTTP is not upgraded here), refuses user info, controls, whitespace
//!   and backslashes, extracts the host and port, and returns
//!   [`Decision::Allow`] with the matching rule or [`Decision::Deny`]
//!   saying whether the allowlist is empty, the host is not listed, or
//!   only other ports are listed.
//! - `*.domain` matches one or more subdomain labels
//!   (`a.example.com`, `a.b.example.com`) and never the bare root
//!   `example.com`; `evil-example.com` and `example.com.evil.com` match
//!   neither `example.com` nor `*.example.com`.
//! - [`EgressPolicy::allows_redirect`] resolves a redirect `Location`
//!   (absolute, protocol-relative, root-relative, query, fragment or
//!   relative path) against the current URL and re-checks the target,
//!   so a redirect never leaves the allowlist or downgrades to `http`.
//!
//! The module is pure logic and never touches the network. It follows
//! the URL discipline of `assistant::provider::BaseUrl` (B04) and
//! `ai_image_result::validate_public_url` (Q09) without changing them:
//! `BaseUrl` admits loopback `http://` for local development and Q09
//! refuses private addresses, while an egress gateway is stricter about
//! the scheme and about hosts. Keep Q09's address checks alongside this
//! policy for image links.

/// The port used when a URL or a rule names none: HTTPS on 443.
pub const DEFAULT_HTTPS_PORT: u16 = 443;
/// The longest URL [`EgressPolicy::allows`] examines, in characters.
pub const MAX_URL_CHARS: usize = 2048;
/// The longest domain name a rule may name, in bytes.
pub const MAX_HOST_CHARS: usize = 253;
/// The longest single DNS label, in bytes.
pub const MAX_LABEL_CHARS: usize = 63;

/// Why an outbound URL was refused before a rule could match it, or why a
/// rule was refused while parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EgressError {
    /// A rule entry is empty, such as `""` or a blank item between commas.
    EmptyRule,
    /// A rule is not a plain domain with an optional `:port`: it carries a
    /// scheme, path, query, fragment, user info, whitespace, an illegal
    /// label character, an IP literal, a bad port or a misplaced `*`.
    BadRule,
    /// A rule would cover every host (`*`) or a whole top-level domain
    /// (`*.com`): a wildcard needs at least two labels under it.
    WildcardTooBroad,
    /// The URL is empty after trimming.
    EmptyUrl,
    /// The URL is longer than [`MAX_URL_CHARS`], has no `://` scheme, has
    /// a malformed host (empty labels, non-ASCII characters), or has a
    /// port that is not 1..=65535.
    BadUrl,
    /// The URL scheme is well-formed but is not `https` (including plain
    /// `http`, which is never upgraded).
    NotHttps,
    /// The URL authority carries `user:password@`.
    UserInfoNotAllowed,
    /// The URL or redirect target carries control characters, whitespace
    /// or a backslash.
    InvalidCharacter,
    /// A redirect `Location` is empty, or uses a relative form that cannot
    /// be resolved (`https:host` without `//`, `///host`).
    BadRedirect,
}

/// A parsed, normalized rule: a host pattern and the one port it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    kind: RuleKind,
    port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RuleKind {
    /// `example.com`: this host only.
    Exact(String),
    /// `*.example.com`: one or more subdomain labels under `example.com`,
    /// never the bare root `example.com`.
    Subdomain(String),
}

impl Rule {
    /// The rule in canonical text: lower case, no trailing dot, and no
    /// `:443` because that is the default port.
    fn text(&self) -> String {
        let host = match &self.kind {
            RuleKind::Exact(host) => host.clone(),
            RuleKind::Subdomain(base) => format!("*.{base}"),
        };
        if self.port == DEFAULT_HTTPS_PORT {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// Whether the rule's host pattern covers `host` (ignoring the port).
    fn host_matches(&self, host: &str) -> bool {
        match &self.kind {
            RuleKind::Exact(exact) => host == exact,
            RuleKind::Subdomain(base) => {
                let suffix = format!(".{base}");
                host.len() > suffix.len() && host.ends_with(&suffix)
            }
        }
    }
}

/// Why an `https` URL that parsed cleanly was not admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DenyReason {
    /// The policy has no rules at all: default deny.
    NoRules,
    /// No exact rule names the host and no wildcard rule covers it.
    HostNotListed,
    /// The host is listed, but only on other ports.
    PortNotAllowed { allowed_ports: Vec<u16> },
}

/// The outcome of checking one URL against the policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The URL is `https`, well-formed and matched `rule`.
    Allow {
        /// Normalized host: lower case, one trailing dot removed.
        host: String,
        /// Effective port; 443 when the URL names none.
        port: u16,
        /// Canonical text of the first rule that matched.
        rule: String,
    },
    /// The URL is `https` and well-formed, but the policy does not admit
    /// it; `reason` says why.
    Deny {
        host: String,
        port: u16,
        reason: DenyReason,
    },
}

/// An allowlist of outbound hosts and ports. The default is empty and
/// refuses everything.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EgressPolicy {
    rules: Vec<Rule>,
}

impl EgressPolicy {
    /// An empty policy: every URL is denied with [`DenyReason::NoRules`].
    pub fn new() -> EgressPolicy {
        EgressPolicy::default()
    }

    /// Parse rules from configuration text.
    ///
    /// One rule per line, or several per line separated by commas. A `#`
    /// starts a comment running to the end of its line; blank lines are
    /// skipped. Empty entries (a leading, trailing or doubled comma) are
    /// [`EgressError::EmptyRule`]. Text with no rules yields an empty,
    /// deny-all policy.
    pub fn parse(text: &str) -> Result<EgressPolicy, EgressError> {
        let mut rules = Vec::new();
        for line in text.lines() {
            let line = match line.split_once('#') {
                Some((before, _)) => before,
                None => line,
            };
            if line.trim().is_empty() {
                continue;
            }
            for item in line.split(',') {
                rules.push(parse_rule(item)?);
            }
        }
        Ok(EgressPolicy { rules })
    }

    /// Parse a list of rule entries, one rule per entry. An empty entry
    /// is [`EgressError::EmptyRule`]; an empty list is the deny-all policy.
    pub fn from_rules<I, S>(rules: I) -> Result<EgressPolicy, EgressError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut parsed = Vec::new();
        for raw in rules {
            parsed.push(parse_rule(raw.as_ref())?);
        }
        Ok(EgressPolicy { rules: parsed })
    }

    /// How many rules the policy holds.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Whether the policy holds no rules (and therefore denies all).
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The rules in canonical text, in declaration order.
    pub fn rule_texts(&self) -> Vec<String> {
        self.rules.iter().map(Rule::text).collect()
    }

    /// Decide whether `url` may leave the machine.
    ///
    /// Only an absolute `https://host[:port]...` URL is considered; the
    /// path, query and fragment do not take part in matching. A URL that
    /// is empty, malformed, not `https` or carries user info is an
    /// [`EgressError`]; a clean `https` URL that no rule admits is
    /// `Ok(Decision::Deny { .. })` with the reason.
    pub fn allows(&self, url: &str) -> Result<Decision, EgressError> {
        let parsed = parse_https_url(url)?;
        let host = parsed.host;
        let port = parsed.port;
        for rule in &self.rules {
            if rule.port == port && rule.host_matches(&host) {
                return Ok(Decision::Allow {
                    host,
                    port,
                    rule: rule.text(),
                });
            }
        }
        if self.rules.is_empty() {
            return Ok(Decision::Deny {
                host,
                port,
                reason: DenyReason::NoRules,
            });
        }
        let mut allowed_ports: Vec<u16> = self
            .rules
            .iter()
            .filter(|rule| rule.host_matches(&host))
            .map(|rule| rule.port)
            .collect();
        if allowed_ports.is_empty() {
            return Ok(Decision::Deny {
                host,
                port,
                reason: DenyReason::HostNotListed,
            });
        }
        allowed_ports.sort_unstable();
        allowed_ports.dedup();
        Ok(Decision::Deny {
            host,
            port,
            reason: DenyReason::PortNotAllowed { allowed_ports },
        })
    }

    /// Whether `url` is admitted, without exposing the matching rule.
    pub fn is_allowed(&self, url: &str) -> bool {
        matches!(self.allows(url), Ok(Decision::Allow { .. }))
    }

    /// Check one redirect hop: resolve `location` against `current` (the
    /// URL already admitted) and check the target against this policy.
    ///
    /// A relative `Location` stays on `current`'s authority; an absolute
    /// or protocol-relative one is parsed and rechecked, so a redirect to
    /// an unlisted host, another port, `http`, user info or malformed text
    /// is refused. Call this for every hop, never only the first URL.
    pub fn allows_redirect(&self, current: &str, location: &str) -> Result<Decision, EgressError> {
        let next = resolve_redirect(current, location)?;
        self.allows(&next)
    }
}

/// Resolve a redirect `Location` against `current` and return the next
/// absolute `https` URL without checking it against a policy.
///
/// Supported forms: absolute `https://...`, protocol-relative `//host/...`
/// (takes `https`), root-relative `/path`, query-only `?q`, fragment-only
/// `#f`, and a relative path joined to `current`'s directory. Any other
/// scheme (`http`, `ftp`, `javascript`, ...) is [`EgressError::NotHttps`].
/// `current` itself must be a usable `https` URL.
pub fn resolve_redirect(current: &str, location: &str) -> Result<String, EgressError> {
    let base = parse_https_url(current)?;
    let loc = location.trim();
    if loc.is_empty() {
        return Err(EgressError::BadRedirect);
    }
    if loc
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(EgressError::InvalidCharacter);
    }
    if let Some((scheme, _)) = loc.split_once("://") {
        return absolute_redirect_target(loc, scheme);
    }
    let first_delim = loc.find(|c| c == '/' || c == '?' || c == '#');
    let colon = loc.find(':').filter(|&colon| match first_delim {
        Some(delim) => colon < delim,
        None => true,
    });
    if let Some(colon) = colon {
        scheme_redirect_target(loc, colon)?;
    }

    let authority = authority_text(&base.host, base.port);
    let next = if let Some(rest) = loc.strip_prefix("//") {
        format!("https://{rest}")
    } else if loc.starts_with('#') {
        // Same place as `current`, without its old fragment.
        format!("https://{}{}", authority, base.tail)
    } else if loc.starts_with('?') {
        let path = base.tail.split('?').next().unwrap_or(base.tail);
        format!("https://{}{}{}", authority, path, loc)
    } else if loc.starts_with('/') {
        format!("https://{}{}", authority, loc)
    } else {
        let path = base.tail.split('?').next().unwrap_or(base.tail);
        let prefix = match path.rfind('/') {
            Some(index) => &path[..=index],
            None => "/",
        };
        format!("https://{}{}{}", authority, prefix, loc)
    };
    parse_https_url(&next)?;
    Ok(next)
}

/// An absolute `Location` with a scheme: only `https://...` is usable.
fn absolute_redirect_target(loc: &str, scheme: &str) -> Result<String, EgressError> {
    if !valid_scheme(scheme) {
        return Err(EgressError::BadRedirect);
    }
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(EgressError::NotHttps);
    }
    parse_https_url(loc)?;
    Ok(loc.to_string())
}

/// A `Location` whose first segment looks like `scheme:`. An invalid
/// scheme name is left to be treated as a relative path; a valid
/// non-`https` scheme is refused, and `https:` without `//` is malformed.
fn scheme_redirect_target(loc: &str, colon: usize) -> Result<(), EgressError> {
    let scheme = &loc[..colon];
    if !valid_scheme(scheme) {
        return Ok(());
    }
    if scheme.eq_ignore_ascii_case("https") {
        return Err(EgressError::BadRedirect);
    }
    Err(EgressError::NotHttps)
}

/// Parse one rule entry.
fn parse_rule(raw: &str) -> Result<Rule, EgressError> {
    let entry = raw.trim();
    if entry.is_empty() {
        return Err(EgressError::EmptyRule);
    }
    if entry
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(EgressError::BadRule);
    }
    if entry.contains("://")
        || entry.contains('/')
        || entry.contains('?')
        || entry.contains('#')
        || entry.contains('@')
        || entry.starts_with('[')
    {
        return Err(EgressError::BadRule);
    }
    let (host_raw, port) = match entry.matches(':').count() {
        0 => (entry, DEFAULT_HTTPS_PORT),
        1 => {
            let (host, port_text) = entry.split_once(':').expect("one colon");
            (host, parse_rule_port(port_text)?)
        }
        _ => return Err(EgressError::BadRule),
    };
    if host_raw == "*" {
        return Err(EgressError::WildcardTooBroad);
    }
    let kind = match host_raw.strip_prefix("*.") {
        Some(base_raw) => {
            if base_raw.is_empty() || base_raw.contains('*') {
                return Err(EgressError::BadRule);
            }
            let base = normalize_rule_domain(base_raw)?;
            if !base.contains('.') {
                return Err(EgressError::WildcardTooBroad);
            }
            RuleKind::Subdomain(base)
        }
        None => {
            if host_raw.contains('*') {
                return Err(EgressError::BadRule);
            }
            RuleKind::Exact(normalize_rule_domain(host_raw)?)
        }
    };
    Ok(Rule { kind, port })
}

/// Parse a rule's port: digits only, 0 is not a port, 1..=65535.
fn parse_rule_port(text: &str) -> Result<u16, EgressError> {
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return Err(EgressError::BadRule);
    }
    match text.parse::<u16>() {
        Ok(port) if port != 0 => Ok(port),
        _ => Err(EgressError::BadRule),
    }
}

/// Normalize a rule's domain: lower case, one trailing dot removed, ASCII
/// labels only, no numeric (IP-like) host and no wildcard characters.
fn normalize_rule_domain(raw: &str) -> Result<String, EgressError> {
    let host = raw.strip_suffix('.').unwrap_or(raw).to_ascii_lowercase();
    if host.is_empty() || host.len() > MAX_HOST_CHARS {
        return Err(EgressError::BadRule);
    }
    let labels: Vec<&str> = host.split('.').collect();
    for label in &labels {
        if label.is_empty() || label.len() > MAX_LABEL_CHARS {
            return Err(EgressError::BadRule);
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(EgressError::BadRule);
        }
        if !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(EgressError::BadRule);
        }
    }
    let last = labels.last().copied().unwrap_or("");
    if !last.is_empty() && last.chars().all(|c| c.is_ascii_digit()) {
        // Numeric hosts are IPv4 addresses or shorthand forms, not names.
        return Err(EgressError::BadRule);
    }
    Ok(host)
}

/// A parsed `https` URL: normalized host, effective port and the path and
/// query tail (without the fragment).
struct ParsedUrl<'a> {
    host: String,
    port: u16,
    tail: &'a str,
}

/// Parse an absolute `https` URL, refusing every other scheme.
fn parse_https_url(url: &str) -> Result<ParsedUrl<'_>, EgressError> {
    let text = url.trim();
    if text.is_empty() {
        return Err(EgressError::EmptyUrl);
    }
    if text.chars().count() > MAX_URL_CHARS {
        return Err(EgressError::BadUrl);
    }
    if text
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(EgressError::InvalidCharacter);
    }
    let Some((scheme, rest)) = text.split_once("://") else {
        return Err(EgressError::BadUrl);
    };
    if !valid_scheme(scheme) {
        return Err(EgressError::BadUrl);
    }
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(EgressError::NotHttps);
    }
    let rest = rest.split('#').next().unwrap_or(rest);
    let authority_end = rest.find(|c| c == '/' || c == '?').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];
    if authority.is_empty() {
        return Err(EgressError::BadUrl);
    }
    if authority.contains('@') {
        return Err(EgressError::UserInfoNotAllowed);
    }
    let (host, port) = parse_authority(authority)?;
    Ok(ParsedUrl { host, port, tail })
}

/// A scheme is `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`.
fn valid_scheme(text: &str) -> bool {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Parse `host[:port]` or `[ipv6][:port]` and normalize the host.
fn parse_authority(authority: &str) -> Result<(String, u16), EgressError> {
    if let Some(after) = authority.strip_prefix('[') {
        let Some(close) = after.find(']') else {
            return Err(EgressError::BadUrl);
        };
        let inside = &after[..close];
        let rest = &after[close + 1..];
        if inside.is_empty()
            || !inside
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
        {
            return Err(EgressError::BadUrl);
        }
        let port_text = if rest.is_empty() {
            None
        } else if let Some(port) = rest.strip_prefix(':') {
            Some(port)
        } else {
            return Err(EgressError::BadUrl);
        };
        let port = parse_url_port(port_text)?;
        return Ok((format!("[{}]", inside.to_ascii_lowercase()), port));
    }
    let (host_raw, port_text) = match authority.matches(':').count() {
        0 => (authority, None),
        1 => {
            let (host, port) = authority.split_once(':').expect("one colon");
            (host, Some(port))
        }
        _ => return Err(EgressError::BadUrl),
    };
    let port = parse_url_port(port_text)?;
    let host = normalize_url_host(host_raw)?;
    Ok((host, port))
}

/// Parse a URL's port; an absent port is [`DEFAULT_HTTPS_PORT`].
fn parse_url_port(port_text: Option<&str>) -> Result<u16, EgressError> {
    match port_text {
        None => Ok(DEFAULT_HTTPS_PORT),
        Some(text) => {
            if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
                return Err(EgressError::BadUrl);
            }
            match text.parse::<u16>() {
                Ok(port) if port != 0 => Ok(port),
                _ => Err(EgressError::BadUrl),
            }
        }
    }
}

/// Normalize a URL host: lower case, one trailing dot removed, ASCII
/// labels only.
fn normalize_url_host(raw: &str) -> Result<String, EgressError> {
    let host = raw.strip_suffix('.').unwrap_or(raw).to_ascii_lowercase();
    if host.is_empty() || host.len() > MAX_HOST_CHARS {
        return Err(EgressError::BadUrl);
    }
    for label in host.split('.') {
        if label.is_empty() || label.len() > MAX_LABEL_CHARS {
            return Err(EgressError::BadUrl);
        }
        if !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(EgressError::BadUrl);
        }
    }
    Ok(host)
}

/// `host[:port]` for rebuilding a URL; the default port is left out.
fn authority_text(host: &str, port: u16) -> String {
    if port == DEFAULT_HTTPS_PORT {
        host.to_string()
    } else {
        format!("{host}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowlist(rules: &[&str]) -> EgressPolicy {
        EgressPolicy::from_rules(rules.iter().copied()).expect("valid rules")
    }

    fn allow(policy: &EgressPolicy, url: &str) -> (String, u16, String) {
        match policy.allows(url) {
            Ok(Decision::Allow { host, port, rule }) => (host, port, rule),
            other => panic!("{url} should be allowed, got {other:?}"),
        }
    }

    fn deny(policy: &EgressPolicy, url: &str) -> DenyReason {
        match policy.allows(url) {
            Ok(Decision::Deny { reason, .. }) => reason,
            other => panic!("{url} should be denied by policy, got {other:?}"),
        }
    }

    /// An empty policy is the default and denies every URL, with
    /// `NoRules` as the reason; malformed and non-https URLs still fail
    /// as errors.
    #[test]
    fn the_default_policy_denies_everything() {
        let policy = EgressPolicy::default();
        assert!(policy.is_empty());
        assert_eq!(policy, EgressPolicy::new());
        assert_eq!(
            policy.allows("https://api.example.com/"),
            Ok(Decision::Deny {
                host: "api.example.com".to_string(),
                port: 443,
                reason: DenyReason::NoRules,
            })
        );
        assert_eq!(
            policy.allows("https://api.example.com:8443/"),
            Ok(Decision::Deny {
                host: "api.example.com".to_string(),
                port: 8443,
                reason: DenyReason::NoRules,
            })
        );
        assert!(!policy.is_allowed("https://api.example.com/"));
        assert_eq!(
            policy.allows("http://api.example.com/"),
            Err(EgressError::NotHttps)
        );
    }

    /// Exact rules admit the listed host on port 443 only; a parent,
    /// child, look-alike or other host is refused.
    #[test]
    fn exact_rules_match_the_listed_host_only() {
        let policy = allowlist(&["api.example.com", "example.org"]);
        assert_eq!(
            allow(&policy, "https://api.example.com/v1/chat?x=1#frag"),
            (
                "api.example.com".to_string(),
                443,
                "api.example.com".to_string()
            )
        );
        assert!(policy.is_allowed("https://example.org/"));

        for url in [
            "https://evil-example.com/",
            "https://example.com/",
            "https://a.api.example.com/",
            "https://api.example.com.evil.net/",
            "https://api.example.co/",
            "https://example.org.evil.net/",
        ] {
            assert_eq!(deny(&policy, url), DenyReason::HostNotListed, "{url}");
            assert!(!policy.is_allowed(url), "{url}");
        }
    }

    /// `*.example.com` matches subdomains at any depth but never the bare
    /// root, a look-alike without the dot, or a suffix host.
    #[test]
    fn wildcard_matches_subdomains_at_any_depth_but_not_the_bare_root() {
        let policy = allowlist(&["*.example.com"]);
        for url in [
            "https://a.example.com/",
            "https://api.example.com/v1",
            "https://a.b.example.com/deep/path?q=1#frag",
        ] {
            let (_, _, rule) = allow(&policy, url);
            assert_eq!(rule, "*.example.com", "{url}");
        }
        for url in [
            "https://example.com/",
            "https://example.com./",
            "https://example.com:443/",
            "https://evil-example.com/",
            "https://notexample.com/",
            "https://aexample.com/",
            "https://example.com.evil.net/",
            "https://sub.example.com.evil.net/",
        ] {
            assert_eq!(deny(&policy, url), DenyReason::HostNotListed, "{url}");
        }
    }

    /// An exact rule and a wildcard covering the same name stay
    /// independent: the exact rule admits only the root, the wildcard
    /// admits only subdomains.
    #[test]
    fn an_exact_rule_and_a_wildcard_rule_are_independent() {
        let policy = allowlist(&["example.com", "*.cdn.example.com"]);
        assert_eq!(allow(&policy, "https://example.com/").2, "example.com");
        assert_eq!(
            deny(&policy, "https://a.example.com/"),
            DenyReason::HostNotListed
        );
        assert_eq!(
            deny(&policy, "https://cdn.example.com/"),
            DenyReason::HostNotListed
        );
        assert_eq!(
            allow(&policy, "https://img.cdn.example.com/").2,
            "*.cdn.example.com"
        );
        assert_eq!(
            deny(&policy, "https://evil-example.com/"),
            DenyReason::HostNotListed
        );
        assert_eq!(
            deny(&policy, "https://example.com.evil.net/"),
            DenyReason::HostNotListed
        );
    }

    /// A rule without a port covers 443 only; a rule with a port covers
    /// that port only. A host listed on other ports is denied with
    /// `PortNotAllowed` and the listed ports.
    #[test]
    fn a_rule_without_a_port_covers_https_443_only() {
        let policy = allowlist(&[
            "api.example.com",
            "*.cdn.example.com:8443",
            "alt.example.com:443",
        ]);
        assert_eq!(allow(&policy, "https://api.example.com/").1, 443);
        assert_eq!(allow(&policy, "https://api.example.com:443/").1, 443);
        assert_eq!(
            deny(&policy, "https://api.example.com:8443/"),
            DenyReason::PortNotAllowed {
                allowed_ports: vec![443]
            }
        );
        assert_eq!(allow(&policy, "https://img.cdn.example.com:8443/x").1, 8443);
        assert_eq!(
            deny(&policy, "https://img.cdn.example.com/"),
            DenyReason::PortNotAllowed {
                allowed_ports: vec![8443]
            }
        );
        assert_eq!(
            deny(&policy, "https://img.cdn.example.com:9443/"),
            DenyReason::PortNotAllowed {
                allowed_ports: vec![8443]
            }
        );
        assert_eq!(
            policy.rule_texts(),
            vec![
                "api.example.com".to_string(),
                "*.cdn.example.com:8443".to_string(),
                "alt.example.com".to_string(),
            ],
            "an explicit :443 is canonicalized to the default port"
        );
        assert_eq!(allow(&policy, "https://alt.example.com/").1, 443);
    }

    /// One host may be listed on several ports; a refusal lists every
    /// allowed port in ascending order.
    #[test]
    fn one_host_may_be_listed_on_several_ports() {
        let policy = allowlist(&["api.example.com", "api.example.com:8443"]);
        assert_eq!(allow(&policy, "https://api.example.com/").1, 443);
        assert_eq!(allow(&policy, "https://api.example.com:8443/").1, 8443);
        assert_eq!(
            deny(&policy, "https://api.example.com:9443/"),
            DenyReason::PortNotAllowed {
                allowed_ports: vec![443, 8443]
            }
        );
    }

    /// Rules and URLs are normalized for case and one trailing dot; a
    /// second trailing dot is malformed.
    #[test]
    fn hosts_and_rules_are_normalized_for_case_and_a_trailing_dot() {
        let policy = allowlist(&["API.Example.COM.", "*.CDN.Example.com:8443"]);
        assert_eq!(
            policy.rule_texts(),
            vec!["api.example.com", "*.cdn.example.com:8443"]
        );
        assert_eq!(
            allow(&policy, "HTTPS://Api.Example.Com./v1"),
            (
                "api.example.com".to_string(),
                443,
                "api.example.com".to_string()
            )
        );
        assert_eq!(
            allow(&policy, "https://a.b.cdn.example.com:8443/x"),
            (
                "a.b.cdn.example.com".to_string(),
                8443,
                "*.cdn.example.com:8443".to_string()
            )
        );
        assert_eq!(
            policy.allows("https://api.example.com../"),
            Err(EgressError::BadUrl)
        );
    }

    /// Only `https` is considered; `http` and every other scheme are
    /// refused and never upgraded.
    #[test]
    fn only_https_urls_are_considered_and_plain_http_is_refused() {
        let policy = allowlist(&["api.example.com", "*.example.com"]);
        for url in [
            "http://api.example.com/v1",
            "HTTP://api.example.com",
            "ftp://api.example.com/",
            "ws://api.example.com/",
            "wss://api.example.com/",
        ] {
            assert_eq!(policy.allows(url), Err(EgressError::NotHttps), "{url}");
        }
    }

    /// Empty, scheme-less and broken hosts or ports are malformed URLs,
    /// not policy denials.
    #[test]
    fn malformed_urls_are_refused_as_errors() {
        let policy = allowlist(&["api.example.com"]);
        assert_eq!(policy.allows(""), Err(EgressError::EmptyUrl));
        assert_eq!(policy.allows("   "), Err(EgressError::EmptyUrl));
        for url in [
            "api.example.com/v1",
            "https//api.example.com",
            "1https://api.example.com/",
            "://api.example.com/",
            "https://",
            "https:///path",
            "https://api.example.com:/",
            "https://api.example.com:0/",
            "https://api.example.com:65536/",
            "https://api.example.com:abc/",
            "https://api.example.com:8443:9443/",
            "https://api.example.com../",
            "https://api..example.com/",
            "https://.api.example.com/",
            "https://[::1/",
            "https://api.exämple.com/",
        ] {
            assert_eq!(policy.allows(url), Err(EgressError::BadUrl), "{url}");
        }
        let long = format!("https://api.example.com/{}", "a".repeat(MAX_URL_CHARS));
        assert_eq!(policy.allows(&long), Err(EgressError::BadUrl));
    }

    /// User info, whitespace, control characters and backslashes are
    /// refused; outer whitespace is trimmed and a fragment never changes
    /// the host that is matched.
    #[test]
    fn user_info_whitespace_controls_and_backslashes_are_refused() {
        let policy = allowlist(&["api.example.com"]);
        for url in [
            "https://user:pass@api.example.com/",
            "https://user@api.example.com/",
            "https://api.example.com@evil.net/",
            "https://api.example.com:443@evil.net/",
        ] {
            assert_eq!(
                policy.allows(url),
                Err(EgressError::UserInfoNotAllowed),
                "{url}"
            );
        }
        for url in [
            "https://api.example.com\\@evil.net/",
            "https://api.example.com\\evil.net/",
            "https://api.example.com/a b",
            "https://api.example.com/a\nb",
            "https://api.example.com/a\tb",
            "https://api.example.com/a\rb",
        ] {
            assert_eq!(
                policy.allows(url),
                Err(EgressError::InvalidCharacter),
                "{url}"
            );
        }
        assert!(policy.is_allowed("  https://api.example.com/v1  "));
        assert_eq!(
            deny(&policy, "https://evil.net/#@api.example.com"),
            DenyReason::HostNotListed
        );
        assert_eq!(
            deny(&policy, "https://evil.net/?next=https://api.example.com/"),
            DenyReason::HostNotListed
        );
    }

    /// Bracketed IPv6 and raw IP hosts parse as URLs but no domain rule
    /// can match them.
    #[test]
    fn ip_hosts_are_never_covered_by_domain_rules() {
        let policy = allowlist(&["example.com", "*.example.com"]);
        assert_eq!(
            deny(&policy, "https://93.184.216.34/"),
            DenyReason::HostNotListed
        );
        assert_eq!(
            deny(&policy, "https://127.0.0.1/"),
            DenyReason::HostNotListed
        );
        assert_eq!(
            deny(&policy, "https://[2001:DB8::1]:443/"),
            DenyReason::HostNotListed
        );
        assert_eq!(deny(&policy, "https://[::1]/"), DenyReason::HostNotListed);
        // Rules may not name an IP literal or numeric host at all.
        for bad in ["127.0.0.1", "93.184.216.34", "127.1", "12345", "[::1]"] {
            assert_eq!(
                EgressPolicy::from_rules([bad]),
                Err(EgressError::BadRule),
                "{bad}"
            );
        }
    }

    /// Empty entries are refused; a bare `*` and a wildcard over a single
    /// label are refused as too broad; malformed rule text is refused.
    #[test]
    fn rule_parsing_refuses_empty_broad_and_invalid_entries() {
        let empty = EgressPolicy::from_rules(Vec::<&str>::new()).expect("no rules");
        assert!(empty.is_empty());
        assert_eq!(EgressPolicy::from_rules([""]), Err(EgressError::EmptyRule));
        assert_eq!(
            EgressPolicy::from_rules(["api.example.com", "   "]),
            Err(EgressError::EmptyRule)
        );
        assert_eq!(
            EgressPolicy::from_rules(["api.example.com", ""]),
            Err(EgressError::EmptyRule)
        );

        for too_broad in ["*", "*:443", "*.com", "*.com:443", "*.local", "*.org."] {
            assert_eq!(
                EgressPolicy::from_rules([too_broad]),
                Err(EgressError::WildcardTooBroad),
                "{too_broad}"
            );
        }

        for bad in [
            "*.",
            "*.*.example.com",
            "a.*.example.com",
            "*.example..com",
            "*.example.com:",
            "https://api.example.com",
            "api.example.com/v1",
            "api.example.com?x=1",
            "api.example.com#frag",
            "user@api.example.com",
            "api example.com",
            "api..example.com",
            ".example.com",
            "api.example.com..",
            "-api.example.com",
            "api-.example.com",
            "api_example.com",
            "api.example.com:",
            "api.example.com:0",
            "api.example.com:65536",
            "api.example.com:abc",
            "api.example.com:8443:9443",
            "api.example.com,other.example.com",
        ] {
            assert_eq!(
                EgressPolicy::from_rules([bad]),
                Err(EgressError::BadRule),
                "{bad}"
            );
        }
    }

    /// A single-label name is accepted only as an exact rule (for
    /// example a local test host) and never as a wildcard base.
    #[test]
    fn a_single_label_name_is_only_an_exact_rule() {
        let policy = allowlist(&["localhost"]);
        assert_eq!(
            allow(&policy, "https://LOCALHOST/"),
            ("localhost".to_string(), 443, "localhost".to_string())
        );
        assert_eq!(
            deny(&policy, "https://sub.localhost/"),
            DenyReason::HostNotListed
        );
        assert_eq!(
            EgressPolicy::from_rules(["*.localhost"]),
            Err(EgressError::WildcardTooBroad)
        );
    }

    /// Configuration text accepts lines, commas, blank lines and
    /// comments; empty entries between commas are refused.
    #[test]
    fn config_text_accepts_lines_commas_and_comments() {
        let policy = EgressPolicy::parse(
            "\
# outbound allowlist
api.example.com
  *.cdn.example.com:8443  # image CDN

alt.example.com, extra.example.com:443
",
        )
        .expect("valid config text");
        assert_eq!(
            policy.rule_texts(),
            vec![
                "api.example.com".to_string(),
                "*.cdn.example.com:8443".to_string(),
                "alt.example.com".to_string(),
                "extra.example.com".to_string(),
            ]
        );
        let blank = EgressPolicy::parse("# only comments\n\n   \n").expect("no rules");
        assert!(blank.is_empty());

        assert_eq!(
            EgressPolicy::parse("api.example.com,,alt.example.com"),
            Err(EgressError::EmptyRule)
        );
        assert_eq!(
            EgressPolicy::parse("api.example.com, # trailing comma"),
            Err(EgressError::EmptyRule)
        );
        assert_eq!(
            EgressPolicy::parse("api.example.com\nbad host"),
            Err(EgressError::BadRule)
        );
        assert_eq!(
            EgressPolicy::parse("api.example.com\r\n*.cdn.example.com\r\n")
                .expect("CRLF text")
                .rule_texts(),
            vec!["api.example.com", "*.cdn.example.com"]
        );
    }

    /// Redirect targets are resolved and rechecked: same-host relative
    /// forms stay allowed, while another host, wildcard root, other port,
    /// downgrade or user info is refused.
    #[test]
    fn redirects_are_resolved_and_rechecked_against_the_policy() {
        let policy = allowlist(&["api.example.com", "*.cdn.example.com", "example.com"]);

        for (base, location) in [
            ("https://api.example.com/v1/chat", "/v2/chat"),
            ("https://api.example.com/v1/chat", "other"),
            ("https://api.example.com/v1/chat", "?page=2"),
            ("https://api.example.com/v1/chat", "#top"),
            ("https://api.example.com/v1/chat", "//api.example.com/v2"),
            (
                "https://api.example.com/v1/chat",
                "https://api.example.com/v3",
            ),
            (
                "https://api.example.com/v1/chat",
                "HTTPS://API.example.com/v3",
            ),
            (
                "https://api.example.com/v1/chat",
                "//img.cdn.example.com/a.png",
            ),
        ] {
            match policy.allows_redirect(base, location) {
                Ok(Decision::Allow { rule, .. }) => {
                    assert!(
                        rule == "api.example.com" || rule == "*.cdn.example.com",
                        "{location}: unexpected rule {rule}"
                    );
                }
                other => panic!("{location} should be allowed, got {other:?}"),
            }
        }

        for (base, location) in [
            ("https://api.example.com/v1/chat", "https://evil.net/steal"),
            ("https://api.example.com/v1/chat", "//evil.net/steal"),
            (
                "https://api.example.com/v1/chat",
                "https://evil-example.com/",
            ),
            (
                "https://api.example.com/v1/chat",
                "https://api.example.com.evil.net/",
            ),
            ("https://img.cdn.example.com/a", "https://cdn.example.com/b"),
            ("https://img.cdn.example.com/a", "https://sub.example.com/b"),
        ] {
            match policy.allows_redirect(base, location) {
                Ok(Decision::Deny {
                    reason: DenyReason::HostNotListed,
                    ..
                }) => {}
                other => panic!("{location} should be HostNotListed, got {other:?}"),
            }
        }

        assert!(matches!(
            policy.allows_redirect(
                "https://api.example.com/v1",
                "https://api.example.com:8443/v1"
            ),
            Ok(Decision::Deny {
                reason: DenyReason::PortNotAllowed { .. },
                ..
            })
        ));

        for location in [
            "http://api.example.com/v2",
            "http:api.example.com/v2",
            "ftp://api.example.com/v2",
            "javascript:alert(1)",
            "data:text/html,x",
        ] {
            assert_eq!(
                policy.allows_redirect("https://api.example.com/v1", location),
                Err(EgressError::NotHttps),
                "{location}"
            );
        }
        for location in [
            "https://user@api.example.com/v2",
            "//user@api.example.com/v2",
        ] {
            assert_eq!(
                policy.allows_redirect("https://api.example.com/v1", location),
                Err(EgressError::UserInfoNotAllowed),
                "{location}"
            );
        }
        for location in [
            "https://api.example.com\\@evil.net/",
            "https://api.example.com/a b",
            "//evil.net/a\nb",
        ] {
            assert_eq!(
                policy.allows_redirect("https://api.example.com/v1", location),
                Err(EgressError::InvalidCharacter),
                "{location}"
            );
        }
        for location in ["", "   ", "https:api.example.com/v2"] {
            assert_eq!(
                policy.allows_redirect("https://api.example.com/v1", location),
                Err(EgressError::BadRedirect),
                "{location:?}"
            );
        }
        assert_eq!(
            policy.allows_redirect("https://api.example.com/v1", "///evil.net/"),
            Err(EgressError::BadUrl)
        );
        assert_eq!(
            policy.allows_redirect("https://api.example.com/v1", "//"),
            Err(EgressError::BadUrl)
        );
    }

    /// Redirect resolution keeps the base authority and follows the
    /// usual relative-reference rules.
    #[test]
    fn resolve_redirect_keeps_the_base_authority_and_path_rules() {
        assert_eq!(
            resolve_redirect("https://api.example.com:8443/v1/chat?x=1#frag", "next"),
            Ok("https://api.example.com:8443/v1/next".to_string())
        );
        assert_eq!(
            resolve_redirect("https://api.example.com/v1/chat", "/abs"),
            Ok("https://api.example.com/abs".to_string())
        );
        assert_eq!(
            resolve_redirect("https://api.example.com/v1/chat", "//other.example.com/x"),
            Ok("https://other.example.com/x".to_string())
        );
        assert_eq!(
            resolve_redirect("https://api.example.com/v1/chat?x=1", "?y=2"),
            Ok("https://api.example.com/v1/chat?y=2".to_string())
        );
        assert_eq!(
            resolve_redirect("https://api.example.com/v1/chat?x=1#frag", "#top"),
            Ok("https://api.example.com/v1/chat?x=1".to_string())
        );
        assert_eq!(
            resolve_redirect("https://api.example.com", "next"),
            Ok("https://api.example.com/next".to_string())
        );
        assert_eq!(
            resolve_redirect("https://api.example.com/dir/", "next"),
            Ok("https://api.example.com/dir/next".to_string())
        );
        assert_eq!(
            resolve_redirect("http://api.example.com/v1", "/x"),
            Err(EgressError::NotHttps)
        );
        assert_eq!(
            resolve_redirect("api.example.com/v1", "/x"),
            Err(EgressError::BadUrl)
        );
        assert_eq!(
            resolve_redirect("https://api.example.com/v1", "http://evil.net/x"),
            Err(EgressError::NotHttps)
        );
    }

    /// `from_rules` takes owned strings as well as borrowed ones, and
    /// duplicate rules stay harmless.
    #[test]
    fn owned_rule_lists_and_duplicates_are_accepted() {
        let policy = EgressPolicy::from_rules(vec![
            "api.example.com".to_string(),
            "API.example.com.".to_string(),
        ])
        .expect("valid owned rules");
        assert_eq!(policy.len(), 2);
        assert_eq!(
            allow(&policy, "https://api.example.com/"),
            (
                "api.example.com".to_string(),
                443,
                "api.example.com".to_string()
            )
        );
    }
}
