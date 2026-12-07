use std::fmt::{Display, Formatter};
use std::path::Path;

use anyhow::{anyhow, bail};

use crate::path_resolver::PathResolver;
use crate::permissions::PermissionsGroup;
use crate::rules::pattern::RulePattern;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
enum RuleEffect {
    Allow,
    Deny,
    GlobalDeny,
}

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug)]
pub struct Rule {
    line: String,
    effect: RuleEffect,
    access: PermissionsGroup,
    pattern: RulePattern,
}

impl Rule {
    ////////////////////////////////////////////////////////////////////////////////
    pub async fn parse(line: &str, path_resolver: &PathResolver) -> anyhow::Result<Self> {
        let (head, path) = line.split_once(':').ok_or_else(|| anyhow!("missing ':' separator"))?;

        let (effect, access) = if let Some(access) = head.strip_prefix("!-") {
            (RuleEffect::GlobalDeny, access)
        } else if let Some(access) = head.strip_prefix('-') {
            (RuleEffect::Deny, access)
        } else if let Some(access) = head.strip_prefix('+') {
            (RuleEffect::Allow, access)
        } else {
            bail!("rule must start with '+', '-' or '!-'");
        };

        let access = match access {
            "r" => PermissionsGroup::FsRead,
            "w" => PermissionsGroup::FsWrite,
            _ => bail!("access must be 'r' or 'w'"),
        };

        let pattern = RulePattern::parse(path, path_resolver).await?;

        Ok(Self {
            line: line.to_string(),
            effect,
            access,
            pattern,
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn is_allow(&self) -> bool {
        self.effect == RuleEffect::Allow
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn is_global_deny(&self) -> bool {
        self.effect == RuleEffect::GlobalDeny
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn is_inside(&self, root: &Path) -> bool {
        self.pattern.is_inside(root)
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn matches(&self, group: PermissionsGroup, path: &Path) -> bool {
        // write implies read: `+w` also allows reading, `-r` also denies writing
        let applies = if self.is_allow() {
            group <= self.access
        } else {
            group >= self.access
        };
        applies && self.pattern.matches(path)
    }
}

impl Display for Rule {
    ////////////////////////////////////////////////////////////////////////////////
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    ////////////////////////////////////////////////////////////////////////////////
    async fn parse(line: &str) -> anyhow::Result<Rule> {
        let resolver = PathResolver::with_home_dir("/nonexistent/home", "/nonexistent/work");
        Rule::parse(line, &resolver).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn test_parse_valid() {
        let rule = parse("+w:./src/**").await.unwrap();
        assert!(rule.is_allow());
        assert!(rule.matches(PermissionsGroup::FsRead, Path::new("/nonexistent/work/src")));
        assert!(rule.matches(PermissionsGroup::FsWrite, Path::new("/nonexistent/work/src/a/b.rs")));
        assert!(!rule.matches(PermissionsGroup::FsRead, Path::new("/nonexistent/work/srcx")));

        let rule = parse("!-r:~/.ssh/**").await.unwrap();
        assert!(rule.is_global_deny());
        assert!(rule.matches(PermissionsGroup::FsRead, Path::new("/nonexistent/home/.ssh/id_rsa")));
        assert!(rule.matches(PermissionsGroup::FsWrite, Path::new("/nonexistent/home/.ssh/id_rsa")));

        let rule = parse("-w:./**/*.lock").await.unwrap();
        assert!(!rule.is_allow());
        assert!(rule.matches(PermissionsGroup::FsWrite, Path::new("/nonexistent/work/a/Cargo.lock")));
        assert!(!rule.matches(PermissionsGroup::FsRead, Path::new("/nonexistent/work/a/Cargo.lock")));
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn test_access_levels() {
        let path = Path::new("/nonexistent/work/a");
        let cases = [
            ("+r:./a", true, false),
            ("+w:./a", true, true),
            ("-r:./a", true, true),
            ("-w:./a", false, true),
            ("!-r:./a", true, true),
            ("!-w:./a", false, true),
        ];
        for (line, read, write) in cases {
            let rule = parse(line).await.unwrap();
            assert_eq!(rule.matches(PermissionsGroup::FsRead, path), read, "{line}");
            assert_eq!(rule.matches(PermissionsGroup::FsWrite, path), write, "{line}");
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn test_is_inside() {
        let root = Path::new("/nonexistent/work");
        for line in ["+r:.", "+r:./**", "+r:*.rs", "+r:./src/**/*.rs"] {
            assert!(parse(line).await.unwrap().is_inside(root), "{line}");
        }
        for line in [
            "+r:..",
            "+r:../**",
            "+r:~/**",
            "+r:/**",
            "+r:/nonexistent/wor*/**",
            "+r:./../x",
        ] {
            assert!(!parse(line).await.unwrap().is_inside(root), "{line}");
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn test_display() {
        assert_eq!(parse("-w:./**/*.lock").await.unwrap().to_string(), "-w:./**/*.lock");
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn test_parse_invalid() {
        for line in ["+r", "+r:", "!+r:./a", "*r:./a", "+x:./a", "+rw:./a", "-:./a", "r:./a"] {
            assert!(parse(line).await.is_err(), "{line}");
        }
    }
}
