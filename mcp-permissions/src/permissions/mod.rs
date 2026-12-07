use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use anyhow::bail;
use tracing::{info, warn};

use crate::path_resolver::PathResolver;
use crate::rules::file::{RulesFile, RulesFileKind};
use crate::rules::rule::Rule;

////////////////////////////////////////////////////////////////////////////////
// variants are ordered by access level, rules rely on it
#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum PermissionsGroup {
    FsRead,
    FsWrite,
}

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug)]
pub struct Permissions {
    path_resolver: PathResolver,
    rules_files: [PathBuf; 2],
    global_denies: Vec<Rule>,
    rules: Vec<Rule>,
}

impl Permissions {
    ////////////////////////////////////////////////////////////////////////////////
    pub async fn load(path_resolver: PathResolver) -> anyhow::Result<Self> {
        let workspace_root = path_resolver.resolve(".").await?;
        let user_file = path_resolver.resolve(Path::new("~").join(RulesFile::FILE_NAME)).await?;
        let project_file = path_resolver.resolve(RulesFile::FILE_NAME).await?;

        Self::ensure_user_file(&user_file).await?;

        let mut user = RulesFile::load(&user_file, RulesFileKind::User, &path_resolver).await?;
        let project = RulesFile::load(&project_file, RulesFileKind::Project, &path_resolver)
            .await
            .inspect_err(|e| warn!("project rules ignored: {e}"))
            .unwrap_or_default();

        let mut user_project_rules = user.projects.swap_remove(&workspace_root).unwrap_or_default();

        let mut global_denies = Vec::new();
        global_denies.extend(user.rules.extract_if(.., |e| e.is_global_deny()));
        global_denies.extend(user_project_rules.extract_if(.., |e| e.is_global_deny()));

        let project_rules = project.rules.into_iter().filter(|e| {
            let is_confined = !e.is_allow() || e.is_inside(&workspace_root);
            if !is_confined {
                warn!("project rule `{e}` ignored: it grants access outside of the workspace");
            }
            is_confined
        });

        let mut rules = user_project_rules;
        rules.extend(project_rules);
        rules.extend(user.rules);

        Ok(Self {
            path_resolver,
            rules_files: [user_file, project_file],
            global_denies,
            rules,
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn ensure_user_file(path: &Path) -> anyhow::Result<()> {
        if !tokio::fs::try_exists(path).await? {
            info!("creating default user rules file {path:?}");
            tokio::fs::write(path, include_str!("default_user_rules.txt")).await?;
        }
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn check(&self, group: PermissionsGroup, path: impl AsRef<Path>) -> anyhow::Result<()> {
        let path = self.path_resolver.resolve(path).await?;
        let is_active_rules_file = self.rules_files.contains(&path);
        let is_any_rules_file = is_active_rules_file || path.file_name() == Some(OsStr::new(RulesFile::FILE_NAME));

        if group == PermissionsGroup::FsWrite && is_any_rules_file {
            bail!("writing to rules file {path:?} is forbidden");
        }

        if let Some(rule) = self.global_denies.iter().find(|e| e.matches(group, &path)) {
            bail!("permission to file {path:?} is denied globally by rule `{rule}`");
        }

        if is_active_rules_file {
            return Ok(());
        }

        match self.rules.iter().find(|e| e.matches(group, &path)) {
            Some(e) if e.is_allow() => Ok(()),
            Some(e) => bail!("permission to file {path:?} is denied by rule `{e}`"),
            None => bail!("permission to file {path:?} was not granted"),
        }
    }
}
