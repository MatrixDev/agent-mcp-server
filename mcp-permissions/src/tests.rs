use std::path::PathBuf;

use crate::path_resolver::PathResolver;
use crate::permissions::{Permissions, PermissionsGroup};

////////////////////////////////////////////////////////////////////////////////
struct Sandbox {
    root: PathBuf,
    home: PathBuf,
    workspace: PathBuf,
}

impl Sandbox {
    ////////////////////////////////////////////////////////////////////////////////
    async fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("mcp-permissions-{}-{name}", std::process::id()));
        let home = root.join("home");
        let workspace = root.join("workspace");
        let _ = tokio::fs::remove_dir_all(&root).await;
        tokio::fs::create_dir_all(&home).await.unwrap();
        tokio::fs::create_dir_all(&workspace).await.unwrap();
        Self { root, home, workspace }
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn user_rules(&self, content: &str) {
        tokio::fs::write(self.home.join(".mcp_rules"), content).await.unwrap();
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn project_rules(&self, content: &str) {
        tokio::fs::write(self.workspace.join(".mcp_rules"), content)
            .await
            .unwrap();
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn load(&self) -> anyhow::Result<Permissions> {
        let resolver = PathResolver::with_home_dir(&self.home, &self.workspace);
        Permissions::load(resolver).await
    }
}

impl Drop for Sandbox {
    ////////////////////////////////////////////////////////////////////////////////
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

////////////////////////////////////////////////////////////////////////////////
async fn can_read(permissions: &Permissions, path: &str) -> bool {
    permissions.check(PermissionsGroup::FsRead, path).await.is_ok()
}

////////////////////////////////////////////////////////////////////////////////
async fn can_write(permissions: &Permissions, path: &str) -> bool {
    permissions.check(PermissionsGroup::FsWrite, path).await.is_ok()
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_defaults() {
    let sandbox = Sandbox::new("defaults").await;
    let permissions = sandbox.load().await.unwrap();

    assert!(sandbox.home.join(".mcp_rules").exists());
    assert!(can_read(&permissions, ".").await);
    assert!(can_write(&permissions, "./src/main.rs").await);
    assert!(!can_read(&permissions, "./.git").await);
    assert!(!can_write(&permissions, "./sub/.git/config").await);
    assert!(can_read(&permissions, "~/.cargo/config.toml").await);
    assert!(!can_write(&permissions, "~/.cargo/config.toml").await);
    assert!(!can_read(&permissions, "~/.cargo/credentials.toml").await);
    assert!(!can_read(&permissions, "~/.cargo/credentials").await);
    assert!(!can_read(&permissions, "~/.ssh/id_rsa").await);
    assert!(!can_read(&permissions, "../outside").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_existing_user_file_is_kept() {
    let sandbox = Sandbox::new("existing-user").await;
    sandbox.user_rules("\n").await;
    let permissions = sandbox.load().await.unwrap();

    let content = tokio::fs::read_to_string(sandbox.home.join(".mcp_rules"))
        .await
        .unwrap();
    assert_eq!(content, "\n");
    assert!(!can_read(&permissions, "./src/main.rs").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_rules_files_are_read_only() {
    let sandbox = Sandbox::new("rules-files").await;
    sandbox.user_rules("+w:~/**\n").await;
    sandbox.project_rules("+w:./**\n").await;
    let permissions = sandbox.load().await.unwrap();

    assert!(can_read(&permissions, "~/.mcp_rules").await);
    assert!(can_read(&permissions, "./.mcp_rules").await);
    assert!(!can_write(&permissions, "~/.mcp_rules").await);
    assert!(!can_write(&permissions, "./.mcp_rules").await);
    assert!(!can_write(&permissions, "./sub/.mcp_rules").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_project_file_is_confined_to_workspace() {
    let sandbox = Sandbox::new("confined").await;
    sandbox
        .project_rules("+r:~/secret/**\n+r:../**\n-w:./generated/**\n")
        .await;
    let permissions = sandbox.load().await.unwrap();

    assert!(!can_read(&permissions, "~/secret/key").await);
    assert!(!can_read(&permissions, "../other/file").await);
    assert!(!can_write(&permissions, "./generated/file").await);
    assert!(can_write(&permissions, "./src/file").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_user_project_section() {
    let sandbox = Sandbox::new("section").await;
    let root = sandbox.root.display();
    let workspace = sandbox.workspace.display();
    sandbox
        .user_rules(&format!(
            "@project:{root}\n+r:./parent/**\n@project:{workspace}\n+r:../shared/**\n-w:./locked/**\n@project:~/other\n+r:~/other-shared/**\n"
        ))
        .await;
    sandbox.project_rules("+w:./locked/**\n").await;
    let permissions = sandbox.load().await.unwrap();

    assert!(can_read(&permissions, "../shared/file").await);
    assert!(!can_read(&permissions, "../parent/file").await);
    assert!(!can_read(&permissions, "~/other-shared/file").await);
    assert!(!can_write(&permissions, "./locked/file").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_project_file_wins_over_user_file() {
    let sandbox = Sandbox::new("priority").await;
    sandbox.user_rules("-w:./docs/**\n-w:./build/**\n").await;
    sandbox.project_rules("+w:./docs/**\n").await;
    let permissions = sandbox.load().await.unwrap();

    assert!(can_write(&permissions, "./docs/readme.md").await);
    assert!(!can_write(&permissions, "./build/output").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_global_deny_wins_over_everything() {
    let sandbox = Sandbox::new("global").await;
    let workspace = sandbox.workspace.display();
    sandbox
        .user_rules(&format!(
            "!-r:./secret/**\n@project:{workspace}\n!-w:./frozen/**\n+r:./secret/**\n"
        ))
        .await;
    sandbox.project_rules("+w:./**\n").await;
    let permissions = sandbox.load().await.unwrap();

    assert!(!can_read(&permissions, "./secret/key").await);
    assert!(!can_write(&permissions, "./frozen/file").await);
    assert!(can_read(&permissions, "./frozen/file").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_write_implies_read() {
    let sandbox = Sandbox::new("levels").await;
    sandbox.project_rules("-r:./secret/**\n+w:./**\n").await;
    let permissions = sandbox.load().await.unwrap();

    assert!(can_read(&permissions, "./src/file").await);
    assert!(!can_read(&permissions, "./secret/key").await);
    assert!(!can_write(&permissions, "./secret/key").await);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_invalid_project_file_is_ignored() {
    for content in [
        "-w:./docs/**\nbroken\n",
        "-w:./docs/**\n!-r:./a\n",
        "-w:./docs/**\n@project:~\n",
    ] {
        let sandbox = Sandbox::new("invalid-project").await;
        sandbox.project_rules(content).await;
        let permissions = sandbox.load().await.unwrap();

        assert!(can_write(&permissions, "./docs/readme.md").await, "{content}");
    }
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn test_invalid_user_file_fails() {
    let sandbox = Sandbox::new("invalid-user").await;
    sandbox.user_rules("!-r:~/.ssh/**\n+x:~/**\n").await;

    assert!(sandbox.load().await.is_err());
}
