# mcp-server

A [Model Context Protocol](https://modelcontextprotocol.io) server (`mdev`) that exposes
file-system, build, git/GitHub, and smart-light tools to an agent. It runs commands
directly (without spawning a terminal shell) and returns their combined stdout/stderr.

Two transports are built in:

- **HTTP** (default) — streamable HTTP on `0.0.0.0:9999`, served at `http://localhost:9999/mcp`.
- **stdio** — run the binary with the `stdio` argument. Stdio carries no HTTP headers, so
  there is no workspace root and the tools that resolve paths fail (see
  [Working directory](#working-directory)).

Build it with `cargo build --release`; the binary is produced at `target/release/mcp-server`.

## Tools

### Working directory

Every tool resolves paths against a single **workspace root**, which also anchors the
permission filter. Relative paths are joined to it, `~` expands to the home directory, and
absolute paths are used as-is; symlinks are then resolved.

The root comes from the **`x-mcp-workspace-root` HTTP header**, read on every request and
canonicalized. Set it in the client's MCP config to the project directory the agent works in;
with a variable such as `${PWD}`, one global entry serves every project (see
[Claude CLI](#claude-cli)).

MCP roots (`roots/list`) are not used: they are deprecated by
[SEP-2577](https://github.com/modelcontextprotocol/modelcontextprotocol/pull/2577), and the
`2026-07-28` protocol forbids server-to-client requests. If the header is missing or does not
name an existing directory, path resolution fails and the tool returns an error naming the
reason. Over **stdio** there is no header at all.

### File system

Access is gated by a path-permission filter: reads/writes are confined to the workspace
(plus a few allowlisted roots), and `.git` is denied.

| Tool             | Description                                                                     |
| ---------------- | ------------------------------------------------------------------------------- |
| `read_file`      | Read a file as text with **1-based** numbered lines; optional `offset`/`limit`  |
| `read_raw`       | Read any binary file (≤ 10 MiB). Images are returned as image content, audio as audio content, everything else as a base64-encoded blob resource; the mime type comes from the extension, falling back to magic-byte sniffing |
| `write_file`     | Write a file, overwriting any existing contents                                 |
| `edit_file`      | Replace lines `[start_line, end_line)` (**1-based**, end exclusive) with new text; omit `end_line` to insert |
| `move_file`      | Move or rename a file or directory                                              |
| `list_directory` | List the entries of a directory                                                 |
| `make_directory` | Create a directory, including parents                                           |
| `glob`           | Find files by glob pattern (`*` stays within a segment, `**` crosses directories), e.g. `**/*.rs` |
| `grep`           | Search file contents with a regular expression; returns `path:line:text`        |

### Build

Each takes a `project_dir` (project root) and `arguments` — the **full** argument list,
*including the subcommand/task as the first element*. Commands run directly without a shell,
and their output is **streamed** back via MCP progress notifications as it is produced.

| Tool     | Runs                    | Example `arguments`                                       |
| -------- | ----------------------- | -------------------------------------------------------- |
| `cargo`  | `cargo …`               | `["build", "--release"]`, `["test", "--", "--nocapture"]` |
| `gradle` | `./gradlew …` (wrapper) | `["build"]`, `["test", "--info"]`                        |

### Git

| Tool       | Runs         | Example `arguments`                                  |
| ---------- | ------------ | ---------------------------------------------------- |
| `git_diff` | `git diff …` | `["--stat"]`, `["HEAD~1"]`, `["--", "src"]`, `[":(exclude)Cargo.lock"]` |

`folder` is any directory inside the git repository — it selects the repository when several are
present. `arguments` are appended verbatim after the subcommand; only `diff` is exposed for now.

### GitHub

Wraps the [`gh`](https://cli.github.com) CLI; it must be installed and authenticated
(`gh auth status`).

| Tool             | Runs               | Example `arguments`                                     |
| ---------------- | ------------------ | ------------------------------------------------------- |
| `gh_issue_view`  | `gh issue view …`  | `["123"]`, `["123", "--comments"]`, `["1", "--repo", "cli/cli"]` |
| `gh_pr_view`     | `gh pr view …`     | `["456"]`, `["--json", "title,state,body"]`, `["9000", "--repo", "cli/cli"]` |

`folder` is any directory inside the git repository — it selects the repository when several
are present, and `gh` infers the remote from it unless `--repo owner/name` is passed.
`arguments` are appended verbatim after the subcommand.

### Smart lights

Controls WLED devices discovered on the local network.

| Tool               | Description                                                                  |
| ------------------ | ---------------------------------------------------------------------------- |
| `lights_info`      | Returns the available smart lights (id, name, hostname, address)             |
| `lights_set_color` | Sets a light (by `id`) to an RGB color, each component in the `0.0`–`1.0` range. Run `lights_info` first to populate the device cache |

## Harness config

Use the **HTTP** transport (`http://localhost:9999/mcp`) and send the
`x-mcp-workspace-root` header; without it the path-based tools cannot run. The **stdio**
configs below spawn the binary themselves (always with an **absolute path** and the `stdio`
argument), but they have no workspace root for now.

### Claude CLI

Add the server once at user scope, with the session's working directory as the workspace
header. Keep the single quotes: they stop the shell from expanding `${PWD}` at add time, so
Claude Code expands it itself when each session starts.

```sh
# HTTP (server already running on :9999)
claude mcp add --transport http --scope user mdev http://localhost:9999/mcp \
  --header 'x-mcp-workspace-root: ${PWD}'

# stdio (CLI spawns the binary; no workspace root, see above)
claude mcp add mdev /absolute/path/to/mcp-server/target/release/mcp-server stdio
```

The equivalent entry in the top-level `mcpServers` of `~/.claude.json`:

```json
{
  "mcpServers": {
    "mdev": {
      "type": "http",
      "url": "http://localhost:9999/mcp",
      "headers": { "x-mcp-workspace-root": "${PWD}" }
    }
  }
}
```

The value is fixed when the session starts, so `/cd` inside a session does not change it.

List or remove it with `claude mcp list` / `claude mcp remove mdev`.

**Permissions.** MCP tools are addressed as `mcp__mdev__<tool>`, or just `mcp__mdev` for the
whole server. Allow the server in one line via the `permissions` block in
`.claude/settings.json` (or run `/permissions` in the CLI):

```json
{
  "permissions": {
    "allow": ["mcp__mdev"]
  }
}
```

Anything not matched falls back to the interactive prompt. (MCP tool patterns don't support
trailing wildcards — use the bare server name to cover every tool, or list tools individually
when you want finer control.)

### Zed

Zed loads custom MCP servers from its `settings.json` (open with `zed: open settings`, or
edit `~/.config/zed/settings.json`). Zed spawns the binary, so use the stdio transport:

```json
{
  "context_servers": {
    "mdev": {
      "source": "custom",
      "command": "/absolute/path/to/mcp-server/target/release/mcp-server",
      "args": ["stdio"],
      "env": {}
    }
  }
}
```

Use an **absolute path** for `command`; Zed does not resolve relative paths or `~`.

**Permissions.** Two layers: a profile decides which tools are *visible*, and
`agent.tool_permissions` decides whether they may *run*. Turning on
`enable_all_context_servers` exposes every `mdev` tool at once, and a global `"allow"`
default lets them run without confirmation:

```json
{
  "agent": {
    "profiles": {
      "default": {
        "enable_all_context_servers": true
      }
    },
    "tool_permissions": {
      "default": "allow"
    }
  }
}
```

`tool_permissions.default` accepts `"allow"`, `"confirm"`, or `"deny"` and applies to *all*
tools, built-in ones included — Zed has no server-wide pattern for MCP tools, so to keep the
looser default scoped you have to name them individually as `mcp:mdev:<tool>` under
`tool_permissions.tools`. (Requires Zed v0.224.0 or later.)

### opencode

opencode reads MCP servers from `opencode.json` (project root or `~/.config/opencode/`).
It supports both a `remote` (HTTP) and a `local` (stdio) server type. For `remote`, add the
`x-mcp-workspace-root` header (opencode's `headers` field) set to the project directory:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "mdev": {
      "type": "remote",
      "url": "http://localhost:9999/mcp",
      "enabled": true
    }
  }
}
```

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "mdev": {
      "type": "local",
      "command": ["/absolute/path/to/mcp-server/target/release/mcp-server", "stdio"],
      "enabled": true
    }
  }
}
```

**Permissions.** opencode exposes MCP tools as `<server>_<tool>` (e.g. `mdev_read_file`) and
gates them with the top-level `permission` block. Each entry is `"allow"`, `"ask"`, or
`"deny"`, and keys accept glob patterns — so one `mdev_*` entry covers the whole server:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "permission": {
    "mdev_*": "allow"
  }
}
```

More specific keys win over wildcard patterns, so you can still carve out individual tools
(e.g. adding `"mdev_write_file": "ask"`) on top of the blanket entry.
