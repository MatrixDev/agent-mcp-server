use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail};
use indexmap::IndexMap;

use crate::path_resolver::PathResolver;
use crate::rules::rule::Rule;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum RulesFileKind {
    User,
    Project,
}

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Default)]
pub struct RulesFile {
    pub rules: Vec<Rule>,
    pub projects: IndexMap<PathBuf, Vec<Rule>>,
}

impl RulesFile {
    pub const FILE_NAME: &str = ".mcp_rules";

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn load(path: &Path, kind: RulesFileKind, path_resolver: &PathResolver) -> anyhow::Result<Self> {
        let content = match tokio::fs::read_to_string(path).await {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => bail!("failed to read rules file {path:?}: {e}"),
        };

        Self::parse(&content, kind, path_resolver)
            .await
            .map_err(|e| anyhow!("invalid rules file {path:?}: {e}"))
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn parse(content: &str, kind: RulesFileKind, path_resolver: &PathResolver) -> anyhow::Result<Self> {
        let mut this = Self::default();
        for (index, line) in content.lines().enumerate() {
            this.parse_line(line.trim(), kind, path_resolver)
                .await
                .map_err(|e| anyhow!("line {}: {e}", index + 1))?;
        }
        Ok(this)
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn parse_line(
        &mut self,
        line: &str,
        kind: RulesFileKind,
        path_resolver: &PathResolver,
    ) -> anyhow::Result<()> {
        if line.is_empty() || line.starts_with('#') {
            return Ok(());
        }

        if let Some(root) = line.strip_prefix("@project:") {
            if kind != RulesFileKind::User {
                bail!("'@project' is only allowed in user rules file");
            }
            anyhow::ensure!(root.starts_with(['/', '~']), "project path must start with '/' or '~'");
            let root = path_resolver.resolve(root).await?;
            let rules = self.projects.swap_remove(&root).unwrap_or_default();
            self.projects.insert(root, rules);
            return Ok(());
        }

        let rule = Rule::parse(line, path_resolver).await?;
        if rule.is_global_deny() && kind != RulesFileKind::User {
            bail!("'!' rules are only allowed in user rules file");
        }

        match self.projects.last_mut() {
            Some((_, rules)) => rules.push(rule),
            None => self.rules.push(rule),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn test_projects_are_merged() {
        let resolver = PathResolver::with_home_dir("/nonexistent/home", "/nonexistent/work");
        let content = "+r:./a\n@project:~/x\n+r:./b\n@project:~/y\n+r:./c\n@project:~/x/\n+r:./d\n";
        let file = RulesFile::parse(content, RulesFileKind::User, &resolver).await.unwrap();

        assert_eq!(file.rules.len(), 1);
        assert_eq!(file.projects.len(), 2);
        assert_eq!(file.projects[Path::new("/nonexistent/home/x")].len(), 2);
        assert_eq!(file.projects[Path::new("/nonexistent/home/y")].len(), 1);
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn test_relative_project_is_invalid() {
        let resolver = PathResolver::with_home_dir("/nonexistent/home", "/nonexistent/work");
        for content in ["@project:\n", "@project:.\n", "@project:./x\n", "@project:x\n"] {
            assert!(
                RulesFile::parse(content, RulesFileKind::User, &resolver).await.is_err(),
                "{content}"
            );
        }
    }
}
