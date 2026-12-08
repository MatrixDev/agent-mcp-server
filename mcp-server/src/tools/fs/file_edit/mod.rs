#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::num::NonZeroUsize;

use mcp_permissions::PermissionsGroup;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

use crate::context::McpAgentContext;
use crate::helpers::errors::McpResult;
use crate::{mcp_internal_bail, mcp_internal_error};

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FileEdit {
    /// 1-based line where old_text starts, exactly as shown by read_file before this call.
    /// For insertion, the line new_text is put before (line count + 1 appends to the end).
    #[serde(alias = "start_line", alias = "line_number")]
    line: NonZeroUsize,
    /// whole lines expected at `line`, compared ignoring trailing whitespace.
    /// Empty to insert new_text without removing anything.
    old_text: String,
    /// lines put in place of old_text, empty to delete them
    new_text: String,
}

////////////////////////////////////////////////////////////////////////////////
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FileEditTool {
    /// path to file being modified
    path: String,
    /// edits applied together in one write, all referring to the file as it is before this call
    edits: Vec<FileEdit>,
}

struct Context<'a> {
    lines: Vec<&'a str>,
    errors: Vec<String>,
    /// number and 0-based start of the previously applied edit, which is right below
    last_edit: Option<(usize, usize)>,
}

impl FileEditTool {
    ////////////////////////////////////////////////////////////////////////////////
    pub async fn handle(self, context: &McpAgentContext) -> McpResult<String> {
        let path = context.resolve_path(&self.path).await?;
        context.check_permissions(PermissionsGroup::FsWrite, &path).await?;

        let Ok(contents) = tokio::fs::read_to_string(&path).await else {
            mcp_internal_bail!("failed to read a file: {}", path.display());
        };

        let new_contents = Self::patch(&contents, &self.edits)
            .map_err(|message| mcp_internal_error!("no edits applied: {message}"))?;

        if let Err(e) = tokio::fs::write(&path, new_contents).await {
            mcp_internal_bail!("failed to write a file {path:?}: {e}")
        }
        Ok(format!("updated {}", path.display()))
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn patch<'a>(contents: &'a str, edits: &'a [FileEdit]) -> Result<String, String> {
        if edits.is_empty() {
            return Err("edits must not be empty".to_string());
        }

        let mut context = Context {
            lines: contents.lines().collect(),
            errors: vec![],
            last_edit: None,
        };

        let mut edits = (1..).zip(edits).collect::<Vec<_>>();
        edits.sort_by_key(|(_, edit)| Reverse(edit.line.get()));

        for &(number, edit) in edits.iter() {
            Self::apply_edit(&mut context, number, edit);
        }

        if !context.errors.is_empty() {
            return Err(context.errors.join("\n\n"));
        }
        Ok(Self::join_lines(contents, &context.lines))
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// expects every edit below this one to be applied already, so line numbers above are unchanged
    fn apply_edit<'a>(context: &mut Context<'a>, number: usize, edit: &'a FileEdit) {
        let edit_line = edit.line.get();
        let old_range = edit_line - 1..edit_line - 1 + edit.old_text.lines().count();

        if let Some((below_number, below_start)) = context.last_edit.replace((number, old_range.start))
            && old_range.end >= below_start
        {
            return context.errors.push(format!(
                "edit #{number} (line {edit_line}) overlaps or touches edit #{below_number} (line {})",
                below_start + 1,
            ));
        }

        let Some(replaceable) = context.lines.get(old_range.clone()) else {
            return context.errors.push(format!(
                "edit #{number} (line {edit_line}) is out of bounds, file has {} lines",
                context.lines.len(),
            ));
        };

        let expected = edit.old_text.lines().map(str::trim_end);
        if !expected.eq(replaceable.iter().copied().map(str::trim_end)) {
            let found = replaceable.join("\n");
            return context.errors.push(format!(
                "edit #{number} (line {edit_line}) doesn't match, found:\n{found}"
            ));
        }

        if context.errors.is_empty() {
            context.lines.splice(old_range, edit.new_text.lines());
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// keeps original line endings and trailing newline (or lack of one)
    fn join_lines(original: &str, lines: &[&str]) -> String {
        if lines.is_empty() {
            return String::new();
        }

        let newline = if original.contains("\r\n") { "\r\n" } else { "\n" };
        let mut result = lines.join(newline);
        if original.is_empty() || original.ends_with('\n') {
            result.push_str(newline);
        }
        result
    }
}
