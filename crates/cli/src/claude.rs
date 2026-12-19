//! Reviews written by Claude, through the Claude Code command (`claude`) and
//! whatever account it is signed in with. One request per review, with no
//! tools: Claude gets the facts and returns the review, nothing else.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use cs2_coach::{Depth, Review};
use serde_json::Value;

/// Model names `claude --model` takes, in the order to offer them; anything
/// else passed as a model is a local one.
pub const ALIASES: [&str; 4] = ["sonnet", "opus", "fable", "haiku"];
/// The model used when none is named: strong enough for a full review, and
/// lighter on a subscription's limits than Opus.
pub const DEFAULT_MODEL: &str = "sonnet";
/// Reference knowledge beyond this many bytes is cut off, to leave room for the match.
const MAX_KNOWLEDGE_BYTES: usize = 200_000;

pub fn is_model(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ALIASES.contains(&name.as_str()) || name.starts_with("claude-")
}

/// The `claude` command: `CS2A_CLAUDE` if set, else the first one on `PATH`
/// or in the places it is usually installed (a desktop session's `PATH`
/// often lacks `~/.local/bin`).
pub fn program() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CS2A_CLAUDE") {
        return Some(PathBuf::from(path));
    }
    let on_path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    let usual = [dirs::home_dir().map(|h| h.join(".local/bin")), Some("/usr/local/bin".into()), Some("/usr/bin".into())];
    on_path.into_iter().chain(usual.into_iter().flatten()).map(|dir| dir.join("claude")).find(|p| p.is_file())
}

/// Every `.md` and `.txt` file in `dir`, in name order, as one text: coaching
/// knowledge Claude reads next to the match. `None` if there is none.
pub fn knowledge(dir: &Path) -> Option<String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "md" || e == "txt"))
        .collect();
    files.sort();
    let mut out = String::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        out.push_str(&format!("## {name}\n\n{}\n\n", text.trim()));
    }
    if out.len() > MAX_KNOWLEDGE_BYTES {
        let mut end = MAX_KNOWLEDGE_BYTES;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push_str("\n\n(The rest of the reference knowledge was cut off for length.)");
    }
    (!out.trim().is_empty()).then_some(out)
}

/// A full review of `facts` by `model`. Blocks until Claude has answered,
/// which usually takes under a minute.
pub fn review(model: &str, facts: &Value, knowledge: Option<&str>) -> Result<Review> {
    let program = program().context(
        "the Claude Code command (`claude`) isn't installed; get it from https://claude.com/claude-code \
         and sign in with `claude auth login`, or pass a local model with --model",
    )?;
    review_with(&program, model, facts, knowledge)
}

fn review_with(program: &Path, model: &str, facts: &Value, knowledge: Option<&str>) -> Result<Review> {
    // The message goes in on stdin: reference knowledge can be longer than a
    // command-line argument may be.
    let mut message = String::new();
    if let Some(knowledge) = knowledge {
        message.push_str(
            "Reference knowledge about the game. Use it to explain what you see and to choose \
             advice; it does not change the facts of this match.\n\n",
        );
        message.push_str(knowledge);
        message.push_str("\n\n");
    }
    message.push_str("Facts:\n");
    message.push_str(&serde_json::to_string_pretty(facts)?);

    let mut child = Command::new(program)
        .arg("--print")
        .args(["--model", model])
        .args(["--output-format", "json"])
        .args(["--json-schema", &cs2_coach::schema(Depth::Full).to_string()])
        .args(["--system-prompt", cs2_coach::instructions(Depth::Full)])
        // No tools, no MCP servers, none of the user's own Claude Code setup
        // (CLAUDE.md, hooks, plugins, skills): only the request.
        .args(["--tools", ""])
        .args(["--strict-mcp-config", "--safe-mode", "--disable-slash-commands", "--no-session-persistence"])
        .args(["--permission-prompts", "none"])
        // Somewhere without project files to pick up.
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting {}", program.display()))?;
    let mut stdin = child.stdin.take().context("no pipe to claude")?;
    let writer = std::thread::spawn(move || stdin.write_all(message.as_bytes()));
    let output = child.wait_with_output().context("waiting for claude")?;
    // A failed write only matters if claude then didn't answer either.
    let _ = writer.join();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let Ok(answer) = serde_json::from_str::<Value>(stdout.trim()) else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let said = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
        bail!("claude didn't answer ({}): {}", output.status, said.chars().take(500).collect::<String>());
    };
    if answer["is_error"].as_bool() == Some(true) {
        bail!("Claude couldn't write the review: {}", answer["result"].as_str().unwrap_or("no reason given"));
    }
    // With a schema the answer is in `structured_output`; older versions put it in the text.
    let review = match &answer["structured_output"] {
        Value::Null => serde_json::from_str(answer["result"].as_str().unwrap_or_default()),
        structured => serde_json::from_value(structured.clone()),
    };
    review.context("Claude's answer wasn't a valid review")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in for `claude` that records what it was given and prints `answer`.
    fn stub(name: &str, answer: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cs2-claude-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("claude");
        let body = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\ncat > '{0}/stdin'\ncat <<'ANSWER'\n{answer}\nANSWER\n",
            dir.display()
        );
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[test]
    fn asks_claude_without_tools_and_reads_the_structured_answer() -> Result<()> {
        let answer = r#"{"type":"result","is_error":false,"result":"done","structured_output":{
            "summary":"Close loss.","focus":[{"area":"positioning","title":"Alone on B","rounds":[7,11],
            "evidence":"Untraded in rounds 7 and 11.","advice":"Wait for a teammate."}],
            "strengths":["Fast to damage."],"rewatch":[{"round":11,"time":"0:35","why":"The peek."}],
            "plan":["Play with a teammate on B."]}}"#;
        let program = stub("ok", answer);
        let facts = serde_json::json!({ "match": { "map": "Mirage" } });
        let review = review_with(&program, "opus", &facts, Some("Trade your teammates."))?;
        assert_eq!(review.focus[0].rounds, [7, 11]);
        assert_eq!((review.rewatch[0].round, review.plan.len()), (11, 1));

        let dir = program.parent().unwrap();
        let args = std::fs::read_to_string(dir.join("args"))?;
        let args: Vec<&str> = args.lines().collect();
        let after = |flag: &str| args.iter().position(|a| *a == flag).map(|i| args[i + 1]);
        assert_eq!(after("--model"), Some("opus"));
        assert_eq!(after("--tools"), Some(""), "no tools");
        assert!(args.contains(&"--print") && args.contains(&"--safe-mode") && args.contains(&"--strict-mcp-config"));
        let stdin = std::fs::read_to_string(dir.join("stdin"))?;
        assert!(stdin.contains("Trade your teammates.") && stdin.contains("\"map\": \"Mirage\""));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn reports_why_claude_failed() {
        let program = stub("error", r#"{"type":"result","is_error":true,"result":"Failed to authenticate: run `claude auth login`"}"#);
        let error = review_with(&program, "sonnet", &Value::Null, None).unwrap_err();
        assert!(format!("{error:#}").contains("claude auth login"), "{error:#}");
        std::fs::remove_dir_all(program.parent().unwrap()).unwrap();

        let program = stub("garbage", "not json");
        assert!(format!("{:#}", review_with(&program, "sonnet", &Value::Null, None).unwrap_err()).contains("not json"));
        std::fs::remove_dir_all(program.parent().unwrap()).unwrap();
    }

    #[test]
    fn knows_claude_models_from_local_ones() {
        assert!(is_model("sonnet") && is_model("Opus") && is_model("claude-sonnet-5-5"));
        assert!(!is_model("gemma-12b") && !is_model("/models/some.gguf"));
    }

    #[test]
    fn gathers_knowledge_files_in_order() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-knowledge-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        assert_eq!(knowledge(&dir), None);
        std::fs::write(dir.join("b-utility.md"), "Flash before you peek.")?;
        std::fs::write(dir.join("a-trading.md"), "Stay within a trade's reach.\n")?;
        std::fs::write(dir.join("notes.json"), "{}")?;
        let text = knowledge(&dir).expect("knowledge");
        assert!(text.find("a-trading.md").unwrap() < text.find("b-utility.md").unwrap());
        assert!(text.contains("Flash before you peek.") && !text.contains("notes.json"));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
