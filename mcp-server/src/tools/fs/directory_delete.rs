use mcp_permissions::PermissionsGroup;
use rmcp::ErrorData;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

use crate::context::McpAgentContext;
use crate::mcp_internal_bail;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DirectoryDeleteTool {
    /// path to directory being deleted, it must be empty
    path: String,
}

impl DirectoryDeleteTool {
    pub async fn handle(self, context: &McpAgentContext) -> Result<String, ErrorData> {
        let path = context.resolve_path(&self.path).await?;
        context.check_permissions(PermissionsGroup::FsWrite, &path).await?;

        // remove_dir refuses non-empty directories, never switch to remove_dir_all here
        match tokio::fs::remove_dir(&path).await {
            Ok(_) => Ok(format!("deleted directory {path:?}")),
            Err(e) => mcp_internal_bail!("failed to delete directory {path:?}: {e}"),
        }
    }
}
