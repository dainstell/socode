//! The slash/@ layer lives beside Input, so typing never rebuilds the transcript
//! or shell. Its popover keeps native text/IME focus in the composer.
use crate::{
    conversation::git_actions::GitAction,
    input,
    popover::{Anchor, AnchorSlot, Side, popover},
    theme::*,
};
use gpui::{
    App, Context, Entity, EventEmitter, Focusable, KeyBinding, MouseButton, Role, SharedString,
    Subscription, Window, actions, div, prelude::*, px,
};
use socode_core::{
    composer::{self, Token, Trigger},
    files::ProjectFile,
    skills::DiscoveredSkill,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

actions!(completion, [Accept, Dismiss, SwitchTab]);
pub(crate) fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", Accept, Some("Completion")),
        KeyBinding::new("shift-tab", SwitchTab, Some("Completion")),
        KeyBinding::new("escape", Dismiss, Some("Completion")),
    ]);
}
pub(crate) struct ModePicked(pub &'static str);
#[derive(Clone)]
struct Choice {
    label: String,
    detail: String,
    insertion: String,
    builtin: Option<&'static str>,
    mode: Option<&'static str>,
    file: bool,
    server: Option<socode_core::mcp::McpConnection>,
    /// Picking it signs in to `server` instead of mentioning it.
    sign_in: bool,
    /// The slash menu section it is listed under: "SOCode", "Project", a
    /// plugin's name. Empty for files, notes and servers.
    group: String,
    /// A provider command rather than a skill.
    command: bool,
    /// A sprint card of this tracker.
    card: Option<socode_core::integrations::Provider>,
}
/// The menus' lists: the slash menu's (what SOCode and the provider can
/// do, the skills installed for this project) and the `@` menu's (project
/// files, notes, and the cards of the project's sprint when it has one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MenuTab {
    #[default]
    Commands,
    Skills,
    Files,
    Notes,
    Sprint,
}
impl MenuTab {
    fn label(self) -> &'static str {
        match self {
            MenuTab::Commands => "Commands",
            MenuTab::Skills => "Skills",
            MenuTab::Files => "Files",
            MenuTab::Notes => "Notes",
            MenuTab::Sprint => "Sprint",
        }
    }
    fn id(self) -> &'static str {
        match self {
            MenuTab::Commands => "completion-tab-commands",
            MenuTab::Skills => "completion-tab-skills",
            MenuTab::Files => "completion-tab-files",
            MenuTab::Notes => "completion-tab-notes",
            MenuTab::Sprint => "completion-tab-sprint",
        }
    }
    /// What an empty list says.
    fn empty(self) -> &'static str {
        match self {
            MenuTab::Skills => "No skills are installed for this project",
            MenuTab::Notes => "No matching notes",
            MenuTab::Sprint => "No matching cards in the sprint",
            MenuTab::Commands | MenuTab::Files => "No matches",
        }
    }
}
impl Choice {
    fn icon(&self) -> (&'static str, gpui::Hsla) {
        if let Some(command) = self.builtin.and_then(input::Command::from_name) {
            return (command.icon(), command.color());
        }
        let (path, dark, light) = match self.builtin {
            Some("btw") => ("command-btw", 0x99f6e4, 0x0f766e),
            Some("compact") => ("command-compact", 0xc4b5fd, 0x6d28d9),
            Some("stage") => (GitAction::Stage.icon(), 0xbbf7d0, 0x15803d),
            Some("commit") => (GitAction::Commit.icon(), 0xfed7aa, 0xc2410c),
            Some("visualize") => return ("command-visualize", accent_color()),
            _ => {
                return (
                    if let Some(provider) = self.card {
                        crate::sprint_board::provider_icon(provider)
                    } else if self.insertion.starts_with("@note/") {
                        "note"
                    } else if self.command {
                        "terminal"
                    } else {
                        "sparkles"
                    },
                    accent_color(),
                );
            }
        };
        let dark_theme = content(1.).l > 0.5;
        let mut color: gpui::Hsla = gpui::rgb(if dark_theme { dark } else { light }).into();
        if dark_theme {
            color.a = 0.9;
        }
        (path, color)
    }
}
pub(crate) struct Completion {
    input: Entity<input::Input>,
    store: Option<crate::runtime::Database>,
    notes: Vec<socode_core::notes::Note>,
    cwd: String,
    token: Option<Token>,
    dismissed: Option<Token>,
    skills: Vec<DiscoveredSkill>,
    provider: socode_core::provider::Kind,
    native_commands: Vec<socode_core::provider::NativeCommand>,
    /// What the provider itself reported, before command files are added.
    reported_commands: Vec<socode_core::provider::NativeCommand>,
    /// Claude's custom command files for this folder (`.claude/commands`).
    command_files: Vec<socode_core::provider::NativeCommand>,
    native_loading: bool,
    native_revision: usize,
    mcp: Vec<socode_core::mcp::McpConnection>,
    selected_mcp: Vec<(String, socode_core::mcp::McpConnection)>,
    /// `/mcp`: the servers' panel, and whether it still needs focus.
    mcp_panel: Option<(Entity<crate::mcp_panel::McpPanel>, Subscription)>,
    focus_mcp_panel: bool,
    /// The panel closed: the composer takes focus back on the next frame.
    refocus_input: bool,
    /// The panel asked to sign in to this server.
    pending_sign_in: Option<socode_core::mcp::McpConnection>,
    /// Claude Code's live view of its servers (`claude mcp list`), with the
    /// claude.ai connectors and plugin servers no config file names.
    mcp_status: Vec<socode_core::mcp::ServerStatus>,
    mcp_status_loading: bool,
    /// Signing in to a server picked from the list.
    mcp_sign_in: Option<(Entity<crate::mcp_sign_in::McpSignIn>, Subscription)>,
    disabled_paths: Vec<String>,
    known: std::collections::HashSet<String>,
    files: Vec<ProjectFile>,
    /// `@name` → `@relative/path` for file names unique in the project; the
    /// picker writes the short label and sending expands it back.
    short_mentions: std::collections::HashMap<String, String>,
    choices: Vec<Choice>,
    /// Which slash list shows, and whether the user chose it; otherwise
    /// typing follows the best match.
    tab: MenuTab,
    tab_pinned: bool,
    /// The open menu's tabs and their matches.
    tab_counts: Option<Vec<(MenuTab, usize)>>,
    /// The cards of the project's sprint and their tracker, when the
    /// project has a sprint board.
    sprint_cards: Option<(
        socode_core::integrations::Provider,
        Vec<socode_core::integrations::sprint::Card>,
    )>,
    /// The bare `/` menu lists sections under headers; a query ranks flat.
    grouped: bool,
    active: usize,
    scroll: gpui::ScrollHandle,
    loading: bool,
    loaded: Option<Instant>,
    error: Option<String>,
    generation: usize,
    cancel: Arc<AtomicBool>,
    anchor: AnchorSlot,
    composer_anchor: AnchorSlot,
    container_anchor: AnchorSlot,
    inline_field: bool,
    _observe: Subscription,
}
impl EventEmitter<ModePicked> for Completion {}
/// Composer.tsx's `buildMentionIndex`: a name is a label only when it is
/// unique and needs no quoting.
fn short_mentions(files: &[ProjectFile]) -> std::collections::HashMap<String, String> {
    let mut counts = std::collections::HashMap::<&str, usize>::new();
    for file in files {
        *counts.entry(file.name.as_str()).or_default() += 1;
    }
    files
        .iter()
        .filter(|file| {
            file.name != file.relative
                && counts[file.name.as_str()] == 1
                && !file.name.chars().any(char::is_whitespace)
        })
        .map(|file| {
            (
                composer::mention_text(&file.name),
                composer::mention_text(&file.relative),
            )
        })
        .collect()
}
impl Drop for Completion {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Completion {
    pub(crate) fn new(input: Entity<input::Input>, cwd: String, cx: &mut Context<Self>) -> Self {
        input.update(cx, |input, cx| input.enable_inline_commands(cx));
        let observe = cx.observe(&input, |this, _, cx| this.sync(cx));
        Self {
            input,
            store: None,
            notes: Vec::new(),
            cwd,
            token: None,
            dismissed: None,
            skills: Vec::new(),
            provider: socode_core::provider::Kind::Codex,
            native_commands: Vec::new(),
            reported_commands: Vec::new(),
            command_files: Vec::new(),
            native_loading: false,
            native_revision: 0,
            mcp: Vec::new(),
            selected_mcp: Vec::new(),
            mcp_panel: None,
            focus_mcp_panel: false,
            refocus_input: false,
            pending_sign_in: None,
            mcp_status: Vec::new(),
            mcp_status_loading: false,
            mcp_sign_in: None,
            disabled_paths: Vec::new(),
            known: [
                "/plan",
                "/operator",
                "/orchestrator",
                "/compact",
                "/mcp",
                "/btw",
                "/stage",
                "/commit",
                "/visualize",
            ]
            .map(str::to_owned)
            .into_iter()
            .collect(),
            files: Vec::new(),
            short_mentions: Default::default(),
            choices: Vec::new(),
            tab: MenuTab::Commands,
            tab_pinned: false,
            tab_counts: None,
            sprint_cards: None,
            grouped: false,
            active: 0,
            scroll: gpui::ScrollHandle::new(),
            loading: false,
            loaded: None,
            error: None,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            anchor: AnchorSlot::default(),
            composer_anchor: AnchorSlot::default(),
            container_anchor: AnchorSlot::default(),
            inline_field: false,
            _observe: observe,
        }
    }
    pub(crate) fn with_store(mut self, store: crate::runtime::Database) -> Self {
        self.store = Some(store);
        self
    }
    /// Growing document fields anchor suggestions beside the visible caret.
    pub(crate) fn inline_field(mut self) -> Self {
        self.inline_field = true;
        self
    }
    /// Keep composer suggestions inside the conversation, below its tabs.
    pub(crate) fn container_probe(&self) -> impl IntoElement {
        self.container_anchor.layout_probe()
    }
    pub(crate) fn composer_probe(&self) -> impl IntoElement {
        // Include the composer's 1px border instead of measuring its padded
        // text area, so the menu's edges align with the whole input box.
        div()
            .absolute()
            .inset(px(-1.))
            .child(self.composer_anchor.layout_probe())
    }
    pub(crate) fn set_cwd(&mut self, cwd: &str, cx: &mut Context<Self>) {
        if self.cwd == cwd {
            return;
        }
        self.cancel.store(true, Ordering::Relaxed);
        self.generation += 1;
        self.cwd = cwd.into();
        self.skills.clear();
        self.native_commands.clear();
        self.reported_commands.clear();
        self.command_files.clear();
        self.native_loading = false;
        self.native_revision = self.native_revision.wrapping_add(1);
        self.mcp.clear();
        self.selected_mcp.clear();
        self.mcp_panel = None;
        self.mcp_status.clear();
        self.mcp_status_loading = false;
        self.files.clear();
        self.short_mentions.clear();
        self.notes.clear();
        self.sprint_cards = None;
        self.known = [
            "/plan",
            "/operator",
            "/orchestrator",
            "/compact",
            "/mcp",
            "/btw",
            "/stage",
            "/commit",
            "/visualize",
        ]
        .map(str::to_owned)
        .into_iter()
        .collect();
        self.loaded = None;
        self.loading = false;
        self.token = None;
        self.dismissed = None;
        self.sync(cx);
    }
    pub(crate) fn set_provider(&mut self, provider: &str, cx: &mut Context<Self>) {
        let provider = socode_core::provider::Kind::from_id(provider);
        if self.provider != provider {
            for command in &self.native_commands {
                self.known.remove(&format!("/{}", command.invocation));
            }
            for (token, _) in &self.selected_mcp {
                self.known.remove(token);
            }
            self.provider = provider;
            self.reported_commands.clear();
            self.native_commands = self.merged_commands();
            self.known.extend(
                self.native_commands
                    .iter()
                    .map(|command| format!("/{}", command.invocation)),
            );
            self.native_loading = false;
            self.native_revision = self.native_revision.wrapping_add(1);
            self.selected_mcp.clear();
            if self.token.is_some() {
                self.load_native(cx);
            }
            self.highlight(cx);
            self.rank();
            cx.notify();
        }
    }
    pub(crate) fn set_native_commands(
        &mut self,
        commands: Vec<socode_core::provider::NativeCommand>,
        cx: &mut Context<Self>,
    ) {
        self.native_revision = self.native_revision.wrapping_add(1);
        for command in &self.native_commands {
            self.known.remove(&format!("/{}", command.invocation));
        }
        self.reported_commands = commands
            .into_iter()
            .filter(|command| command.source == self.provider)
            .collect();
        self.native_commands = self.merged_commands();
        self.known.extend(
            self.native_commands
                .iter()
                .map(|command| format!("/{}", command.invocation)),
        );
        self.highlight(cx);
        self.rank();
        cx.notify();
    }
    /// The provider's commands with Claude's command files: a new chat has
    /// only the files, and Claude reports names without descriptions.
    fn merged_commands(&self) -> Vec<socode_core::provider::NativeCommand> {
        let mut commands = self.reported_commands.clone();
        if self.provider != socode_core::provider::Kind::Claude {
            return commands;
        }
        for file in &self.command_files {
            match (commands.iter_mut()).find(|c| c.invocation == file.invocation) {
                Some(reported) => {
                    if reported.description.is_empty() {
                        reported.description = file.description.clone();
                    }
                    if reported.input_hint.is_none() {
                        reported.input_hint = file.input_hint.clone();
                    }
                }
                None => commands.push(file.clone()),
            }
        }
        commands
    }
    /// A skill or provider command already named `/{name}`, which wins over
    /// SOCode's own command of the same name.
    pub(crate) fn has_user_command(&self, name: &str) -> bool {
        self.skills
            .iter()
            .map(|skill| skill.name.as_str())
            .chain(self.native_commands.iter().map(|c| c.invocation.as_str()))
            .any(|command| command.trim_start_matches('/').eq_ignore_ascii_case(name))
    }
    /// `/mcp` sent on its own: the command leaves the composer and the
    /// servers' panel opens.
    pub(crate) fn open_mcp(&mut self, cx: &mut Context<Self>) {
        if self
            .input
            .read(cx)
            .content
            .trim()
            .eq_ignore_ascii_case("/mcp")
        {
            self.input
                .update(cx, |input, cx| input.set_text(String::new(), cx));
        }
        self.show_mcp_panel(cx);
    }
    fn show_mcp_panel(&mut self, cx: &mut Context<Self>) {
        use crate::mcp_panel::{McpPanel, McpPanelEvent};
        self.token = None;
        self.choices.clear();
        let configured = self.loaded.is_some().then(|| self.mcp.clone());
        let (cwd, provider, status) = (self.cwd.clone(), self.provider, self.mcp_status.clone());
        let panel = cx.new(|cx| McpPanel::new(cwd, provider, configured, status, cx));
        let subscription = cx.subscribe(&panel, |this, _, event: &McpPanelEvent, cx| {
            match event {
                McpPanelEvent::Close => this.close_mcp_panel(cx),
                McpPanelEvent::Mention(server) => {
                    let token = this.mention_server(server);
                    this.close_mcp_panel(cx);
                    this.input.update(cx, |input, cx| {
                        let mut text = input.content.to_string();
                        if !text.is_empty() && !text.ends_with(char::is_whitespace) {
                            text.push(' ');
                        }
                        text.push_str(&token);
                        text.push(' ');
                        input.replace_all(text, cx);
                    });
                    this.highlight(cx);
                }
                McpPanelEvent::SignIn(server) => {
                    let server = server.clone();
                    this.close_mcp_panel(cx);
                    this.pending_sign_in = Some(server);
                }
            }
            cx.notify();
        });
        self.mcp_panel = Some((panel, subscription));
        self.focus_mcp_panel = true;
        cx.notify();
    }
    fn close_mcp_panel(&mut self, cx: &mut Context<Self>) {
        if self.mcp_panel.take().is_some() {
            // Reconnects and sign-ins change what the mention list shows.
            self.mcp_status.clear();
            self.refocus_input = true;
        }
        cx.notify();
    }
    /// The `@mcp/…` token naming `server` in this message, made unique.
    fn mention_server(&mut self, server: &socode_core::mcp::McpConnection) -> String {
        // A mention is one word; the prompt names the server itself.
        let base = format!(
            "@mcp/{}",
            server.name.replace(|c: char| c.is_whitespace(), "-")
        );
        let mut token = base.clone();
        if self.selected_mcp.iter().any(|(known, _)| known == &token) {
            token = format!("@mcp/{}/{}", server.provider, server.name);
        }
        if self.selected_mcp.iter().any(|(known, _)| known == &token) {
            token = format!("@mcp/{}/{}/{}", server.provider, server.scope, server.name);
        }
        let disambiguated = token.clone();
        let mut suffix = 2;
        while self.selected_mcp.iter().any(|(known, _)| known == &token) {
            token = format!("{disambiguated}-{suffix}");
            suffix += 1;
        }
        self.selected_mcp.push((token.clone(), server.clone()));
        self.known.insert(token.clone());
        token
    }
    /// The filter of the MCP server list, while a mention is being typed as
    /// `@mcp/…`.
    fn mcp_query(&self) -> Option<String> {
        let token = self.token.as_ref()?;
        (token.trigger == Trigger::Mention)
            .then(|| token.query.strip_prefix("mcp/").map(str::to_owned))
            .flatten()
    }
    /// Reads which servers are connected or need signing in. `claude mcp
    /// list` connects to every server, so a result is kept for a while.
    fn load_mcp_status(&mut self, cx: &mut Context<Self>) {
        if self.provider != socode_core::provider::Kind::Claude || self.mcp_status_loading {
            return;
        }
        if let Some(status) =
            socode_core::mcp::cached_claude_status(&self.cwd, Duration::from_secs(300))
        {
            self.mcp_status = status;
            return;
        }
        self.mcp_status_loading = true;
        let cwd = self.cwd.clone();
        let generation = self.generation;
        let work = cx
            .background_executor()
            .spawn(async move { socode_core::mcp::claude_status(&cwd) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.mcp_status_loading = false;
                if let Ok(status) = result {
                    this.mcp_status = status;
                }
                this.rank();
                cx.notify();
            });
        })
        .detach();
    }
    /// Opens the sign-in dialog for `server`: Claude Code's `/mcp` →
    /// Authenticate, run through the provider's CLI.
    fn sign_in(
        &mut self,
        server: socode_core::mcp::McpConnection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = self.cwd.clone();
        let dialog = cx.new(|cx| {
            crate::mcp_sign_in::McpSignIn::new(
                cwd,
                server.provider.clone(),
                server.name.clone(),
                cx,
            )
        });
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &crate::mcp_sign_in::McpSignInEvent, window, cx| match event {
                crate::mcp_sign_in::McpSignInEvent::Close => {
                    this.mcp_sign_in = None;
                    window.focus(&this.input.focus_handle(cx), cx);
                    cx.notify();
                }
                crate::mcp_sign_in::McpSignInEvent::SignedIn => this.refresh_mcp_status(cx),
            },
        );
        window.focus(&dialog.read(cx).initial_focus(cx), cx);
        self.mcp_sign_in = Some((dialog, subscription));
        cx.notify();
    }
    /// Forget the servers' status, after a sign-in changed it.
    pub(crate) fn refresh_mcp_status(&mut self, cx: &mut Context<Self>) {
        self.mcp_status.clear();
        if self.mcp_query().is_some() {
            self.load_mcp_status(cx);
            self.rank();
        }
        cx.notify();
    }
    pub(crate) fn prepare_prompt(&self, text: &str) -> String {
        let text = self.expand_mentions(text);
        let text = self.with_sprint_cards(&text);
        let text = socode_core::provider::native_prompt(self.provider, &text);
        let text = self
            .store
            .as_ref()
            .and_then(|store| crate::runtime::locked(store).ok())
            .and_then(|store| store.apply_notes_to_turn(&text).ok())
            .unwrap_or(text);
        let servers = self
            .selected_mcp
            .iter()
            .filter(|(token, _)| {
                text.match_indices(token.as_str()).any(|(start, _)| {
                    let line_start = text[..start].rfind('\n').map_or(0, |index| index + 1);
                    if text[line_start..start].trim_start().starts_with('>') {
                        return false;
                    }
                    let end = start + token.len();
                    let before = text[..start]
                        .chars()
                        .next_back()
                        .is_none_or(|c| c.is_whitespace() || "([{ ".contains(c));
                    let after = text[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| c.is_whitespace() || ")]}.!?;,".contains(c));
                    before && after
                })
            })
            .map(|(_, server)| {
                format!(
                    "{} ({})",
                    serde_json::to_string(&server.name).unwrap_or_default(),
                    server.provider
                )
            })
            .collect::<Vec<_>>();
        if servers.is_empty() {
            text
        } else {
            format!(
                "MCP context: Use the configured server{} {} when relevant to this request.\n\n{text}",
                if servers.len() == 1 { "" } else { "s" },
                servers.join(", ")
            )
        }
    }
    /// `text` with what its `@sprint/<id>` mentions are: each card's title,
    /// tracker, status, people and link, once, under the message.
    fn with_sprint_cards(&self, text: &str) -> String {
        let Some((provider, cards)) = &self.sprint_cards else {
            return text.to_owned();
        };
        let mentioned: Vec<_> = cards
            .iter()
            .filter(|card| {
                let token = format!("@sprint/{}", card.id);
                text.match_indices(&token).any(|(start, _)| {
                    let end = start + token.len();
                    text[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| c.is_whitespace() || ")]}.!?;,".contains(c))
                })
            })
            .collect();
        if mentioned.is_empty() {
            return text.to_owned();
        }
        let mut out = format!("{text}\n\nSprint cards mentioned ({}):", provider.label());
        for card in mentioned {
            out.push_str(&format!("\n- @sprint/{}: {}", card.id, card.title));
            let mut facts = Vec::new();
            facts.extend(card.status.as_ref().map(|s| format!("status {}", s.label)));
            if !card.people.is_empty() {
                facts.push(format!("assigned to {}", card.people.join(", ")));
            }
            if !facts.is_empty() {
                out.push_str(&format!(" ({})", facts.join("; ")));
            }
            if !card.url.is_empty() {
                out.push_str(&format!(" {}", card.url));
            }
        }
        out
    }
    /// The bare file name when no other project file shares it.
    fn mention_label(&self, file: &ProjectFile) -> String {
        let full = composer::mention_text(&file.relative);
        let short = composer::mention_text(&file.name);
        if self.short_mentions.get(&short) == Some(&full) {
            short
        } else {
            full
        }
    }
    /// Short `@name` labels back to the project-relative paths the prompt
    /// resolves.
    pub(crate) fn expand_mentions(&self, text: &str) -> String {
        if self.short_mentions.is_empty() {
            return text.to_owned();
        }
        let labels = self.short_mentions.keys().cloned().collect();
        let mut text = text.to_owned();
        for range in composer::highlight_ranges(&text, &labels).into_iter().rev() {
            let full = self.short_mentions[&text[range.clone()]].clone();
            text.replace_range(range, &full);
        }
        text
    }
    pub(crate) fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.tab = MenuTab::Commands;
        self.tab_pinned = false;
        self.dismissed = self.token.take();
        cx.notify();
    }
    fn sync(&mut self, cx: &mut Context<Self>) {
        let disabled = cx
            .try_global::<crate::settings::Preferences>()
            .map(|p| p.disabled_skill_paths.clone())
            .unwrap_or_default();
        if self.disabled_paths != disabled {
            self.disabled_paths = disabled;
            self.loaded = None;
            self.token = None;
        }
        self.highlight(cx);
        let token = self.input.read(cx).completion_token();
        if token.is_some() && token == self.dismissed {
            return;
        }
        // An empty caret token closes the picker and clears an earlier Escape
        // dismissal, so deleting and retyping the same command can reopen it.
        self.dismissed = None;
        if token == self.token {
            return;
        }
        self.token = token;
        self.active = 0;
        if self
            .token
            .as_ref()
            .is_some_and(|t| t.trigger == Trigger::Mention && t.query.starts_with("mcp/"))
        {
            self.load_mcp_status(cx);
        }
        if self.token.is_some()
            && !self.loading
            && self
                .loaded
                .is_none_or(|at| at.elapsed() > Duration::from_secs(30))
        {
            self.load(cx);
        }
        self.rank();
        cx.notify();
    }
    fn load_native(&mut self, cx: &mut Context<Self>) {
        if self.native_loading
            || !matches!(
                self.provider,
                socode_core::provider::Kind::Pi | socode_core::provider::Kind::Omp
            )
        {
            return;
        }
        self.native_loading = true;
        let native_revision = self.native_revision;
        let provider = self.provider;
        let cwd = self.cwd.clone();
        let generation = self.generation;
        let cancel = self.cancel.clone();
        let work = cx.background_executor().spawn(async move {
            if cancel.load(Ordering::Relaxed) {
                return Err("Stopped".into());
            }
            let Some(binary) = socode_core::provider::resolve(provider) else {
                return Ok(Vec::new());
            };
            socode_core::provider::discover_commands(
                socode_core::provider::Request {
                    kind: provider,
                    binary,
                    cwd: cwd.into(),
                    prompt: String::new(),
                    provider_id: None,
                    model: None,
                    settings: Default::default(),
                },
                cancel,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation || this.provider != provider {
                    return;
                }
                this.native_loading = false;
                if this.native_revision != native_revision {
                    return;
                }
                match result {
                    Ok(commands) => this.set_native_commands(commands, cx),
                    Err(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        self.cancel = Arc::new(AtomicBool::new(false));
        self.load_native(cx);
        let cancel = self.cancel.clone();
        let cwd = self.cwd.clone();
        let generation = self.generation;
        let disabled = self.disabled_paths.clone();
        let store = self.store.clone();
        let data_dir = (store.as_ref())
            .and_then(|s| crate::runtime::locked(s).ok())
            .and_then(|s| s.data_dir().map(std::path::Path::to_path_buf));
        let work = cx.background_executor().spawn(async move {
            let notes = store
                .and_then(|s| {
                    crate::runtime::locked(&s)
                        .ok()
                        .and_then(|s| s.list_notes().ok())
                })
                .unwrap_or_default();
            let skills =
                socode_core::skills::list_skills(cwd.clone(), Some(disabled)).unwrap_or_default();
            let files =
                socode_core::files::list_project_files_sync_cancellable(&cwd, Some(&cancel));
            let command_files = socode_core::provider::claude_command_files(&cwd);
            let sprint_cards = data_dir.and_then(|dir| {
                crate::sprint_board::mention_cards(&dir, std::path::Path::new(&cwd))
            });
            let mcp = socode_core::mcp::mcp_discover(cwd).unwrap_or_default();
            (skills, files, notes, mcp, command_files, sprint_cards)
        });
        cx.spawn(async move |this, cx| {
            let (skills, files, notes, mcp, command_files, sprint_cards) = work.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.generation {
                    return;
                }
                this.loading = false;
                this.loaded = Some(Instant::now());
                this.skills = skills;
                this.command_files = command_files;
                this.native_commands = this.merged_commands();
                this.mcp = mcp;
                this.notes = notes;
                this.sprint_cards = sprint_cards;
                match files {
                    Ok(files) => this.files = files,
                    Err(error) => this.error = Some(error),
                }
                this.short_mentions = short_mentions(&this.files);
                this.known = [
                    "/plan",
                    "/operator",
                    "/orchestrator",
                    "/compact",
                    "/mcp",
                    "/btw",
                    "/stage",
                    "/commit",
                    "/visualize",
                ]
                .map(str::to_owned)
                .into_iter()
                .chain(
                    this.native_commands
                        .iter()
                        .map(|c| format!("/{}", c.invocation)),
                )
                .chain(this.selected_mcp.iter().map(|(token, _)| token.clone()))
                .chain(this.skills.iter().map(|s| format!("/{}", s.name)))
                .chain(
                    this.files
                        .iter()
                        .map(|f| composer::mention_text(&f.relative)),
                )
                .chain(this.short_mentions.keys().cloned())
                .chain(this.notes.iter().map(|n| format!("@note/{}", n.slug)))
                .chain(
                    (this.sprint_cards.iter())
                        .flat_map(|(_, cards)| cards)
                        .map(|c| format!("@sprint/{}", c.id)),
                )
                .collect();
                this.highlight(cx);
                this.rank();
                cx.notify();
            });
        })
        .detach();
    }
    fn highlight(&self, cx: &mut Context<Self>) {
        let ranges = composer::highlight_ranges(&self.input.read(cx).content, &self.known);
        self.input
            .update(cx, |input, cx| input.highlight_composer_tokens(ranges, cx));
    }
    /// The configured servers, with Claude Code's live status where it has
    /// one, plus the servers only that status names (claude.ai connectors,
    /// plugins). A server that needs signing in is picked to sign in.
    fn mcp_choices(&self, query: &str) -> Vec<Choice> {
        use socode_core::mcp::{Health, McpConnection};
        let mut servers: Vec<(McpConnection, Option<&socode_core::mcp::ServerStatus>)> = self
            .mcp
            .iter()
            .map(|server| {
                let status = (server.provider == "claude")
                    .then(|| self.mcp_status.iter().find(|s| s.name == server.name))
                    .flatten();
                (server.clone(), status)
            })
            .collect();
        for status in &self.mcp_status {
            if !servers
                .iter()
                .any(|(server, _)| server.provider == "claude" && server.name == status.name)
            {
                servers.push((
                    McpConnection {
                        provider: "claude".into(),
                        name: status.name.clone(),
                        scope: if status.source.is_empty() {
                            "local".into()
                        } else {
                            status.source.clone()
                        },
                        config_path: String::new(),
                        transport: status.transport.clone(),
                        enabled: status.health != Health::Disabled,
                    },
                    Some(status),
                ));
            }
        }
        let needs_auth = |status: Option<&socode_core::mcp::ServerStatus>| {
            status.is_some_and(|s| s.health == Health::NeedsAuthentication && s.can_sign_in())
        };
        let mut ranked: Vec<_> = servers
            .into_iter()
            .filter_map(|(server, status)| {
                let score = if query.is_empty() {
                    0
                } else {
                    composer::score(query, &server.name)?
                };
                Some((score, server, status))
            })
            .collect();
        ranked.sort_by(|(a_score, a, a_status), (b_score, b, b_status)| {
            b_score
                .cmp(a_score)
                .then(
                    (a.provider != self.provider.id() || !a.enabled)
                        .cmp(&(b.provider != self.provider.id() || !b.enabled)),
                )
                .then(needs_auth(*b_status).cmp(&needs_auth(*a_status)))
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then(a.provider.cmp(&b.provider))
        });
        let checking = self.mcp_status_loading && self.provider.id() == "claude";
        ranked
            .into_iter()
            .map(|(_, server, status)| {
                let state = if server.provider != self.provider.id() {
                    "Different provider".to_owned()
                } else if !server.enabled {
                    "Disabled in provider configuration".to_owned()
                } else if needs_auth(status) {
                    "Needs authentication — select to sign in".to_owned()
                } else if let Some(status) = status {
                    if status.detail.is_empty() {
                        status.health.label().to_owned()
                    } else {
                        format!("{} — {}", status.health.label(), status.detail)
                    }
                } else if checking && server.provider == "claude" {
                    "Checking…".to_owned()
                } else {
                    "Configured for this provider".to_owned()
                };
                Choice {
                    label: server.name.clone(),
                    detail: format!("{} · {} · {state}", server.provider, server.scope),
                    insertion: String::new(),
                    builtin: None,
                    mode: None,
                    file: false,
                    sign_in: needs_auth(status),
                    server: Some(server),
                    group: String::new(),
                    command: false,
                    card: None,
                }
            })
            .collect()
    }
    fn rank(&mut self) {
        self.choices.clear();
        self.tab_counts = None;
        self.grouped = false;
        let Some(token) = &self.token else {
            // A new slash menu opens on Commands again.
            self.tab = MenuTab::Commands;
            self.tab_pinned = false;
            return;
        };
        if let Some(query) = self.mcp_query() {
            self.choices = self.mcp_choices(&query);
        } else if token.trigger == Trigger::Mention {
            let query = token.query.clone();
            self.rank_mention(&query);
        } else {
            let query = token.query.clone();
            self.rank_slash(&query);
        }
        self.active = self.active.min(self.choices.len().saturating_sub(1));
        self.scroll.scroll_to_item(self.row_index(self.active));
    }
    /// The `@` menu: project files, notes and, when the project has a sprint
    /// board, its sprint's cards, each in its own tab. `note/` and `sprint/`
    /// pick theirs; otherwise the files show unless the user chose a tab.
    fn rank_mention(&mut self, query: &str) {
        let files: Vec<Choice> = composer::rank_files(&self.files, query, 60)
            .into_iter()
            .map(|file| Choice {
                label: file.name.clone(),
                detail: file.relative.clone(),
                insertion: self.mention_label(file),
                builtin: None,
                mode: None,
                file: true,
                server: None,
                sign_in: false,
                group: String::new(),
                command: false,
                card: None,
            })
            .collect();
        let note_query = query
            .strip_prefix("note/")
            .unwrap_or(query)
            .trim_end_matches('/');
        let mut notes: Vec<_> = self
            .notes
            .iter()
            .filter_map(|note| {
                let title = composer::score(note_query, &note.title).map(|score| score + 400);
                let slug = composer::score(note_query, &note.slug);
                let tag = note
                    .tags
                    .iter()
                    .filter_map(|tag| composer::score(note_query.trim_start_matches('#'), tag))
                    .max()
                    .map(|score| score + 200);
                title.or(slug).or(tag).map(|score| (score, note))
            })
            .collect();
        notes.sort_by(|(a_score, a), (b_score, b)| {
            b_score.cmp(a_score).then(b.updated_at.cmp(&a.updated_at))
        });
        let notes: Vec<Choice> = notes
            .into_iter()
            .take(40)
            .map(|(_, note)| Choice {
                label: note.title.clone(),
                detail: format!("note/{}", note.slug),
                insertion: format!("@note/{}", note.slug),
                builtin: None,
                mode: None,
                file: false,
                server: None,
                sign_in: false,
                group: String::new(),
                command: false,
                card: None,
            })
            .collect();
        let cards: Option<Vec<Choice>> = self.sprint_cards.as_ref().map(|(provider, cards)| {
            let card_query = query.strip_prefix("sprint/").unwrap_or(query);
            let mut ranked: Vec<_> = cards
                .iter()
                .filter_map(|card| {
                    let title = composer::score(card_query, &card.title).map(|s| s + 200);
                    let id = composer::score(card_query, &card.id);
                    title.or(id).map(|score| (score, card))
                })
                .collect();
            ranked.sort_by(|(a, _), (b, _)| b.cmp(a));
            ranked
                .into_iter()
                .take(60)
                .map(|(_, card)| {
                    let mut detail = vec![card.id.clone()];
                    detail.extend(card.status.as_ref().map(|s| s.label.clone()));
                    if !card.people.is_empty() {
                        detail.push(card.people.join(", "));
                    }
                    Choice {
                        label: card.title.clone(),
                        detail: detail.join(" · "),
                        insertion: format!("@sprint/{}", card.id),
                        builtin: None,
                        mode: None,
                        file: false,
                        server: None,
                        sign_in: false,
                        group: String::new(),
                        command: false,
                        card: Some(*provider),
                    }
                })
                .collect()
        });
        let mut counts = vec![(MenuTab::Files, files.len()), (MenuTab::Notes, notes.len())];
        if let Some(cards) = &cards {
            counts.push((MenuTab::Sprint, cards.len()));
        }
        let shown = |tab: MenuTab| counts.iter().any(|(t, _)| *t == tab);
        if query.starts_with("note/") {
            self.tab = MenuTab::Notes;
        } else if query.starts_with("sprint/") && shown(MenuTab::Sprint) {
            self.tab = MenuTab::Sprint;
        } else if !self.tab_pinned || !shown(self.tab) {
            // An empty list gives way to the first with matches.
            self.tab = (counts.iter())
                .find(|(_, n)| *n > 0)
                .map_or(MenuTab::Files, |(t, _)| *t);
        }
        self.tab_counts = Some(counts);
        self.choices = match self.tab {
            MenuTab::Notes => notes,
            MenuTab::Sprint => cards.unwrap_or_default(),
            _ => files,
        };
    }
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if !self.choices.is_empty() {
            self.active =
                (self.active as isize + delta).rem_euclid(self.choices.len() as isize) as usize;
            self.scroll.scroll_to_item(self.row_index(self.active));
            cx.notify();
        }
    }
    /// The scroll child of choice `ix`, counting the section headers above it.
    fn row_index(&self, ix: usize) -> usize {
        if !self.grouped {
            return ix;
        }
        let headers = (0..=ix.min(self.choices.len().saturating_sub(1)))
            .filter(|&i| {
                self.choices
                    .get(i)
                    .is_some_and(|choice| i == 0 || self.choices[i - 1].group != choice.group)
            })
            .count();
        ix + headers
    }
    fn show_tab(&mut self, tab: MenuTab, cx: &mut Context<Self>) {
        if self.tab_counts.is_none() {
            return;
        }
        self.tab = tab;
        self.tab_pinned = true;
        self.active = 0;
        self.rank();
        cx.notify();
    }
    /// The SOCode and provider commands, and the skills, each in its own tab.
    /// The bare `/` lists them in sections; typing ranks them by match and
    /// shows the tab with the best one, unless the user picked a tab.
    fn rank_slash(&mut self, query: &str) {
        // (section order, section, score, choice)
        type Ranked = (u8, String, i64, Choice);
        let mut commands: Vec<Ranked> = Vec::new();
        for (order, (id, label, detail)) in [
            (
                "draft",
                "Draft",
                "Save this message without starting the agent",
            ),
            (
                "orchestrator",
                "Orchestrator",
                "Plan and coordinate agent work",
            ),
            ("operator", "Operator", "Give this thread access to SOCode"),
            ("plan", "Plan mode", "Review a plan before building"),
            (
                "btw",
                "Side question",
                "Ask a read-only side question about the current turn",
            ),
            (
                "compact",
                "Compact context",
                "Summarize older conversation context to free space",
            ),
            (
                "add-to-folder",
                "Add to folder",
                "Place this session in an existing or new sidebar folder",
            ),
            (
                "connectsession",
                "Connect session",
                "Let this thread message sessions in another open project",
            ),
            (
                "mcp",
                "MCP servers",
                "Manage MCP servers: status, tools, sign in",
            ),
            ("stage", "Stage", "Stage only this session's changes"),
            (
                "commit",
                "Commit",
                "Stage and commit this session's changes",
            ),
            (
                "visualize",
                "Visualize",
                "Create an inline visual of this topic or a specific request",
            ),
            (
                "rc",
                "Remote Control",
                "Continue this conversation on claude.ai or in the Claude phone app",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if matches!(id, "stage" | "commit") && self.has_user_command(id) {
                continue;
            }
            if id == "rc" && self.provider != socode_core::provider::Kind::Claude {
                continue;
            }
            if id == "btw"
                && matches!(
                    self.provider,
                    socode_core::provider::Kind::Fx
                        | socode_core::provider::Kind::Hermes
                        | socode_core::provider::Kind::Antigravity
                )
            {
                continue;
            }
            if let Some(score) = composer::score(query, &format!("{id} {label}")) {
                // Only the bare slash menu uses the fixed command order.
                let priority = if query.is_empty() {
                    100 - order as i64
                } else {
                    100
                };
                commands.push((
                    0,
                    "SOCode".into(),
                    score + priority,
                    Choice {
                        label: format!("/{id}"),
                        detail: detail.into(),
                        insertion: format!("/{id}"),
                        builtin: Some(id),
                        mode: (!matches!(
                            id,
                            "compact"
                                | "btw"
                                | "stage"
                                | "commit"
                                | "visualize"
                                | "rc"
                                | "connectsession"
                        ))
                        .then_some(id),
                        file: false,
                        server: None,
                        sign_in: false,
                        group: String::new(),
                        command: true,
                        card: None,
                    },
                ));
            }
        }
        for command in &self.native_commands {
            let Some(score) = composer::score(
                query,
                &format!(
                    "{} {} {}",
                    command.invocation,
                    command.description,
                    command.aliases.join(" ")
                ),
            ) else {
                continue;
            };
            let (order, group) = match command.origin.as_deref() {
                Some("project") => (1, "Project commands".to_owned()),
                Some("user") => (2, "Your commands".to_owned()),
                _ => (3, self.provider.label().to_owned()),
            };
            let hint = command.input_hint.clone().unwrap_or_else(|| {
                command
                    .subcommands
                    .iter()
                    .map(|subcommand| subcommand.usage.as_deref().unwrap_or(&subcommand.name))
                    .collect::<Vec<_>>()
                    .join(" · ")
            });
            commands.push((
                order,
                group,
                score,
                Choice {
                    label: format!("/{}", command.invocation.trim_start_matches('/')),
                    detail: [command.description.clone(), hint]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                    insertion: format!("/{}", command.invocation),
                    builtin: None,
                    mode: None,
                    file: false,
                    server: None,
                    sign_in: false,
                    group: String::new(),
                    command: true,
                    card: None,
                },
            ));
        }
        let mut skills: Vec<Ranked> = Vec::new();
        for skill in &self.skills {
            if matches!(
                skill.name.as_str(),
                "plan"
                    | "compact"
                    | "mcp"
                    | "operator"
                    | "orchestrator"
                    | "add-to-folder"
                    | "connectsession"
                    | "draft"
                    | "btw"
                    | "mono"
                    | "monocode"
            ) {
                continue;
            }
            let Some(score) =
                composer::score(query, &format!("{} {}", skill.name, skill.description))
            else {
                continue;
            };
            let name = skill.name.trim_start_matches('/');
            // A plugin's skills are named `plugin:skill` and listed under the
            // plugin; the row shows what to type, as Claude Code does.
            let (order, group) = match name.split_once(':') {
                Some((plugin, _)) => (2, plugin.to_owned()),
                None if skill.scope == "project" => (0, "Project".to_owned()),
                None => (1, "Personal".to_owned()),
            };
            let label = format!("/{name}");
            skills.push((
                order,
                group,
                score,
                Choice {
                    label,
                    detail: if skill.description.is_empty() {
                        format!("{} · {}", skill.scope, skill.source)
                    } else {
                        skill.description.clone()
                    },
                    insertion: format!("/{}", skill.name),
                    builtin: None,
                    mode: None,
                    file: false,
                    server: None,
                    sign_in: false,
                    group: String::new(),
                    command: false,
                    card: None,
                },
            ));
        }
        let grouped = query.is_empty();
        let sort = |list: &mut Vec<Ranked>| {
            list.sort_by(|(a_order, a_group, a, x), (b_order, b_group, b, y)| {
                let section = if grouped {
                    a_order.cmp(b_order).then_with(|| a_group.cmp(b_group))
                } else {
                    std::cmp::Ordering::Equal
                };
                section.then(b.cmp(a)).then_with(|| x.label.cmp(&y.label))
            })
        };
        sort(&mut commands);
        sort(&mut skills);
        let best = |list: &[Ranked]| list.first().map(|(_, _, score, _)| *score);
        if !self.tab_pinned || !matches!(self.tab, MenuTab::Commands | MenuTab::Skills) {
            self.tab = if !grouped && best(&skills) > best(&commands) {
                MenuTab::Skills
            } else {
                MenuTab::Commands
            };
        }
        // An empty tab gives way to the other, so a match is never hidden.
        match self.tab {
            MenuTab::Commands if commands.is_empty() && !skills.is_empty() => {
                self.tab = MenuTab::Skills
            }
            MenuTab::Skills if skills.is_empty() && !commands.is_empty() => {
                self.tab = MenuTab::Commands
            }
            _ => {}
        }
        self.tab_counts = Some(vec![
            (MenuTab::Commands, commands.len()),
            (MenuTab::Skills, skills.len()),
        ]);
        self.grouped = grouped;
        let list = match self.tab {
            MenuTab::Skills => skills,
            _ => commands,
        };
        self.choices = list
            .into_iter()
            .map(|(_, group, _, mut choice)| {
                choice.group = group;
                choice
            })
            .collect();
    }
    fn pick(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.choices.get(ix).cloned() else {
            return;
        };
        let Some(token) = self.token.take() else {
            return;
        };
        // Validate against the live caret; an asynchronously loaded catalog must
        // never replace a stale range after a move or IME composition.
        let live = self.input.read(cx);
        if live.completion_token().as_ref() != Some(&token) {
            return;
        }
        if choice.mode == Some("mcp") {
            // The command goes away; the panel manages the servers.
            let mut range = token.range;
            if self.input.read(cx).content[range.end..].starts_with(' ') {
                range.end += 1;
            }
            self.input.update(cx, |input, cx| {
                input.replace_completion(range, "", window, cx)
            });
            self.show_mcp_panel(cx);
            return;
        }
        if let (true, Some(server)) = (choice.sign_in, &choice.server) {
            // The mention typed to find the server goes away.
            let mut range = token.range;
            if self.input.read(cx).content[range.end..].starts_with(' ') {
                range.end += 1;
            }
            self.input.update(cx, |input, cx| {
                input.replace_completion(range, "", window, cx)
            });
            self.token = None;
            self.sign_in(server.clone(), window, cx);
            return;
        }
        let insertion = if let Some(server) = choice.server.clone() {
            format!("{} ", self.mention_server(&server))
        } else {
            match choice.mode {
                Some(mode) => format!("/{mode} "),
                None => format!("{} ", choice.insertion),
            }
        };
        let mut range = token.range;
        if self.input.read(cx).content[range.end..].starts_with(' ') {
            range.end += 1;
        }
        self.input.update(cx, |input, cx| {
            input.replace_completion(range, &insertion, window, cx)
        });
        self.token = None;
        self.rank();
        if let Some(mode) = choice.mode {
            cx.emit(ModePicked(mode));
        }
        window.focus(&self.input.focus_handle(cx), cx);
        cx.notify();
    }
}
impl Completion {
    /// The open menu's tabs, with how many match.
    fn tab_bar(&self, counts: &[(MenuTab, usize)], cx: &mut Context<Self>) -> impl IntoElement {
        let tab = |tab: MenuTab, count: usize| {
            let active = self.tab == tab;
            div()
                .id(tab.id())
                .debug_selector(move || tab.id().into())
                .role(Role::Tab)
                .aria_label(tab.label())
                .aria_selected(active)
                .px_2p5()
                .py_1()
                .rounded_md()
                .flex()
                .items_center()
                .gap_1p5()
                .cursor_pointer()
                .bg(if active { content(0.1) } else { content(0.) })
                .hover(|s| s.bg(content(0.07)))
                .text_size(px(12.))
                .text_color(content(if active { 0.95 } else { 0.55 }))
                .child(tab.label())
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(content(if active { 0.6 } else { 0.38 }))
                        .child(count.to_string()),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
        };
        div()
            .id("completion-tabs")
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .pb_1p5()
            .mb_1()
            .border_b_1()
            .border_color(content(0.07))
            .role(Role::TabList)
            .children(counts.iter().map(|(t, n)| tab(*t, *n)))
    }
}
impl Render for Completion {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(server) = self.pending_sign_in.take() {
            self.refocus_input = false;
            self.sign_in(server, window, cx);
        }
        if std::mem::take(&mut self.focus_mcp_panel)
            && let Some((panel, _)) = &self.mcp_panel
        {
            window.focus(&panel.read(cx).focus_handle(cx), cx);
        }
        if std::mem::take(&mut self.refocus_input) {
            window.focus(&self.input.focus_handle(cx), cx);
        }
        let open = self.token.is_some() && self.input.focus_handle(cx).is_focused(window);
        let mut root = div()
            .debug_selector(|| "composer-text-field".into())
            .relative()
            .w_full()
            .child(self.anchor.layout_probe())
            .key_context(if open { "Completion" } else { "" })
            .capture_action(cx.listener(|this, _: &input::Up, _, cx| {
                if this.token.is_some() && !this.input.read(cx).is_composing() {
                    this.step(-1, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Down, _, cx| {
                if this.token.is_some() && !this.input.read(cx).is_composing() {
                    this.step(1, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Submit, window, cx| {
                if this.token.is_some() && !this.input.read(cx).is_composing() {
                    if !this.choices.is_empty() {
                        this.pick(this.active, window, cx);
                    } else {
                        this.dismiss(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &Accept, window, cx| {
                this.pick(this.active, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &Dismiss, _, cx| {
                this.dismiss(cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &SwitchTab, _, cx| {
                // The next tab of the open menu, round.
                let tabs: Vec<MenuTab> = (this.tab_counts.iter())
                    .flatten()
                    .map(|(t, _)| *t)
                    .collect();
                if let Some(ix) = tabs.iter().position(|t| *t == this.tab) {
                    this.show_tab(tabs[(ix + 1) % tabs.len()], cx);
                }
                cx.stop_propagation();
            }))
            .child(self.input.clone());
        if let Some((panel, _)) = &self.mcp_panel {
            root = root.child(crate::modal::window_overlay(window, panel.clone()));
        }
        if let Some((dialog, _)) = &self.mcp_sign_in {
            root = root.child(crate::modal::window_overlay(window, dialog.clone()));
        }
        if open {
            let slash = self.tab_counts.is_some()
                && matches!(self.tab, MenuTab::Commands | MenuTab::Skills);
            let tabbed = self.tab_counts.is_some();
            let mut rows = Vec::with_capacity(self.choices.len() + 8);
            for (ix, choice) in self.choices.iter().enumerate() {
                let new_section = ix == 0 || self.choices[ix - 1].group != choice.group;
                if self.grouped && new_section && !choice.group.is_empty() {
                    rows.push(
                        div()
                            .px_2()
                            .pt(px(if ix == 0 { 2. } else { 10. }))
                            .pb_1()
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(content(0.42))
                            .child(choice.group.clone())
                            .into_any_element(),
                    );
                }
                let (icon_path, icon_color) = choice.icon();
                let selected = ix == self.active;
                let compact = slash;
                rows.push(
                    div()
                        .id(("completion-row", ix))
                        .role(Role::ListItem)
                        .aria_label(choice.label.clone())
                        .px_2()
                        .py(px(if compact { 5. } else { 6. }))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .bg(if selected { content(0.1) } else { content(0.) })
                        .hover(|s| s.bg(content(0.07)))
                        .child(
                            div()
                                .size(px(if compact { 24. } else { 30. }))
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .bg(content(0.05))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if choice.file {
                                    crate::file_icons::file_type_icon(
                                        &choice.label,
                                        false,
                                        false,
                                        16.,
                                    )
                                } else {
                                    icon(icon_path, if compact { 14. } else { 16. })
                                        .text_color(icon_color)
                                        .into_any_element()
                                }),
                        )
                        .map(|row| {
                            if compact {
                                // What to type, then what it does in up to
                                // two lines, as Claude Code lists them.
                                row.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_start()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .min_w(px(150.))
                                                .max_w(px(260.))
                                                .truncate()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_size(px(13.))
                                                .text_color(content(0.92))
                                                .child(choice.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .pt(px(1.))
                                                .line_clamp(2)
                                                .text_ellipsis()
                                                .text_size(px(12.))
                                                .line_height(px(16.))
                                                .text_color(content(if selected {
                                                    0.55
                                                } else {
                                                    0.42
                                                }))
                                                .child(choice.detail.clone()),
                                        ),
                                )
                                .when(
                                    !self.grouped && !choice.group.is_empty(),
                                    |row| {
                                        row.child(
                                            div()
                                                .flex_shrink_0()
                                                .max_w(px(140.))
                                                .truncate()
                                                .px_1p5()
                                                .rounded(px(4.))
                                                .bg(content(0.05))
                                                .text_size(px(10.5))
                                                .text_color(content(0.45))
                                                .child(choice.group.clone()),
                                        )
                                    },
                                )
                            } else {
                                row.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .truncate()
                                                .child(choice.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(content(0.45))
                                                .truncate()
                                                .child(choice.detail.clone()),
                                        ),
                                )
                            }
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| this.pick(ix, window, cx)))
                        .into_any_element(),
                );
            }
            let weak = cx.weak_entity();
            let title = if self.mcp_query().is_some() {
                "MCP SERVERS"
            } else if self
                .token
                .as_ref()
                .is_some_and(|t| t.trigger == Trigger::Mention)
            {
                "FILES & NOTES"
            } else {
                "COMMANDS & SKILLS"
            };
            let anchor = if self.composer_anchor.get().is_some() {
                self.composer_anchor.clone()
            } else {
                self.anchor.clone()
            };
            let bounds = anchor.get().unwrap_or_default();
            let width = bounds
                .size
                .width
                .as_f32()
                .min((window.viewport_size().width.as_f32() - 16.).max(0.));
            let gap = 6.;
            // Measure from the conversation's top, rather than the window's,
            // so a centered composer's menu cannot cover the session tabs.
            let top = self.container_anchor.get().map_or(0., |b| b.top().as_f32());
            let max_height = (bounds.top().as_f32() - top - gap - 8.).clamp(0., 400.);
            let (anchor, side, width, max_height) = if self.inline_field {
                let caret = self.input.read(cx).cursor_anchor().unwrap_or(bounds);
                let above = (caret.top().as_f32() - gap - 8.).max(0.);
                let below =
                    (window.viewport_size().height.as_f32() - caret.bottom().as_f32() - gap - 8.)
                        .max(0.);
                let (y, side, room) = if below >= above {
                    (caret.bottom(), Side::Bottom, below)
                } else {
                    (caret.top(), Side::Top, above)
                };
                (
                    Anchor::Point(gpui::point(caret.left(), y)),
                    side,
                    width.min(400.),
                    room.min(400.),
                )
            } else {
                (Anchor::Slot(anchor), Side::Top, width, max_height)
            };
            root = root.child(
                popover("composer-completions", anchor)
                    .side(side)
                    .gap(gap)
                    .width(width)
                    .max_height(max_height)
                    .on_dismiss(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.dismiss(cx));
                    })
                    .child(
                        div()
                            .id("composer-completion-list")
                            .debug_selector(|| "composer-completion-list".into())
                            .role(Role::ListBox)
                            .aria_label(title)
                            .p_2()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .map(|list| match self.tab_counts.clone() {
                                Some(counts) => list.child(self.tab_bar(&counts, cx)),
                                None => list.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_2()
                                        .py_1()
                                        .text_size(px(10.))
                                        .text_color(content(0.4))
                                        .child(title),
                                ),
                            })
                            .child(
                                div()
                                    .id("composer-completion-rows")
                                    .min_h_0()
                                    .max_h(px(320.))
                                    .pr_1()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .children(rows),
                            )
                            .when(self.choices.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px_2()
                                        .py_3()
                                        .text_size(px(12.))
                                        .text_color(content(0.45))
                                        .child(SharedString::from(if self.loading {
                                            "Loading…".to_owned()
                                        } else if self.tab_counts.is_some()
                                            && self.tab != MenuTab::Commands
                                            && self.tab != MenuTab::Files
                                        {
                                            self.tab.empty().to_owned()
                                        } else {
                                            self.error
                                                .clone()
                                                .unwrap_or_else(|| "No matches".into())
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .mt_1()
                                    .px_2()
                                    .pt_1p5()
                                    .pb_1()
                                    .border_t_1()
                                    .border_color(content(0.07))
                                    .text_size(px(10.))
                                    .text_color(content(0.35))
                                    .child(if tabbed {
                                        "↑ ↓ navigate    ↵ / Tab select    ⇧Tab switch list    Esc dismiss"
                                    } else {
                                        "↑ ↓ navigate    ↵ / Tab select    Esc dismiss"
                                    }),
                            ),
                    ),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, WindowHandle};
    fn window(cx: &mut TestAppContext) -> WindowHandle<Completion> {
        let window = cx.update(|cx| {
            input::bind(cx);
            bind(cx);
            crate::popover::bind(cx);
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let input = cx.new(input::Input::new);
                    let mut completion = Completion::new(input, "/not-a-real-project".into(), cx);
                    completion.loaded = Some(Instant::now());
                    completion
                })
            })
            .unwrap()
        });
        window
            .update(cx, |v, w, cx| w.focus(&v.input.focus_handle(cx), cx))
            .unwrap();
        cx.run_until_parked();
        window
    }
    #[gpui::test]
    fn a_new_claude_chat_offers_the_projects_command_files(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let commands = dir.path().join(".claude/commands");
        std::fs::create_dir_all(&commands).unwrap();
        std::fs::write(
            commands.join("backend-review.md"),
            "---\ndescription: Review the backend.\n---\nBody\n",
        )
        .unwrap();
        let window = window(cx);
        let offered = |cx: &mut TestAppContext, text: &str| {
            let text = text.to_owned();
            window
                .update(cx, |view, _, cx| {
                    view.input.update(cx, |input, cx| input.set_text(text, cx));
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |view, _, cx| {
                    // The user's own skills are listed too, in the other tab;
                    // only ours matter.
                    let mut offered = Vec::new();
                    for tab in [MenuTab::Commands, MenuTab::Skills] {
                        view.show_tab(tab, cx);
                        if view.tab != tab {
                            continue;
                        }
                        offered.extend(
                            view.choices
                                .iter()
                                .filter(|c| c.insertion == "/backend-review")
                                .map(|c| (c.insertion.clone(), c.detail.to_string())),
                        );
                    }
                    view.tab_pinned = false;
                    offered
                })
                .unwrap()
        };
        window
            .update(cx, |view, _, cx| {
                view.set_provider("claude", cx);
                view.set_cwd(&dir.path().to_string_lossy(), cx);
            })
            .unwrap();
        // Nothing has been sent, so Claude has reported no commands yet.
        let review = (
            "/backend-review".to_owned(),
            "Review the backend.".to_owned(),
        );
        assert_eq!(offered(cx, "/backend"), std::slice::from_ref(&review));
        // Once it has, by name alone, the file still gives the description.
        window
            .update(cx, |view, _, cx| {
                let reported = |name: &str| socode_core::provider::NativeCommand {
                    name: name.into(),
                    description: String::new(),
                    invocation: name.into(),
                    source: socode_core::provider::Kind::Claude,
                    origin: None,
                    aliases: Vec::new(),
                    input_hint: None,
                    subcommands: Vec::new(),
                };
                view.set_native_commands(vec![reported("backend-review"), reported("init")], cx);
            })
            .unwrap();
        assert_eq!(offered(cx, "/backend"), [review]);
        // Another provider does not run Claude's commands.
        window
            .update(cx, |view, _, cx| view.set_provider("codex", cx))
            .unwrap();
        assert!(offered(cx, "/backend").is_empty());
    }
    #[gpui::test]
    fn bare_slash_prioritizes_local_modes_and_typing_filters_skills(cx: &mut TestAppContext) {
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                view.skills = ["zebra", "alpha"]
                    .into_iter()
                    .map(|name| DiscoveredSkill {
                        name: name.into(),
                        description: String::new(),
                        path: format!("/skills/{name}/SKILL.md"),
                        scope: "project".into(),
                        source: "codex".into(),
                    })
                    .collect();
                view.input
                    .update(cx, |input, cx| input.set_text("/".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                let commands: Vec<_> = view.choices.iter().map(|c| c.insertion.as_str()).collect();
                assert_eq!(
                    commands,
                    [
                        "/draft",
                        "/orchestrator",
                        "/operator",
                        "/plan",
                        "/btw",
                        "/compact",
                        "/add-to-folder",
                        "/connectsession",
                        "/mcp",
                        "/stage",
                        "/commit",
                        "/visualize",
                    ]
                );
                assert_eq!(view.tab, MenuTab::Commands);
                assert_eq!(
                    view.tab_counts,
                    Some(vec![(MenuTab::Commands, 12), (MenuTab::Skills, 2)])
                );
                // The skills have their own tab, under their section.
                view.show_tab(MenuTab::Skills, cx);
                let skills: Vec<_> = view
                    .choices
                    .iter()
                    .map(|c| (c.insertion.as_str(), c.group.as_str()))
                    .collect();
                assert_eq!(skills, [("/alpha", "Project"), ("/zebra", "Project")]);
                view.input
                    .update(cx, |input, cx| input.set_text("/alpha".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                // Typing a skill's name shows the Skills tab on its own.
                assert_eq!(view.tab, MenuTab::Skills);
                assert_eq!(view.choices.len(), 1);
                assert_eq!(view.choices[0].insertion, "/alpha");
            })
            .unwrap();
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("/o".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert_eq!(view.choices[0].insertion, "/operator");
                assert_eq!(view.choices[1].insertion, "/orchestrator");
            })
            .unwrap();
    }
    #[gpui::test]
    fn skills_are_grouped_by_project_personal_and_plugin(cx: &mut TestAppContext) {
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                let skill = |name: &str, scope: &str| DiscoveredSkill {
                    name: name.into(),
                    description: format!("About {name}"),
                    path: format!("/skills/{name}/SKILL.md"),
                    scope: scope.into(),
                    source: "claude".into(),
                };
                view.skills = vec![
                    skill("review:deep", "user"),
                    skill("notes", "user"),
                    skill("release", "project"),
                    skill("review:quick", "user"),
                ];
                view.input
                    .update(cx, |input, cx| input.set_text("/".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "shift-tab");
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.tab, MenuTab::Skills);
                let rows: Vec<_> = view
                    .choices
                    .iter()
                    .map(|c| (c.group.as_str(), c.label.as_str()))
                    .collect();
                assert_eq!(
                    rows,
                    [
                        ("Project", "/release"),
                        ("Personal", "/notes"),
                        ("review", "/review:deep"),
                        ("review", "/review:quick"),
                    ]
                );
                // Each section adds its header row above its first skill.
                assert_eq!(view.row_index(0), 1);
                assert_eq!(view.row_index(2), 5);
                assert_eq!(view.row_index(3), 6);
                // A query ranks flat, and picking keeps the plugin's name.
                view.input
                    .update(cx, |input, cx| input.set_text("/quick".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "enter");
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.input.read(cx).content, "/review:quick ");
                assert_eq!(view.tab, MenuTab::Commands);
            })
            .unwrap();
    }
    #[gpui::test]
    fn a_users_skill_wins_over_the_git_command_of_its_name(cx: &mut TestAppContext) {
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                assert!(!view.has_user_command("commit"));
                view.skills = vec![DiscoveredSkill {
                    name: "commit".into(),
                    description: "My own commit flow".into(),
                    path: "/skills/commit/SKILL.md".into(),
                    scope: "project".into(),
                    source: "claude".into(),
                }];
                assert!(view.has_user_command("Commit"));
                assert!(!view.has_user_command("stage"));
                view.input
                    .update(cx, |input, cx| input.set_text("/commit".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                let commit: Vec<_> = view
                    .choices
                    .iter()
                    .filter(|c| c.insertion == "/commit")
                    .map(|c| c.detail.as_str())
                    .collect();
                assert_eq!(commit, ["My own commit flow"]);
            })
            .unwrap();
    }
    #[gpui::test]
    fn slash_accept_keeps_input_focus_and_does_not_submit(cx: &mut TestAppContext) {
        let window = window(cx);
        let submitted = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = submitted.clone();
        let _submission = window
            .update(cx, |v, _, cx| {
                cx.subscribe(&v.input, move |_, _, _: &input::Submitted, _| {
                    count.set(count.get() + 1)
                })
            })
            .unwrap();
        window
            .update(cx, |v, _, cx| {
                v.input.update(cx, |i, cx| i.set_text("/pla".into(), cx))
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "enter");
        cx.run_until_parked();
        window
            .update(cx, |v, w, cx| {
                assert_eq!(v.input.read(cx).content, "/plan ");
                assert!(v.token.is_none());
                assert!(v.input.focus_handle(cx).is_focused(w));
            })
            .unwrap();
        assert_eq!(submitted.get(), 0);
    }
    #[gpui::test]
    fn visualize_completion_inserts_a_command_without_selecting_a_mode(cx: &mut TestAppContext) {
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("/vis".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert_eq!(view.choices[0].insertion, "/visualize");
                assert_eq!(view.choices[0].mode, None);
            })
            .unwrap();
        cx.simulate_keystrokes(window.into(), "enter");
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.input.read(cx).content, "/visualize ");
            })
            .unwrap();
    }
    #[gpui::test]
    fn compact_completion_inserts_a_local_command_without_mode_selection(cx: &mut TestAppContext) {
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("/comp".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "enter");
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.input.read(cx).content, "/compact ")
            })
            .unwrap();
    }
    #[gpui::test]
    fn mcp_selection_replaces_the_command_and_only_present_tags_add_context(
        cx: &mut TestAppContext,
    ) {
        let window = window(cx);
        window
            .update(cx, |view, window, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("@mcp/".into(), cx));
                view.loading = true;
                view.mcp = vec![socode_core::mcp::McpConnection {
                    provider: "codex".into(),
                    name: "docs".into(),
                    scope: "project".into(),
                    config_path: "/repo/config.toml".into(),
                    transport: "stdio".into(),
                    enabled: true,
                }];
                view.token = view.input.read(cx).completion_token();
                view.rank();
                view.pick(0, window, cx);
                assert_eq!(view.input.read(cx).content, "@mcp/docs ");
                assert!(
                    view.prepare_prompt("Use @mcp/docs.")
                        .starts_with("MCP context: Use the configured server ")
                );
                assert_eq!(
                    view.prepare_prompt("Use @mcp/docs-extra"),
                    "Use @mcp/docs-extra"
                );
                assert_eq!(view.prepare_prompt("Ordinary request"), "Ordinary request");
                assert_eq!(view.prepare_prompt("> Use @mcp/docs"), "> Use @mcp/docs");
                assert_eq!(
                    view.prepare_prompt("Quote:\n  > @mcp/docs\nOrdinary request"),
                    "Quote:\n  > @mcp/docs\nOrdinary request"
                );
            })
            .unwrap();
    }
    #[gpui::test]
    fn the_mcp_command_opens_the_panel_and_its_mention_lands_in_the_message(
        cx: &mut TestAppContext,
    ) {
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                view.mcp_status_loading = true;
                view.input
                    .update(cx, |input, cx| input.set_text("/mc".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, window, cx| {
                let ix = view
                    .choices
                    .iter()
                    .position(|c| c.insertion == "/mcp")
                    .expect("/mcp is offered");
                assert_eq!(view.choices[ix].label, "/mcp");
                view.pick(ix, window, cx);
                assert_eq!(view.input.read(cx).content, "");
                assert!(view.mcp_panel.is_some());
                assert!(view.choices.is_empty());
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("Draw a logo".into(), cx));
                let server = socode_core::mcp::McpConnection {
                    provider: "claude".into(),
                    name: "recraft".into(),
                    scope: "user".into(),
                    config_path: String::new(),
                    transport: "stdio".into(),
                    enabled: true,
                };
                let (panel, _) = view.mcp_panel.as_ref().unwrap();
                panel.update(cx, |_, cx| {
                    cx.emit(crate::mcp_panel::McpPanelEvent::Mention(server))
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert!(view.mcp_panel.is_none());
                assert_eq!(view.input.read(cx).content, "Draw a logo @mcp/recraft ");
                assert!(
                    view.prepare_prompt("Draw a logo @mcp/recraft ")
                        .starts_with("MCP context: Use the configured server \"recraft\"")
                );
                // Sending `/mcp` on its own opens the panel too.
                view.input
                    .update(cx, |input, cx| input.set_text("/mcp".into(), cx));
                view.open_mcp(cx);
                assert_eq!(view.input.read(cx).content, "");
                assert!(view.mcp_panel.is_some());
            })
            .unwrap();
    }
    #[gpui::test]
    fn mcp_list_shows_claude_status_and_offers_sign_in(cx: &mut TestAppContext) {
        use socode_core::mcp::{Health, McpConnection, ServerStatus};
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                view.provider = socode_core::provider::Kind::Claude;
                view.loading = true;
                // Already "loading", so the test never runs `claude mcp list`.
                view.mcp_status_loading = true;
                view.mcp = vec![McpConnection {
                    provider: "claude".into(),
                    name: "sentry".into(),
                    scope: "local".into(),
                    config_path: "/home/.claude.json".into(),
                    transport: "http".into(),
                    enabled: true,
                }];
                let status = |name: &str, transport: &str, source: &str, health| ServerStatus {
                    name: name.into(),
                    transport: transport.into(),
                    source: source.into(),
                    health,
                    detail: String::new(),
                    target: String::new(),
                };
                view.mcp_status = vec![
                    status("sentry", "http", "", Health::NeedsAuthentication),
                    status(
                        "claude.ai Notion",
                        "claude.ai",
                        "claude.ai",
                        Health::Connected,
                    ),
                ];
                view.input
                    .update(cx, |input, cx| input.set_text("@mcp/".into(), cx));
                view.token = view.input.read(cx).completion_token();
                view.rank();
                let rows: Vec<_> = view
                    .choices
                    .iter()
                    .map(|c| (c.label.as_str(), c.sign_in, c.detail.as_str()))
                    .collect();
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0].0, "sentry", "needing sign-in sorts first");
                assert!(rows[0].1);
                assert!(rows[0].2.contains("Needs authentication"));
                assert_eq!(rows[1].0, "claude.ai Notion");
                assert!(!rows[1].1);
                assert!(rows[1].2.contains("claude.ai · Connected"));

                // Typing after `@mcp/` filters the list.
                view.input
                    .update(cx, |input, cx| input.set_text("@mcp/noti".into(), cx));
                view.token = view.input.read(cx).completion_token();
                view.rank();
                let labels: Vec<_> = view.choices.iter().map(|c| c.label.as_str()).collect();
                assert_eq!(labels, ["claude.ai Notion"]);
            })
            .unwrap();
    }
    #[gpui::test]
    fn ime_composition_does_not_open_a_picker_or_send(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler;
        let window = window(cx);
        window
            .update(cx, |v, w, cx| {
                v.input.update(cx, |i, cx| {
                    i.replace_and_mark_text_in_range(None, "/pla", None, w, cx)
                })
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "enter");
        cx.run_until_parked();
        window
            .update(cx, |v, _, cx| {
                assert!(v.input.read(cx).is_composing());
                assert!(v.token.is_none());
                assert_eq!(v.input.read(cx).content, "/pla");
            })
            .unwrap();
    }
    #[gpui::test]
    fn mention_accept_replaces_only_the_caret_token_and_escape_dismisses(cx: &mut TestAppContext) {
        let window = window(cx);
        window
            .update(cx, |v, _, cx| {
                v.files = vec![ProjectFile {
                    name: "my file.rs".into(),
                    relative: "src/my file.rs".into(),
                    path: "/repo/src/my file.rs".into(),
                }];
                v.input.update(cx, |i, cx| {
                    i.set_text("Use @my trailing".into(), cx);
                    i.select_range(7..7, cx);
                });
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "tab");
        cx.run_until_parked();
        window
            .update(cx, |v, _, cx| {
                assert_eq!(v.input.read(cx).content, "Use @\"src/my file.rs\" trailing");
                v.input.update(cx, |i, cx| i.set_text("@my".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "escape");
        cx.run_until_parked();
        window
            .update(cx, |v, _, cx| {
                assert_eq!(v.input.read(cx).content, "@my");
                assert!(v.token.is_none());
            })
            .unwrap();
    }
    #[gpui::test]
    fn unique_file_names_insert_short_and_expand_on_send(cx: &mut TestAppContext) {
        let window = window(cx);
        let file = |relative: &str| ProjectFile {
            name: relative.rsplit('/').next().unwrap().into(),
            relative: relative.into(),
            path: format!("/repo/{relative}"),
        };
        window
            .update(cx, |v, _, cx| {
                v.files = vec![
                    file("app/apps/README.md"),
                    file("src/mod.rs"),
                    file("lib/mod.rs"),
                ];
                v.short_mentions = short_mentions(&v.files);
                v.input.update(cx, |i, cx| {
                    i.set_text("@READ".into(), cx);
                    i.select_range(5..5, cx);
                });
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "tab");
        cx.run_until_parked();
        window
            .update(cx, |v, _, cx| {
                assert_eq!(v.input.read(cx).content.trim_end(), "@README.md");
                assert_eq!(v.mention_label(&v.files[1]), "@src/mod.rs");
                assert_eq!(
                    v.expand_mentions("see @README.md and @src/mod.rs\n> @README.md"),
                    "see @app/apps/README.md and @src/mod.rs\n> @README.md"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_mention_menu_has_files_notes_and_sprint_tabs(cx: &mut TestAppContext) {
        use crate::sprint_board::model::tests::card;
        use socode_core::integrations::Provider;
        let window = window(cx);
        window
            .update(cx, |view, _, cx| {
                view.files = vec![ProjectFile {
                    name: "login.rs".into(),
                    path: "/p/src/login.rs".into(),
                    relative: "src/login.rs".into(),
                }];
                let mut fix = card("ENG-1", "Fix login redirect", Some("In Progress"));
                fix.url = "https://linear.app/acme/issue/ENG-1".into();
                fix.people = vec!["Zoë".into()];
                view.sprint_cards = Some((
                    Provider::Linear,
                    vec![fix, card("ENG-2", "Export CSV", Some("Todo"))],
                ));
                view.input
                    .update(cx, |input, cx| input.set_text("@".to_owned(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert_eq!(
                    view.tab_counts,
                    Some(vec![
                        (MenuTab::Files, 1),
                        (MenuTab::Notes, 0),
                        (MenuTab::Sprint, 2)
                    ])
                );
                assert_eq!(view.tab, MenuTab::Files);
                view.show_tab(MenuTab::Sprint, cx);
                let labels: Vec<_> = view.choices.iter().map(|c| c.label.clone()).collect();
                assert_eq!(labels, ["Fix login redirect", "Export CSV"]);
                assert_eq!(view.choices[0].detail, "ENG-1 · In Progress · Zoë");
                // Typing searches the open tab's cards by title or id.
                view.input
                    .update(cx, |input, cx| input.set_text("@csv".to_owned(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, window, cx| {
                assert_eq!(view.tab, MenuTab::Sprint, "a chosen tab stays");
                assert_eq!(view.choices.len(), 1);
                view.show_tab(MenuTab::Sprint, cx);
                let ix = view
                    .choices
                    .iter()
                    .position(|c| c.insertion == "@sprint/ENG-2")
                    .unwrap();
                view.pick(ix, window, cx);
                assert_eq!(view.input.read(cx).content.as_str(), "@sprint/ENG-2 ");
                let prompt = view.with_sprint_cards("Look at @sprint/ENG-1 please");
                assert!(prompt.contains("Sprint cards mentioned (Linear):"), "{prompt}");
                assert!(
                    prompt.contains(
                        "- @sprint/ENG-1: Fix login redirect (status In Progress; assigned to Zoë) https://linear.app/acme/issue/ENG-1"
                    ),
                    "{prompt}"
                );
                assert!(!prompt.contains("ENG-2"), "only the cards named");
                // Without a sprint board, no Sprint tab.
                view.sprint_cards = None;
                view.input
                    .update(cx, |input, cx| input.set_text("@".to_owned(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                let tabs: Vec<_> = (view.tab_counts.iter())
                    .flatten()
                    .map(|(t, _)| *t)
                    .collect();
                assert_eq!(tabs, [MenuTab::Files, MenuTab::Notes]);
            })
            .unwrap();
    }
}
