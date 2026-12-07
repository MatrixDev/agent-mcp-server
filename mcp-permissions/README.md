# mcp-permissions

File system permissions for the MCP server, configured with two rules files:

- `~/.mcp_rules`: user rules
- `./.mcp_rules`: project rules, in the workspace root

Both files are read again on every `Permissions::load`, which should be called once per tool call. A missing `~/.mcp_rules` is created with the defaults from `src/permissions/default_user_rules.txt`, an existing one is never changed.

## Format

One rule per line. Empty lines and lines starting with `#` are skipped.

```
{+|-|!-}{r|w}:{path_glob}
```

| Prefix | Meaning                                                      |
|--------|--------------------------------------------------------------|
| `+`    | allow                                                        |
| `-`    | deny                                                         |
| `!-`   | global deny, checked before everything else (user file only) |

- `r` read, `w` write
- write implies read: `+w` also allows reading, `-r` also denies writing
- `~` is the home directory, relative paths start from the workspace root
- `dir/**` also matches `dir` itself

`@project:{path}` starts a section in the user file. Rules after it, up to the next `@project:`, apply only when the workspace root is exactly `{path}`. The path must start with `/` or `~`. Repeated sections for the same path are merged.

```
# global rules
!-r:~/.ssh/**
-w:./**/*.lock

@project:~/Projects/pets/agent-mcp-server
+r:../shared/**
```

## Evaluation

1. Writing to any `.mcp_rules` file is denied.
2. `!-` rules from the user file deny.
3. Reading the active rules files is allowed.
4. First matching rule wins, in this order:
   1. `@project:` section of the user file for the current workspace
   2. project file
   3. rest of the user file
5. Nothing matched: denied.

## Errors

- Invalid user file: loading fails, so all access is denied.
- Invalid project file: the whole file is ignored, with a warning.
- Project file allow rules that reach outside the workspace are ignored, with a warning.
- `!-` and `@project:` are not valid in the project file.
