//! A Claude Workflow run is one background task to the stream, while its
//! agents run inside it. The run's transcript folder tells them apart:
//! `journal.jsonl` logs each agent's start and result, and every agent keeps
//! `agent-<id>.meta.json` and its own `agent-<id>.jsonl` transcript.
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The transcript folder a Workflow call's receipt names: the structured
/// result when the stream carries it, else the receipt's text line.
pub fn receipt_dir(message: &Value, output: &str) -> Option<PathBuf> {
    ["tool_use_result", "toolUseResult"]
        .iter()
        .find_map(|key| message[key]["transcriptDir"].as_str())
        .map(str::to_owned)
        .or_else(|| {
            output
                .lines()
                .find_map(|line| line.trim().strip_prefix("Transcript dir:"))
                .map(|dir| dir.trim().to_owned())
        })
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowAgent {
    pub id: String,
    /// The script's label for it, such as `analyse:3`.
    pub label: String,
    pub phase: Option<String>,
    pub state: AgentState,
    /// Unix milliseconds, from its meta file.
    pub started_at: Option<u64>,
    /// What it is doing now: its latest tool or a line of its latest text.
    pub activity: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkflowRun {
    pub agents: Vec<WorkflowAgent>,
}

impl WorkflowRun {
    pub fn done(&self) -> usize {
        (self.agents.iter())
            .filter(|agent| agent.state != AgentState::Running)
            .count()
    }

    pub fn running(&self) -> usize {
        self.agents.len() - self.done()
    }

    /// The phase of the latest agent to start.
    pub fn phase(&self) -> Option<&str> {
        self.agents.iter().rev().find_map(|a| a.phase.as_deref())
    }
}

/// The run as its folder shows it now; agents in start order.
pub fn read_run(dir: &Path) -> WorkflowRun {
    let journal = std::fs::read_to_string(dir.join("journal.jsonl")).unwrap_or_default();
    let mut run = parse_journal(&journal);
    for agent in &mut run.agents {
        let meta = dir.join(format!("agent-{}.meta.json", agent.id));
        agent.started_at = std::fs::metadata(&meta)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64);
        if agent.state == AgentState::Running {
            agent.activity = last_activity(&dir.join(format!("agent-{}.jsonl", agent.id)));
        }
    }
    run
}

fn parse_journal(journal: &str) -> WorkflowRun {
    let mut run = WorkflowRun::default();
    for line in journal.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(id) = event["agentId"].as_str() else {
            continue;
        };
        let kind = event["type"].as_str().unwrap_or("");
        let known = run.agents.iter().position(|agent| agent.id == id);
        if kind == "started" {
            if known.is_none() {
                run.agents.push(WorkflowAgent {
                    id: id.into(),
                    label: (event["label"].as_str())
                        .filter(|label| !label.is_empty())
                        .unwrap_or(id)
                        .into(),
                    phase: event["phase"].as_str().map(str::to_owned),
                    state: AgentState::Running,
                    started_at: None,
                    activity: None,
                });
            }
            continue;
        }
        // Any other event that names an agent ends it.
        if let Some(agent) = known.map(|i| &mut run.agents[i]) {
            let failed = kind.contains("error")
                || kind.contains("fail")
                || event["error"].is_string()
                || event["is_error"] == true;
            agent.state = if failed {
                AgentState::Failed
            } else {
                AgentState::Done
            };
        }
    }
    run
}

/// Only the transcript's tail is read: an agent's transcript runs to
/// megabytes, and the shelf polls it every second.
const TAIL: u64 = 64 * 1024;

fn last_activity(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let tail = String::from_utf8_lossy(&bytes);
    tail.lines().rev().find_map(activity)
}

fn activity(line: &str) -> Option<String> {
    let entry = serde_json::from_str::<Value>(line).ok()?;
    if entry["type"] != "assistant" {
        return None;
    }
    let blocks = entry["message"]["content"].as_array()?;
    blocks
        .iter()
        .rev()
        .find_map(|block| match block["type"].as_str() {
            Some("tool_use") => {
                let name = block["name"].as_str()?;
                let input = &block["input"];
                let detail = ["description", "file_path", "pattern", "command", "query"]
                    .iter()
                    .find_map(|key| input[key].as_str())
                    .and_then(|text| text.lines().next())
                    .map(str::trim)
                    .filter(|text| !text.is_empty());
                Some(match detail {
                    Some(detail) => format!("{name}: {detail}"),
                    None => name.to_owned(),
                })
            }
            Some("text") => (block["text"].as_str()?.lines())
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_owned),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_receipt_names_the_transcript_folder() {
        let structured = json!({"tool_use_result":{"transcriptDir":"/runs/wf_1"}});
        assert_eq!(
            receipt_dir(&structured, ""),
            Some(PathBuf::from("/runs/wf_1"))
        );
        let text = "Workflow launched in background. Task ID: w1\nTranscript dir: /runs/wf_2\nScript file: /s.js";
        assert_eq!(
            receipt_dir(&json!({}), text),
            Some(PathBuf::from("/runs/wf_2"))
        );
        assert_eq!(receipt_dir(&json!({}), "Done"), None);
    }

    #[test]
    fn the_journal_lists_agents_and_their_results() {
        let journal = [
            r#"{"type":"launched"}"#,
            r#"{"type":"started","agentId":"a1","label":"analyse:1","phase":"Analyse"}"#,
            r#"{"type":"started","agentId":"a2","label":"analyse:2","phase":"Analyse"}"#,
            r#"{"type":"started","agentId":"a3","label":"","phase":"Analyse"}"#,
            r#"{"type":"result","agentId":"a1","result":{}}"#,
            r#"{"type":"error","agentId":"a3","error":"boom"}"#,
            r#"{"type":"started","agentId":"m","label":"merge","phase":"Merge"}"#,
        ]
        .join("\n");
        let run = parse_journal(&journal);
        let states: Vec<_> = run
            .agents
            .iter()
            .map(|a| (a.label.as_str(), a.state))
            .collect();
        assert_eq!(
            states,
            [
                ("analyse:1", AgentState::Done),
                ("analyse:2", AgentState::Running),
                ("a3", AgentState::Failed),
                ("merge", AgentState::Running),
            ]
        );
        assert_eq!((run.done(), run.running()), (2, 2));
        assert_eq!(run.phase(), Some("Merge"));
    }

    #[test]
    fn an_agents_activity_is_its_latest_step() {
        let tool = json!({"type":"assistant","message":{"content":[
            {"type":"text","text":"Reading the dump"},
            {"type":"tool_use","name":"Read","input":{"file_path":"/tmp/a.md"}}]}});
        assert_eq!(
            activity(&tool.to_string()).as_deref(),
            Some("Read: /tmp/a.md")
        );
        let text = json!({"type":"assistant","message":{"content":[
            {"type":"text","text":"\nWriting the summary\nmore"}]}});
        assert_eq!(
            activity(&text.to_string()).as_deref(),
            Some("Writing the summary")
        );
        assert_eq!(activity(r#"{"type":"user"}"#), None);
    }
}
