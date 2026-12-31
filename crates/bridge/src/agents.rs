//! How to connect AI tools to the MCP server: what the settings show and copy.

use std::path::{Path, PathBuf};

const INSTALLED: &str = "/Applications/AudioNotes.app/Contents/Helpers/audionotes-mcp";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGuide {
    pub id: String,
    pub name: String,
    pub steps: Vec<GuideStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GuideStep {
    pub text: String,
    pub snippet: Option<Snippet>,
}

/// Text to copy.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Snippet {
    /// What it is: `命令`, `配置` or `路径`.
    pub kind: String,
    pub text: String,
}

/// Instructions for each AI tool, in display order. The last one is for tools
/// that are not listed.
#[uniffi::export]
pub fn agent_guides() -> Vec<AgentGuide> {
    guides(&server_path())
}

/// The server inside the running app, wherever that is. A debug build has
/// none, so it shows the usual place.
fn server_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| helper_of(&exe))
        .and_then(|p| p.to_str().map(String::from))
        .unwrap_or_else(|| INSTALLED.into())
}

fn helper_of(exe: &Path) -> Option<PathBuf> {
    let path = exe.parent()?.parent()?.join("Helpers/audionotes-mcp");
    path.is_file().then_some(path)
}

fn guides(path: &str) -> Vec<AgentGuide> {
    let sh = shell_quoted(path);
    // JSON strings are also valid TOML strings.
    let quoted = serde_json::Value::from(path).to_string();
    let command = format!(r#""command": {quoted}"#);
    let typed = [r#""type": "stdio""#, &command, r#""args": []"#];
    const ADD: &str = "在终端里运行，对所有项目生效：";
    const MERGE: &str = "加入下面的内容。文件里已经有 mcpServers 时，只加 audionotes 这一项：";

    vec![
        guide(
            "claude-code",
            "Claude Code",
            vec![
                run(
                    ADD,
                    format!("claude mcp add --scope user audionotes -- {sh}"),
                ),
                run(
                    "检查有没有接好，正常时显示 Connected：",
                    "claude mcp get audionotes",
                ),
            ],
        ),
        guide(
            "claude-desktop",
            "Claude 桌面版",
            vec![
                say(
                    "打开 Claude 的“设置 › Developer”，点 Edit Config，打开配置文件 claude_desktop_config.json。",
                ),
                config(MERGE, json("mcpServers", &[&command])),
                say("保存后完全退出 Claude，再重新打开。"),
            ],
        ),
        guide(
            "codex",
            "Codex",
            vec![
                run(
                    "在终端里运行。Codex CLI、IDE 扩展和 ChatGPT 桌面版共用这份配置：",
                    format!("codex mcp add audionotes -- {sh}"),
                ),
                run("检查列表里有没有 audionotes：", "codex mcp list"),
                config(
                    "没有安装命令行版时，不用做前两步，把下面的内容加到 ~/.codex/config.toml：",
                    format!("[mcp_servers.audionotes]\ncommand = {quoted}"),
                ),
            ],
        ),
        guide(
            "cursor",
            "Cursor",
            vec![
                say("打开 ~/.cursor/mcp.json，没有就新建一个。"),
                config(MERGE, json("mcpServers", &typed)),
            ],
        ),
        guide(
            "copilot",
            "VS Code / Copilot",
            vec![
                say(
                    "打开 ~/.copilot/mcp-config.json，没有就新建一个。VS Code 里的 Copilot 和 Copilot CLI 共用它。",
                ),
                config(
                    MERGE,
                    json(
                        "mcpServers",
                        &[typed[0], typed[1], typed[2], r#""tools": ["*"]"#],
                    ),
                ),
            ],
        ),
        guide(
            "antigravity",
            "Antigravity CLI",
            vec![
                run(ADD, format!("agy mcp add audionotes {sh}")),
                run(
                    "检查列表里有没有 audionotes（enabled 只表示已启用，不代表已连上）：",
                    "agy mcp list",
                ),
            ],
        ),
        guide(
            "opencode",
            "opencode",
            vec![
                run(ADD, format!("opencode mcp add --global audionotes -- {sh}")),
                run(
                    "检查有没有接好，正常时显示 connected。第一次可能还没连上，稍等再运行一次：",
                    "opencode mcp list",
                ),
            ],
        ),
        guide(
            "pi",
            "pi",
            vec![
                run(ADD, format!("pi mcp add audionotes -- {sh}")),
                run(
                    "检查有没有接好，正常时显示 connected, 4 tools：",
                    "pi mcp list",
                ),
            ],
        ),
        guide(
            "zed",
            "Zed",
            vec![
                config(
                    "把下面的内容加到 ~/.config/zed/settings.json。文件里已经有 context_servers 时，只加 audionotes 这一项：",
                    json(
                        "context_servers",
                        &[&command, r#""args": []"#, r#""env": {}"#],
                    ),
                ),
                say(
                    "在 Zed 的“Settings › AI › MCP Servers”里检查，audionotes 旁边是绿点就接好了。",
                ),
            ],
        ),
        guide(
            "other",
            "其他工具",
            vec![
                step(
                    "在工具的 MCP 设置里添加一个 stdio（本地命令）类型的服务，命令填下面的路径，不需要参数：",
                    "路径",
                    path,
                ),
                config(
                    "用 JSON 配置的工具大多是这种格式：",
                    json("mcpServers", &[&command]),
                ),
            ],
        ),
    ]
}

fn guide(id: &str, name: &str, steps: Vec<GuideStep>) -> AgentGuide {
    AgentGuide {
        id: id.into(),
        name: name.into(),
        steps,
    }
}

fn say(text: &str) -> GuideStep {
    GuideStep {
        text: text.into(),
        snippet: None,
    }
}

fn run(text: &str, command: impl Into<String>) -> GuideStep {
    step(text, "命令", command)
}

fn config(text: &str, config: String) -> GuideStep {
    step(text, "配置", config)
}

fn step(text: &str, kind: &str, snippet: impl Into<String>) -> GuideStep {
    GuideStep {
        text: text.into(),
        snippet: Some(Snippet {
            kind: kind.into(),
            text: snippet.into(),
        }),
    }
}

/// A whole configuration file with this server in the object `key`.
fn json(key: &str, fields: &[&str]) -> String {
    let fields = fields.join(",\n      ");
    format!("{{\n  \"{key}\": {{\n    \"audionotes\": {{\n      {fields}\n    }}\n  }}\n}}")
}

fn shell_quoted(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    if path.chars().all(plain) {
        path.into()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippets(path: &str, kind: &str) -> Vec<(String, String)> {
        guides(path)
            .into_iter()
            .flat_map(|g| g.steps.into_iter().map(move |s| (g.id.clone(), s)))
            .filter_map(|(id, s)| Some((id, s.snippet?)))
            .filter(|(_, s)| s.kind == kind)
            .map(|(id, s)| (id, s.text))
            .collect()
    }

    #[test]
    fn json_snippets_are_valid_and_name_the_server() {
        let path = r#"/Users/a b/My "Apps"/audionotes-mcp"#;
        let mut seen = 0;
        for (id, text) in snippets(path, "配置") {
            if id == "codex" {
                continue; // TOML
            }
            let json: serde_json::Value = serde_json::from_str(&text).expect(&id);
            let key = if id == "zed" {
                "context_servers"
            } else {
                "mcpServers"
            };
            assert_eq!(json[key]["audionotes"]["command"], path, "{id}");
            seen += 1;
        }
        assert_eq!(seen, 5);
    }

    #[test]
    fn commands_quote_only_what_needs_it() {
        let add = |path: &str| snippets(path, "命令")[0].1.clone();
        assert_eq!(
            add(INSTALLED),
            format!("claude mcp add --scope user audionotes -- {INSTALLED}")
        );
        assert!(add("/a b/it's").ends_with(r"-- '/a b/it'\''s'"));
    }

    #[test]
    fn every_tool_has_something_to_copy() {
        let all = guides(INSTALLED);
        for g in &all {
            assert!(
                g.steps
                    .iter()
                    .filter_map(|s| s.snippet.as_ref())
                    .any(|s| s.text.contains(INSTALLED)),
                "{}",
                g.id
            );
        }
        let mut ids: Vec<_> = all.iter().map(|g| &g.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
    }

    #[test]
    fn finds_the_server_of_the_running_app() {
        let dir = tempfile::tempdir().unwrap();
        let contents = dir.path().join("AudioNotes.app/Contents");
        let exe = contents.join("MacOS/audio-notes");
        assert_eq!(helper_of(&exe), None);
        std::fs::create_dir_all(contents.join("Helpers")).unwrap();
        let helper = contents.join("Helpers/audionotes-mcp");
        std::fs::write(&helper, "").unwrap();
        assert_eq!(helper_of(&exe), Some(helper));
    }
}
