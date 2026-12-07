use std::path::{Path, PathBuf};

use anyhow::anyhow;
use mcp_permissions::{PathResolver, Permissions, PermissionsGroup};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer};
use tokio::sync::OnceCell;
use tracing::{debug, error, warn};

use crate::tools::lights::controller::LightsController;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug)]
pub struct McpAgentContext {
    path_resolver: PathResolver,
    permissions: OnceCell<Permissions>,
    pub lights: LightsController,
}

impl McpAgentContext {
    const HEADER_WORKSPACE_ROOT: &'static str = "x-mcp-workspace-root";

    ////////////////////////////////////////////////////////////////////////////////
    pub fn new(path_resolver: PathResolver, lights: LightsController) -> Self {
        Self {
            path_resolver,
            permissions: OnceCell::new(),
            lights,
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn prepare_path_resolver(context: &RequestContext<RoleServer>) -> Result<PathResolver, ErrorData> {
        Self::try_prepare_path_resolver(context).await.map_err(|e| {
            let message = format!("failed to initialize path resolver: {e}");
            error!("{message}");
            ErrorData::internal_error(message, None)
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn resolve_path(&self, path: impl AsRef<Path>) -> Result<PathBuf, ErrorData> {
        self.path_resolver.resolve(path).await.map_err(|e| {
            let message = format!("resolve_path failed: {e}");
            error!("{message}");
            ErrorData::invalid_request(e.to_string(), None)
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn check_permissions(&self, group: PermissionsGroup, path: impl AsRef<Path>) -> Result<(), ErrorData> {
        let permissions = self
            .permissions
            .get_or_try_init(|| Permissions::load(self.path_resolver.clone()))
            .await
            .map_err(|e| {
                let message = format!("failed to load permissions: {e}");
                error!("{message}");
                ErrorData::invalid_request(message, None)
            })?;

        permissions.check(group, path).await.map_err(|e| {
            let message = format!("permissions denied: {e}");
            error!("{message}");
            ErrorData::invalid_request(message, None)
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn try_prepare_path_resolver(context: &RequestContext<RoleServer>) -> anyhow::Result<PathResolver> {
        let workspace_root = match Self::read_workspace_root_header(context).await {
            Ok(e) => e,
            Err(e) => {
                warn!("read_workspace_root_header failed: {e}");
                Self::fetch_peer_list_roots(context).await?
            }
        };

        PathResolver::new(workspace_root)
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn read_workspace_root_header(context: &RequestContext<RoleServer>) -> anyhow::Result<PathBuf> {
        let request_parts = context
            .extensions
            .get::<http::request::Parts>()
            .ok_or_else(|| anyhow!("failed to parse request http parts"))?;

        let workspace_root = request_parts
            .headers
            .get(Self::HEADER_WORKSPACE_ROOT)
            .ok_or_else(|| anyhow!("{} header is missing", Self::HEADER_WORKSPACE_ROOT))?;

        let workspace_root = workspace_root
            .to_str()
            .map_err(|e| anyhow!("{} header is invalid: {e}", Self::HEADER_WORKSPACE_ROOT))?;

        let workspace_root = tokio::fs::canonicalize(workspace_root)
            .await
            .map_err(|e| anyhow!("failed to canonicalize workspace root {workspace_root}: {e}"))?;

        Ok(workspace_root)
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[allow(deprecated)]
    async fn fetch_peer_list_roots(context: &RequestContext<RoleServer>) -> anyhow::Result<PathBuf> {
        debug!("fetching list_roots");

        let roots = context.peer.list_roots();
        let roots = roots.await.map_err(|e| anyhow!("list_roots failed: {e}"))?;
        debug!("roots = {roots:#?}");

        let root = &mut roots.roots.iter().filter_map(|e| e.uri.strip_prefix("file://"));
        let root = root.next().ok_or_else(|| anyhow!("no root found"))?;
        debug!("selected root = {root:#?}");

        let workspace_root = tokio::fs::canonicalize(root)
            .await
            .map_err(|e| anyhow!("failed to canonicalize workspace root {root}: {e}"))?;

        Ok(workspace_root)
    }
}
