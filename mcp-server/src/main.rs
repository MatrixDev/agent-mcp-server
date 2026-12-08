mod context;
mod helpers;
mod tools;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use clap::{Parser, Subcommand};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::ContentBlock;
use rmcp::service::RequestContext;
use rmcp::transport::StreamableHttpServerConfig;
use rmcp::transport::streamable_http_server::StreamableHttpService;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use tracing::{info, instrument};
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::context::McpAgentContext;
use crate::tools::exec::cargo::CargoRunTool;
use crate::tools::exec::flutter::FlutterRunTool;
use crate::tools::exec::git::GitRunTool;
use crate::tools::exec::github::GithubCliTool;
use crate::tools::exec::gradle::GradleRunTool;
use crate::tools::fs::directory_delete::DirectoryDeleteTool;
use crate::tools::fs::directory_list::DirectoryListTool;
use crate::tools::fs::directory_make::DirectoryMakeTool;
use crate::tools::fs::file_delete::FileDeleteTool;
use crate::tools::fs::file_edit::FileEditTool;
use crate::tools::fs::file_move::FileMoveTool;
use crate::tools::fs::file_read::FileReadTool;
use crate::tools::fs::file_read_raw::FileReadRawTool;
use crate::tools::fs::file_write::FileWriteTool;
use crate::tools::fs::glob::GlobTool;
use crate::tools::fs::grep::GrepTool;
use crate::tools::lights::controller::LightsController;
use crate::tools::lights::lights_info::LightsInfoTool;
use crate::tools::lights::lights_set_color::LightsSetColorTool;
use crate::tools::other::bpi_r4_scp::BpiR4ScpTool;
use crate::tools::other::bpi_r4_ssh::BpiR4SshTool;
use crate::tools::other::lima_bash::LimaBashTool;
use crate::tools::other::rdk_docker_bash::RdkDockerBashTool;
use crate::tools::other::rdk_qemu::{RdkQemuExecTool, RdkQemuManager, RdkQemuStartTool, RdkQemuStopTool};

////////////////////////////////////////////////////////////////////////////////
const DEFAULT_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_PORT: u16 = 9999;

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Parser)]
#[command(version, about = "MDev MCP server")]
struct Arguments {
    #[command(subcommand)]
    transport: Option<Transport>,
}

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Subcommand)]
enum Transport {
    /// Serve over stdio, for clients that spawn the binary themselves
    Stdio,
    /// Serve streamable HTTP at /mcp, used when no subcommand is given
    Http {
        /// port to bind the listener to
        #[arg(short, long, default_value_t = DEFAULT_PORT)]
        port: u16,
    },
}

impl Default for Transport {
    fn default() -> Self {
        Self::Http { port: DEFAULT_PORT }
    }
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();

    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::from_default_env())
        .with(tracing_subscriber::fmt::layer().with_span_events(FmtSpan::CLOSE))
        .init();

    match arguments.transport.unwrap_or_default() {
        Transport::Stdio => serve_stdio().await?,
        Transport::Http { port } => serve_http(SocketAddr::new(DEFAULT_ADDRESS, port)).await?,
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
#[instrument(skip_all, "serve_stdio")]
async fn serve_stdio() -> anyhow::Result<()> {
    let lights = LightsController::new()?;
    let service = McpAgentHandler::new(lights, RdkQemuManager::default())?
        .serve((tokio::io::stdin(), tokio::io::stdout()))
        .await?;
    service.waiting().await?;
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
#[instrument(skip_all, "serve_http")]
async fn serve_http(listen: SocketAddr) -> anyhow::Result<()> {
    let lights = LightsController::new()?;
    let qemu = RdkQemuManager::default();

    let service = StreamableHttpService::new(
        move || McpAgentHandler::new(lights.clone(), qemu.clone()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    );

    let router = axum::Router::new().nest_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(listen).await?;

    info!("streamable HTTP server listening on http://{listen}/mcp");
    axum::serve(listener, router).await?;
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
struct McpAgentHandler {
    lights: LightsController,
    qemu: RdkQemuManager,
}

impl McpAgentHandler {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn new(lights: LightsController, qemu: RdkQemuManager) -> std::io::Result<Self> {
        Ok(Self { lights, qemu })
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn try_get_context(&self, request: &RequestContext<RoleServer>) -> Result<McpAgentContext, ErrorData> {
        let path_resolver = McpAgentContext::prepare_path_resolver(request).await?;
        Ok(McpAgentContext::new(path_resolver, self.lights.clone()))
    }
}

#[tool_handler(router = Self::tool_router())]
impl ServerHandler for McpAgentHandler {}

#[tool_router]
impl McpAgentHandler {
    ////////////////////////////////////////////////////////////////////////////////
    // File system
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Read a file, returns content range with numbered lines")]
    #[instrument(skip_all, "tool/read_file")]
    pub async fn read_file(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<FileReadTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Read any binary file (image, audio, blob) and return it base64-encoded with its mime type")]
    #[instrument(skip_all, "tool/read_file_raw")]
    pub async fn read_raw(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<FileReadRawTool>,
    ) -> Result<ContentBlock, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Write a file, overwriting any existing contents")]
    #[instrument(skip_all, "tool/write_file")]
    pub async fn write_file(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<FileWriteTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Edit a file with one or more edits. Each edit replaces whole lines: \
                       old_text must match the file starting exactly at `line` (1-based, as shown by \
                       read_file), ignoring only trailing whitespace, otherwise the call fails. \
                       All edits refer to the file as it is before this call, in any order, and are \
                       applied together or not at all. Empty old_text inserts new_text before `line`.")]
    #[instrument(skip_all, "tool/edit_file")]
    pub async fn edit_file(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<FileEditTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Move or rename a file or directory")]
    #[instrument(skip_all, "tool/move_file")]
    pub async fn move_file(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<FileMoveTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Delete a single file, directories are rejected")]
    #[instrument(skip_all, "tool/delete_file")]
    pub async fn delete_file(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<FileDeleteTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "List the entries of a directory")]
    #[instrument(skip_all, "tool/list_directory")]
    pub async fn list_directory(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<DirectoryListTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Create a directory, including parents")]
    #[instrument(skip_all, "tool/make_directory")]
    pub async fn make_directory(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<DirectoryMakeTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Delete an empty directory, fails if it has any entries")]
    #[instrument(skip_all, "tool/delete_directory")]
    pub async fn delete_directory(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<DirectoryDeleteTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Find files by glob pattern, eg \"**/*.rs\" or \"src/*.toml\"")]
    #[instrument(skip_all, "tool/glob")]
    pub async fn glob(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<GlobTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Search file contents with a regular expression and return matching lines")]
    #[instrument(skip_all, "tool/grep")]
    pub async fn grep(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<GrepTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    // Cargo
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Runs `cargo` command directly without a terminal shell")]
    #[instrument(skip_all, "tool/cargo")]
    async fn cargo(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<CargoRunTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    // Gradle
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Runs `gradle` task directly without a terminal shell")]
    #[instrument(skip_all, "tool/gradle")]
    async fn gradle(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<GradleRunTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    // Flutter
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Runs `flutter build` task directly without a terminal shell")]
    #[instrument(skip_all, "tool/flutter_build")]
    async fn flutter_build(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<FlutterRunTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request, "build").await
    }

    ////////////////////////////////////////////////////////////////////////////////
    // Git
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Runs `git diff` directly without a terminal shell")]
    #[instrument(skip_all, "tool/git_diff")]
    async fn git_diff(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<GitRunTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request, "diff").await
    }

    ////////////////////////////////////////////////////////////////////////////////
    // GitHub CLI
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Runs `gh issue view` directly without a terminal shell")]
    #[instrument(skip_all, "tool/gh_issue_view")]
    async fn gh_issue_view(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<GithubCliTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request, &["issue", "view"]).await
    }

    #[tool(description = "Runs `gh pr view` directly without a terminal shell")]
    #[instrument(skip_all, "tool/gh_pr_view")]
    async fn gh_pr_view(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<GithubCliTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request, &["pr", "view"]).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    // Playing
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Returns information about available smart lights")]
    #[instrument(skip_all, "tool/lights_info")]
    async fn lights_info(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<LightsInfoTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    #[tool(description = "Sets smart light with provided id to requested color")]
    #[instrument(skip_all, "tool/lights_set_color")]
    async fn lights_set_color(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<LightsSetColorTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    // Other
    ////////////////////////////////////////////////////////////////////////////////

    #[tool(description = "Run ssh command on the remote BPI-R4 device")]
    #[instrument(skip_all, "tool/bpi_r4_ssh")]
    pub async fn bpi_r4_ssh(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<BpiR4SshTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request).await
    }

    #[tool(description = "Run scp command to copy local files to the remote BPI-R4 device")]
    #[instrument(skip_all, "tool/bpi_r4_scp")]
    pub async fn bpi_r4_scp(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<BpiR4ScpTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request).await
    }

    #[tool(description = "Run bash command on the locally running RDK docker instance")]
    #[instrument(skip_all, "tool/rdk_docker_bash")]
    pub async fn rdk_docker_bash(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<RdkDockerBashTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request).await
    }

    #[tool(description = "Run bash command on the locally running lima instance")]
    #[instrument(skip_all, "tool/lima_bash")]
    pub async fn lima_bash(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<LimaBashTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request).await
    }

    #[tool(description = "Start the RDK qemu instance and wait until its guest command agent answers")]
    #[instrument(skip_all, "tool/rdk_qemu_start")]
    pub async fn rdk_qemu_start(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<RdkQemuStartTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        let context = self.try_get_context(&request).await?;
        args.0.handle(&context, &request, &self.qemu).await
    }

    #[tool(description = "Run shell command on the running RDK qemu instance over its virtio-serial channel")]
    #[instrument(skip_all, "tool/rdk_qemu_exec")]
    pub async fn rdk_qemu_exec(
        &self,
        request: RequestContext<RoleServer>,
        args: Parameters<RdkQemuExecTool>,
    ) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        args.0.handle(&request, &self.qemu).await
    }

    #[tool(description = "Stop the running RDK qemu instance")]
    #[instrument(skip_all, "tool/rdk_qemu_stop")]
    pub async fn rdk_qemu_stop(&self, args: Parameters<RdkQemuStopTool>) -> Result<String, ErrorData> {
        info!("started: {args:#?}");
        args.0.handle(&self.qemu).await
    }
}
