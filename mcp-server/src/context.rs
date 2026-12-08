use std::path::{Path, PathBuf};

use anyhow::anyhow;
use mcp_permissions::{PathResolver, Permissions, PermissionsGroup};
use rmcp::RoleServer;
use rmcp::service::RequestContext;
use tokio::sync::OnceCell;

use crate::helpers::errors::McpResult;
use crate::mcp_internal_error;
use crate::tools::lights::controller::LightsController;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug)]
pub struct McpAgentContext {
    path_resolver: PathResolver,
    permissions: OnceCell<Permissions>,
    pub lights: LightsController,
}

impl McpAgentContext {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn new(path_resolver: PathResolver, lights: LightsController) -> Self {
        Self {
            path_resolver,
            permissions: OnceCell::new(),
            lights,
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn prepare_path_resolver(context: &RequestContext<RoleServer>) -> McpResult<PathResolver> {
        read_workspace_root_header(context)
            .await
            .and_then(PathResolver::new)
            .map_err(|e| mcp_internal_error!("failed to initialize path resolver: {e}"))
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn resolve_path(&self, path: impl AsRef<Path>) -> McpResult<PathBuf> {
        self.path_resolver
            .resolve(path)
            .await
            .map_err(|e| mcp_internal_error!("resolve_path failed: {e}"))
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn check_permissions(&self, group: PermissionsGroup, path: impl AsRef<Path>) -> McpResult<()> {
        let permissions = self
            .permissions
            .get_or_try_init(|| Permissions::load(self.path_resolver.clone()))
            .await
            .map_err(|e| mcp_internal_error!("failed to load permissions: {e}"))?;

        permissions
            .check(group, path)
            .await
            .map_err(|e| mcp_internal_error!("permissions denied: {e}"))
    }
}

////////////////////////////////////////////////////////////////////////////////
async fn read_workspace_root_header(context: &RequestContext<RoleServer>) -> anyhow::Result<PathBuf> {
    const HEADER_WORKSPACE_ROOT: &'static str = "x-mcp-workspace-root";

    let request_parts = context
        .extensions
        .get::<http::request::Parts>()
        .ok_or_else(|| anyhow!("failed to parse request http parts"))?;

    let workspace_root = request_parts
        .headers
        .get(HEADER_WORKSPACE_ROOT)
        .ok_or_else(|| anyhow!("{} header is missing", HEADER_WORKSPACE_ROOT))?;

    let workspace_root = workspace_root
        .to_str()
        .map_err(|e| anyhow!("{} header is invalid: {e}", HEADER_WORKSPACE_ROOT))?;

    let workspace_root = tokio::fs::canonicalize(workspace_root)
        .await
        .map_err(|e| anyhow!("failed to canonicalize workspace root {workspace_root}: {e}"))?;

    Ok(workspace_root)
}
