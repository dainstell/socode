//! PerformancePage: how many agents stay ready between turns, and for how
//! long. A warm agent answers a follow-up at once; a cold one starts the
//! agent CLI again, connects its MCP servers and loads the conversation.
use crate::settings::SettingsView;
use gpui::{AnyElement, Context, SharedString};

/// "Keep idle agents ready": (agents, value, label). The provider pool
/// keeps at most `socode_core`'s 20.
pub(crate) const IDLE_AGENT_CHOICES: [(u32, &str, &str); 7] = [
    (0, "0", "None"),
    (1, "1", "1"),
    (2, "2", "2"),
    (3, "3", "3"),
    (5, "5", "5"),
    (10, "10", "10"),
    (20, "20", "20"),
];

/// "Stop idle agents after": (minutes, value, label); 0 is never.
pub(crate) const IDLE_TIMEOUT_CHOICES: [(u32, &str, &str); 8] = [
    (15, "15", "15 minutes"),
    (30, "30", "30 minutes"),
    (60, "60", "1 hour"),
    (120, "120", "2 hours"),
    (240, "240", "4 hours"),
    (480, "480", "8 hours"),
    (1440, "1440", "24 hours"),
    (0, "0", "Never"),
];

/// "None", "1 agent", "5 agents".
pub(crate) fn idle_agents_label(agents: u32) -> String {
    match agents {
        0 => "None".into(),
        1 => "1 agent".into(),
        n => format!("{n} agents"),
    }
}

/// "Never", "15 minutes", "1 hour", "24 hours", "90 minutes".
pub(crate) fn idle_timeout_label(minutes: u32) -> String {
    match minutes {
        0 => "Never".into(),
        60 => "1 hour".into(),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} minutes"),
    }
}

/// A menu's options, with a saved value the list lacks (a hand-edited
/// preference, say) added where it sorts, so the menu still shows it.
fn options(
    choices: &[(u32, &str, &str)],
    current: u32,
    label: fn(u32) -> String,
) -> Vec<(String, SharedString, Option<AnyElement>)> {
    let mut values: Vec<(u32, String)> = choices
        .iter()
        .map(|&(value, _, text)| (value, text.to_owned()))
        .collect();
    if !values.iter().any(|(value, _)| *value == current) {
        values.push((current, label(current)));
        // "Never" (0) stays last.
        values.sort_by_key(|(value, _)| if *value == 0 { u32::MAX } else { *value });
    }
    values
        .into_iter()
        .map(|(value, text)| (value.to_string(), text.into(), None))
        .collect()
}

impl SettingsView {
    pub(super) fn performance_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.prefs.clone();
        let agents = vec![
            self.row(
                Some("idle-agents"),
                true,
                "Keep idle agents ready",
                Some("How many agents keep running between turns, across conversations, so a follow-up starts at once instead of launching the agent again, connecting its MCP servers and loading the conversation. The conversations on screen stay ready first. Each one uses memory; None starts a new agent for every turn.".into()),
                vec![self.select(
                    "idle-agents",
                    "Keep idle agents ready",
                    &p.idle_agents.to_string(),
                    options(&IDLE_AGENT_CHOICES, p.idle_agents, idle_agents_label),
                    Some(150.),
                    cx,
                    |this, value, cx| {
                        if let Ok(agents) = value.parse() {
                            this.update(cx, |p| p.idle_agents = agents);
                        }
                    },
                )],
            ),
            self.row(
                Some("idle-agent-timeout"),
                false,
                "Stop idle agents after",
                Some("How long an idle agent waits for its conversation's next turn. Longer keeps the first reply after a break fast; Never keeps it until the limit above, a project sleep or quitting SOCode.".into()),
                vec![self.select(
                    "idle-agent-timeout",
                    "Stop idle agents after",
                    &p.idle_agent_minutes.to_string(),
                    options(&IDLE_TIMEOUT_CHOICES, p.idle_agent_minutes, idle_timeout_label),
                    Some(150.),
                    cx,
                    |this, value, cx| {
                        if let Ok(minutes) = value.parse() {
                            this.update(cx, |p| p.idle_agent_minutes = minutes);
                        }
                    },
                )],
            ),
        ];
        vec![self.group(
            Some("performance-agents"),
            true,
            "Agents",
            Some("Changing a Claude Code session's model, effort, Fast mode or plan mode keeps its agent ready. Switching to read-only or full access starts a new one.".into()),
            None,
            agents,
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_read_as_durations_and_counts() {
        assert_eq!(idle_timeout_label(0), "Never");
        assert_eq!(idle_timeout_label(45), "45 minutes");
        assert_eq!(idle_timeout_label(60), "1 hour");
        assert_eq!(idle_timeout_label(1440), "24 hours");
        assert_eq!(idle_agents_label(1), "1 agent");
        assert_eq!(idle_agents_label(4), "4 agents");
    }

    #[test]
    fn a_saved_value_the_menu_lacks_is_still_offered_in_order() {
        let values = |current| -> Vec<String> {
            options(&IDLE_TIMEOUT_CHOICES, current, idle_timeout_label)
                .into_iter()
                .map(|(value, ..)| value)
                .collect()
        };
        assert_eq!(values(30).len(), IDLE_TIMEOUT_CHOICES.len());
        let odd = values(45);
        assert_eq!(&odd[1..3], ["30", "45"]);
        assert_eq!(
            odd.last().map(String::as_str),
            Some("0"),
            "Never stays last"
        );
    }

    #[test]
    fn the_menus_offer_the_defaults() {
        let defaults = crate::settings::Preferences::fresh_install();
        assert!(
            IDLE_AGENT_CHOICES
                .iter()
                .any(|c| c.0 == defaults.idle_agents)
        );
        assert!(
            IDLE_TIMEOUT_CHOICES
                .iter()
                .any(|c| c.0 == defaults.idle_agent_minutes)
        );
        assert!(
            IDLE_AGENT_CHOICES
                .iter()
                .all(|c| c.0 as usize <= socode_core::provider::MAX_IDLE_AGENTS),
            "the pool keeps them all"
        );
    }
}
