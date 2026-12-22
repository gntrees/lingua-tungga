//! Version and requirement parsing on top of the `semver` crate.
//!
//! Requirements keep the historical exact-tag and commit forms while adding
//! the standard comparator operators, comma-separated AND, `!=`, and standard
//! pre-release opt-in matching.

use std::fmt;

/// A parsed version (tags may carry a leading `v`; partial versions are
/// zero-padded for exact comparisons).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub semver::Version);

impl Version {
    pub fn parse_tag(tag: &str) -> Option<Self> {
        parse_version_tag(tag).map(|(version, _)| version)
    }

    pub fn as_semver(&self) -> &semver::Version {
        &self.0
    }

    /// A copy with the pre-release identifiers removed.
    pub fn release_only(&self) -> Self {
        let mut version = self.0.clone();
        version.pre = semver::Prerelease::EMPTY;
        Self(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn strip_v_prefix(value: &str) -> &str {
    // Historical requirements and tags accepted one or more leading `v`s.
    value.trim().trim_start_matches('v')
}

/// Parse a full or partial numeric version. Missing minor/patch components
/// are filled with zero; pre-release/build metadata is accepted on full
/// semver versions.
fn parse_version_tag(tag: &str) -> Option<(Version, u8)> {
    let value = strip_v_prefix(tag);
    if value.is_empty() {
        return None;
    }
    if let Ok(version) = semver::Version::parse(value) {
        let precision = if value.split('.').count() >= 3 { 3 } else { 2 };
        return Some((Version(version), precision));
    }
    // semver requires all three numeric components; accept legacy short forms
    // such as `1` and `1.2` only when they are purely numeric.
    if value.contains('-') || value.contains('+') {
        return None;
    }
    let parts: Vec<&str> = value.split('.').collect();
    let precision = match parts.len() {
        1 => 1,
        2 => 2,
        3 => 3,
        _ => return None,
    };
    if parts
        .iter()
        .any(|part| part.is_empty() || !part.chars().all(|ch| ch.is_ascii_digit()))
    {
        return None;
    }
    let major: u64 = parts[0].parse().ok()?;
    let minor: u64 = parts.get(1).and_then(|part| part.parse().ok()).unwrap_or(0);
    let patch: u64 = parts.get(2).and_then(|part| part.parse().ok()).unwrap_or(0);
    let version = semver::Version::new(major, minor, patch);
    Some((Version(version), precision))
}

fn parse_operand_version(value: &str) -> Result<semver::Version, String> {
    parse_version_tag(value)
        .map(|(version, _)| version.0)
        .ok_or_else(|| format!("invalid version `{}` in version requirement", value.trim()))
}

/// A dependency version requirement.
#[derive(Debug, Clone)]
pub enum VersionReq {
    /// `*`: any release version (pre-releases require explicit opt-in).
    Any,
    /// A bare non-semver token used verbatim as a git tag.
    ExactTag(String),
    Semver {
        /// Caret, tilde, and comparison operators parsed by the `semver`
        /// crate. `None` when the requirement only has `=`/`!=` clauses.
        req: Option<semver::VersionReq>,
        exact: Vec<semver::Version>,
        not_equal: Vec<semver::Version>,
    },
}

impl VersionReq {
    pub fn parse(value: &str) -> Result<Self, String> {
        let original = value.trim();
        if original.is_empty() {
            return Err("version requirement is empty".to_string());
        }
        if original == "*" {
            return Ok(Self::Any);
        }
        let parts: Vec<&str> = original.split(',').map(str::trim).collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err(format!("invalid version requirement `{original}`"));
        }
        let mut pieces: Vec<String> = Vec::new();
        let mut exact: Vec<semver::Version> = Vec::new();
        let mut not_equal: Vec<semver::Version> = Vec::new();
        let mut exact_tag: Option<String> = None;
        for part in &parts {
            if *part == "*" {
                continue;
            }
            if let Some(rest) = part.strip_prefix("!=") {
                not_equal.push(parse_operand_version(rest)?);
                continue;
            }
            if let Some((op, rest)) = split_operator(part) {
                match op {
                    "=" => {
                        let version = parse_operand_version(rest)?;
                        pieces.push(format!("={version}"));
                        exact.push(version);
                    }
                    "^" | "~" | ">=" | "<=" | ">" | "<" => {
                        let operand = strip_v_prefix(rest);
                        if operand.is_empty()
                            || operand.starts_with(|ch: char| {
                                matches!(ch, '>' | '<' | '=' | '!' | '^' | '~' | ',' | ' ' | '\t')
                            })
                        {
                            return Err(format!("invalid version requirement `{original}`"));
                        }
                        pieces.push(format!("{op}{operand}"));
                    }
                    _ => unreachable!(),
                }
                continue;
            }
            if let Some((version, _)) = parse_version_tag(part) {
                // Preserve the historical meaning of a bare version: an exact
                // version, not a caret range. Keep the comparator in the
                // semver requirement so pre-release opt-in and ordering
                // against other comparators use the same rules.
                pieces.push(format!("={}", version.0));
                exact.push(version.0);
                continue;
            }
            if parts.len() > 1 {
                return Err(format!("invalid version requirement `{original}`"));
            }
            if part
                .chars()
                .any(|ch| matches!(ch, '>' | '<' | '=' | '!' | '^' | '~' | ',' | ' ' | '\t'))
            {
                return Err(format!("invalid version requirement `{original}`"));
            }
            exact_tag = Some((*part).to_string());
        }
        if let Some(tag) = exact_tag {
            return Ok(Self::ExactTag(tag));
        }
        let req = if pieces.is_empty() {
            None
        } else {
            Some(
                semver::VersionReq::parse(&pieces.join(", "))
                    .map_err(|_| format!("invalid version requirement `{original}`"))?,
            )
        };
        if req.is_none() && exact.is_empty() && not_equal.is_empty() {
            return Ok(Self::Any);
        }
        Ok(Self::Semver {
            req,
            exact,
            not_equal,
        })
    }

    pub fn matches(&self, version: &Version) -> bool {
        match self {
            Self::Any => version.0.pre.is_empty(),
            Self::ExactTag(_) => false,
            Self::Semver {
                req,
                exact,
                not_equal,
            } => {
                if let Some(req) = req {
                    if !req.matches(&version.0) {
                        return false;
                    }
                }
                if !exact.iter().all(|expected| expected == &version.0) {
                    return false;
                }
                if not_equal.iter().any(|excluded| excluded == &version.0) {
                    return false;
                }
                // `semver::VersionReq::matches` already enforces pre-release
                // opt-in for its comparators. For custom exact/not-equal-only
                // ranges, require an explicit pre-release comparator with the
                // same major.minor.patch.
                if !version.0.pre.is_empty() && req.is_none() {
                    let has_opt_in = exact.iter().chain(not_equal.iter()).any(|comparator| {
                        !comparator.pre.is_empty()
                            && comparator.major == version.0.major
                            && comparator.minor == version.0.minor
                            && comparator.patch == version.0.patch
                    });
                    if !has_opt_in {
                        return false;
                    }
                }
                true
            }
        }
    }

    /// Whether this requirement is an exact pin to `version` (used for the
    /// already-locked yanked exception).
    pub fn is_exact_pin(&self, version: &Version) -> bool {
        match self {
            Self::Semver {
                req,
                exact,
                not_equal,
            } => {
                if !not_equal.is_empty() || exact.is_empty() {
                    return false;
                }
                if let Some(req) = req {
                    if !req
                        .comparators
                        .iter()
                        .all(|comparator| comparator.op == semver::Op::Exact)
                    {
                        return false;
                    }
                }
                exact.iter().any(|expected| expected == &version.0)
            }
            _ => false,
        }
    }

    /// Whether the version would match if pre-release opt-in were ignored.
    /// Used only to explain conflicts.
    pub fn matches_ignoring_prerelease(&self, version: &Version) -> bool {
        match self {
            Self::Any => true,
            Self::ExactTag(_) => false,
            Self::Semver { req, exact, .. } => {
                if self.matches(version) {
                    return true;
                }
                let release = version.release_only();
                if let Some(req) = req {
                    if !req.matches(&release.0) {
                        return false;
                    }
                }
                exact.iter().all(|expected| expected == &release.0)
            }
        }
    }
}

fn split_operator(value: &str) -> Option<(&'static str, &str)> {
    for (op, prefix) in [
        (">=", ">="),
        ("<=", "<="),
        ("!=", "!="),
        ("^", "^"),
        ("~", "~"),
        ("=", "="),
        (">", ">"),
        ("<", "<"),
    ] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return Some((op, rest));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(requirement: &str, version: &str) -> bool {
        let requirement = VersionReq::parse(requirement).unwrap();
        let version = Version::parse_tag(version).unwrap();
        requirement.matches(&version)
    }

    #[test]
    fn caret_and_tilde_respect_written_precision() {
        assert!(matches("^0.0.3", "0.0.3"));
        assert!(!matches("^0.0.3", "0.0.9"));
        assert!(!matches("^0.0.3", "0.0.4"));
        assert!(matches("^0.2.3", "0.2.9"));
        assert!(!matches("^0.2.3", "0.3.0"));
        assert!(matches("^0", "0.9.0"));
        assert!(matches("~0", "0.9.0"));
        assert!(!matches("^1", "2.0.0"));
        assert!(matches("~1", "1.9.0"));
        assert!(!matches("~1.2", "1.3.0"));
        assert!(matches("=1.2.3", "1.2.3"));
        assert!(!matches("=1.2.3", "1.2.4"));
        assert!(matches("1.2.3", "1.2.3"));
        assert!(!matches("1.2.3", "1.2.4"));
        assert!(matches("*", "9.8.7"));
    }

    #[test]
    fn comparison_ranges_and_not_equal() {
        assert!(matches(">=1.0.0, <2.0.0", "1.4.2"));
        assert!(!matches(">=1.0.0, <2.0.0", "2.0.0"));
        assert!(matches(">1.0.0, <=1.5.0", "1.5.0"));
        assert!(!matches(">1.0.0, <=1.5.0", "1.0.0"));
        assert!(matches("<=1.2", "1.2.9"));
        assert!(matches("!=1.2.3, >=1.0.0", "1.2.4"));
        assert!(!matches("!=1.2.3, >=1.0.0", "1.2.3"));
    }

    #[test]
    fn prereleases_require_explicit_opt_in() {
        assert!(!matches("^1.0", "1.2.0-beta.1"));
        assert!(!matches("*", "1.2.0-beta.1"));
        assert!(matches("^1.2.0-beta.1", "1.2.0-beta.2"));
        assert!(matches(">=1.0.0-alpha, <2.0.0", "1.0.0-beta"));
        assert!(matches("=1.2.3-rc.1", "1.2.3-rc.1"));
        assert!(!matches("=1.2.3", "1.2.3-rc.1"));
        assert!(matches("!=1.2.3-rc.1, >=1.2.3-alpha", "1.2.3-rc.2"));
        assert!(matches("=1.2.3-rc.1, >=1.0.0", "1.2.3-rc.1"));
        assert!(!matches("=1.2.3-rc.1, >=1.0.0", "1.2.3"));
        assert!(!matches("=1.2.3-rc.2, >=1.0.0", "1.2.3-rc.1"));
    }

    #[test]
    fn exact_tags_commits_and_invalid_ranges() {
        assert!(matches!(
            VersionReq::parse("release-final").unwrap(),
            VersionReq::ExactTag(_)
        ));
        assert!(matches!(
            VersionReq::parse("0123456789abcdef0123456789abcdef01234567").unwrap(),
            VersionReq::ExactTag(_)
        ));
        assert!(VersionReq::parse(">=abc").is_err());
        assert!(VersionReq::parse(">=1.0.0,").is_err());
        assert!(VersionReq::parse("> =1.0").is_err());
        assert!(VersionReq::parse(">= =1.0").is_err());
        assert!(VersionReq::parse("^ =1.0").is_err());
        assert!(VersionReq::parse("").is_err());
        assert!(matches!(VersionReq::parse("*").unwrap(), VersionReq::Any));
        let req = VersionReq::parse("=1.2.3").unwrap();
        let version = Version::parse_tag("v1.2.3").unwrap();
        assert!(req.is_exact_pin(&version));
    }
}
