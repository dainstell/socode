//! The choices a warm Claude Code process takes over its control channel,
//! so changing them between turns keeps the process instead of starting a
//! new one: the model (`set_model`), effort and Fast mode
//! (`apply_flag_settings`, Claude Code 2.1.50 and later) and the permission
//! mode (`set_permission_mode`).
//!
//! What only a launch can set stays in the warm process's key: read-only
//! access narrows the tools, full access allows bypassing permissions, and
//! an effort level is either passed at launch or not at all. A Claude Code
//! that refuses or never answers one of these requests is remembered, and
//! its processes go back to restarting on every change.
use super::*;
use std::collections::HashSet;
use std::sync::OnceLock;

/// How long a warm process has to answer its option changes before it is
/// replaced by a fresh one.
pub(super) const ANSWER_TIMEOUT: Duration = Duration::from_secs(4);

/// What a warm Claude Code process runs with, as far as a control request
/// can change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LiveOptions {
    model: Option<String>,
    permission_mode: &'static str,
    effort: Option<String>,
    ultracode: bool,
    fast: bool,
}

impl LiveOptions {
    /// The options `request`'s turn wants, when its process can take them
    /// live.
    pub(super) fn of(request: &Request) -> Option<Self> {
        if !applies(request) {
            return None;
        }
        let settings = &request.settings;
        let (effort, ultracode) = claude_effort(settings, request.model.as_deref());
        Some(Self {
            model: claude_model(request),
            permission_mode: claude_permission_mode(settings),
            effort,
            ultracode,
            fast: settings.fast,
        })
    }

    /// The control requests that turn a process running `self` into one
    /// running `to`, in the order they must go: the model first, since the
    /// effort a model takes depends on it.
    pub(super) fn requests(&self, to: &Self) -> Vec<Value> {
        let mut requests = Vec::new();
        if self.model != to.model {
            // No model goes back to Claude Code's default.
            let mut request = json!({"subtype": "set_model"});
            if let Some(model) = &to.model {
                request["model"] = model.as_str().into();
            }
            requests.push(request);
        }
        let mut flags = serde_json::Map::new();
        if self.effort != to.effort {
            if let Some(effort) = &to.effort {
                flags.insert("effortLevel".into(), effort.as_str().into());
            }
        }
        if self.ultracode != to.ultracode {
            flags.insert("ultracode".into(), to.ultracode.into());
        }
        if self.fast != to.fast {
            flags.insert("fastMode".into(), to.fast.into());
        }
        if !flags.is_empty() {
            requests.push(json!({"subtype": "apply_flag_settings", "settings": flags}));
        }
        if self.permission_mode != to.permission_mode {
            requests.push(json!({"subtype": "set_permission_mode", "mode": to.permission_mode}));
        }
        requests
    }
}

/// Claude Code binaries that refused a live option change or never answered
/// one, for the rest of this run.
fn refused() -> &'static Mutex<HashSet<PathBuf>> {
    static REFUSED: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    REFUSED.get_or_init(Default::default)
}

/// Whether `request`'s process can take its options live.
fn applies(request: &Request) -> bool {
    request.kind == Kind::Claude
        && !request.settings.text_only
        && !refused()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&request.binary)
}

/// Remember that this Claude Code cannot change options live.
pub(super) fn refuse(binary: &Path) {
    refused()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(binary.to_path_buf());
}

/// Whether a failed option change says the CLI lacks the request, rather
/// than that it turned this value down (an unknown model, say).
pub(super) fn unsupported(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("unsupported") || error.contains("unknown") || error.contains("not supported")
}

/// Takes the live options out of the settings a warm process is keyed by,
/// leaving what only a launch decides. Returns that launch shape, which the
/// key carries instead; `Value::Null` when the options are not live.
pub(super) fn launch_shape(
    request: &Request,
    settings: &mut Settings,
    model: &mut Option<String>,
) -> Value {
    if !applies(request) {
        return Value::Null;
    }
    let (effort, _) = claude_effort(&request.settings, request.model.as_deref());
    *model = None;
    settings.model = None;
    settings.model_settings.remove("context");
    settings.effort = None;
    settings.fast = false;
    settings.plan = false;
    settings.access = match settings.access {
        AccessMode::ReadOnly => AccessMode::ReadOnly,
        AccessMode::FullAccess => AccessMode::FullAccess,
        _ => AccessMode::Supervised,
    };
    json!({"effort": effort.is_some()})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude(model: Option<&str>, settings: Settings) -> Request {
        Request {
            kind: Kind::Claude,
            binary: PathBuf::from("/live-options-test/claude"),
            cwd: PathBuf::from("/project"),
            prompt: String::new(),
            provider_id: Some("session".into()),
            model: model.map(Into::into),
            settings,
        }
    }

    #[test]
    fn changes_go_out_model_first_and_only_for_what_differs() {
        let from = LiveOptions::of(&claude(Some("claude-opus-5-5"), Settings::default())).unwrap();
        assert!(from.requests(&from).is_empty());
        let to = LiveOptions::of(&claude(
            Some("claude-sonnet-5-5"),
            Settings {
                effort: Some("high".into()),
                fast: true,
                plan: true,
                ..Settings::default()
            },
        ))
        .unwrap();
        assert_eq!(
            from.requests(&to),
            vec![
                json!({"subtype":"set_model","model":"claude-sonnet-5-5"}),
                json!({"subtype":"apply_flag_settings","settings":{"effortLevel":"high","fastMode":true}}),
                json!({"subtype":"set_permission_mode","mode":"plan"}),
            ]
        );
        // Back to the default model: no model named.
        let default = LiveOptions::of(&claude(None, Settings::default())).unwrap();
        assert_eq!(
            from.requests(&default),
            vec![json!({"subtype":"set_model"})]
        );
    }

    #[test]
    fn the_long_context_suffix_and_ultracode_travel_live() {
        let mut settings = Settings::default();
        let from = LiveOptions::of(&claude(Some("claude-opus-5-5"), settings.clone())).unwrap();
        settings
            .model_settings
            .insert("context".into(), "1m".into());
        settings.effort = Some("ultracode".into());
        let to = LiveOptions::of(&claude(Some("claude-opus-5-5"), settings)).unwrap();
        assert_eq!(
            from.requests(&to),
            vec![
                json!({"subtype":"set_model","model":"claude-opus-5-5[1m]"}),
                json!({"subtype":"apply_flag_settings","settings":{"effortLevel":"xhigh","ultracode":true}}),
            ]
        );
    }

    #[test]
    fn the_key_keeps_only_what_a_launch_decides() {
        let shape = |model: Option<&str>, settings: Settings| {
            let request = claude(model, settings);
            let mut settings = request.settings.clone();
            let mut model = request.model.clone();
            let shape = launch_shape(&request, &mut settings, &mut model);
            json!([model, settings, shape])
        };
        let base = shape(
            Some("claude-opus-5-5"),
            Settings {
                effort: Some("high".into()),
                ..Settings::default()
            },
        );
        // Live: model, level, Fast mode, plan, and the asking modes.
        for (model, settings) in [
            (
                Some("claude-sonnet-5-5"),
                Settings {
                    effort: Some("low".into()),
                    ..Settings::default()
                },
            ),
            (
                Some("claude-opus-5-5"),
                Settings {
                    effort: Some("high".into()),
                    fast: true,
                    plan: true,
                    ..Settings::default()
                },
            ),
            (
                Some("claude-opus-5-5"),
                Settings {
                    effort: Some("high".into()),
                    access: AccessMode::Auto,
                    ..Settings::default()
                },
            ),
            (
                Some("claude-opus-5-5"),
                Settings {
                    effort: Some("high".into()),
                    access: AccessMode::AutoAcceptEdits,
                    ..Settings::default()
                },
            ),
        ] {
            assert_eq!(shape(model, settings), base);
        }
        // Launch-only: an effort level or none, read-only and full access.
        for settings in [
            Settings::default(),
            Settings {
                effort: Some("ultrathink".into()),
                ..Settings::default()
            },
            Settings {
                effort: Some("high".into()),
                access: AccessMode::ReadOnly,
                ..Settings::default()
            },
            Settings {
                effort: Some("high".into()),
                access: AccessMode::FullAccess,
                ..Settings::default()
            },
        ] {
            assert_ne!(shape(Some("claude-opus-5-5"), settings), base);
        }
    }

    #[test]
    fn a_refusing_binary_and_other_providers_keep_their_whole_launch_in_the_key() {
        let mut request = claude(Some("claude-opus-5-5"), Settings::default());
        request.binary = PathBuf::from("/live-options-test/refusing-claude");
        assert!(LiveOptions::of(&request).is_some());
        refuse(&request.binary);
        assert!(LiveOptions::of(&request).is_none());
        let (mut settings, mut model) = (request.settings.clone(), request.model.clone());
        assert_eq!(
            launch_shape(&request, &mut settings, &mut model),
            Value::Null
        );
        assert_eq!(model.as_deref(), Some("claude-opus-5-5"));
        let codex = Request {
            kind: Kind::Codex,
            ..claude(Some("gpt"), Settings::default())
        };
        assert!(LiveOptions::of(&codex).is_none());
    }

    #[test]
    fn only_a_missing_request_counts_as_unsupported() {
        assert!(unsupported(
            "Unsupported control request subtype: apply_flag_settings"
        ));
        assert!(unsupported("Unknown request"));
        assert!(!unsupported("Model claude-nope is not available"));
    }
}
