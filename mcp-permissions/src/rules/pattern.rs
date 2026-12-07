use std::path::{Path, PathBuf};

use glob::MatchOptions;

use crate::path_resolver::PathResolver;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug)]
pub struct RulePattern {
    prefix: PathBuf,
    patterns: Vec<glob::Pattern>,
}

impl RulePattern {
    const MATCH_OPTIONS: MatchOptions = MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn parse(raw: &str, path_resolver: &PathResolver) -> anyhow::Result<Self> {
        anyhow::ensure!(!raw.is_empty(), "path is empty");

        let (prefix, pattern) = Self::compile(raw, path_resolver).await?;
        let mut patterns = vec![pattern];

        // `dir/**` also matches `dir` itself
        if let Some(base) = raw.strip_suffix("/**")
            && !base.is_empty()
        {
            patterns.push(Self::compile(base, path_resolver).await?.1);
        }

        Ok(Self { prefix, patterns })
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn matches(&self, path: &Path) -> bool {
        self.patterns
            .iter()
            .any(|e| e.matches_path_with(path, Self::MATCH_OPTIONS))
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn is_inside(&self, root: &Path) -> bool {
        self.prefix.starts_with(root)
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn compile(raw: &str, path_resolver: &PathResolver) -> anyhow::Result<(PathBuf, glob::Pattern)> {
        let (prefix, suffix) = Self::split_on_first_wildcard(raw);

        let prefix_resolved = path_resolver.resolve(prefix).await?;
        let prefix_escaped = PathBuf::from(glob::Pattern::escape(&prefix_resolved.to_string_lossy()));

        let path = if suffix.as_os_str().is_empty() {
            prefix_escaped
        } else {
            prefix_escaped.join(suffix)
        };

        Ok((prefix_resolved, glob::Pattern::new(&path.to_string_lossy())?))
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn split_on_first_wildcard(raw: impl AsRef<Path>) -> (PathBuf, PathBuf) {
        let (mut base, mut tail) = (PathBuf::new(), PathBuf::new());

        let mut components = raw.as_ref().components();
        for component in components.by_ref() {
            if component.as_os_str().to_string_lossy().contains(['*', '?', '[']) {
                tail.push(component);
                break;
            }
            base.push(component);
        }
        tail.extend(components);

        (base, tail)
    }
}
