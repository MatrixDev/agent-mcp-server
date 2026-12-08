use mcp_permissions::PermissionsGroup;
use rmcp::ErrorData;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

use crate::context::McpAgentContext;
use crate::mcp_internal_bail;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FileDeleteTool {
    /// path to file being deleted, directories are rejected
    path: String,
}

impl FileDeleteTool {
    pub async fn handle(self, context: &McpAgentContext) -> Result<String, ErrorData> {
        let path = context.resolve_path(&self.path).await?;
        context.check_permissions(PermissionsGroup::FsWrite, &path).await?;

        match tokio::fs::remove_file(&path).await {
            Ok(_) => Ok(format!("deleted file {path:?}")),
            Err(e) => mcp_internal_bail!("failed to delete file {path:?}: {e}"),
        }
    }
}
