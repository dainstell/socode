//! App-wide preferences the Settings pages edit. Defaults are the React
//! app's (`settings.ts`, `appearance.ts`, `displayPrefs.ts`, `sounds.ts`).
use serde::{Deserialize, Serialize};
use socode_core::provider::Kind;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Preferences {
    // General
    pub sounds: bool,
    pub notifications: bool,
    pub project_notifications: serde_json::Value,
    pub notification_projects: serde_json::Value,
    /// Where files opened before tab groups: still read and saved so older
    /// builds keep their choice, but every file is its own pane now.
    pub file_tabs: String,
    pub file_word_wrap: bool,
    pub file_view_mode: String,
    pub tab_animations: bool,
    /// Closing a session tab: "ask", "archive" (it leaves the sidebar too)
    /// or "keep" (only the tab closes; the session stays in the sidebar).
    pub close_session_tab: String,
    pub notes: bool,
    pub quick_composer: bool,
    /// Global search floats as a command panel instead of opening a page.
    pub search_panel: bool,
    pub working_agents: bool,
    pub close_to_tray: bool,
    /// Running an action shows the terminal it runs in.
    pub action_opens_terminal: bool,
    /// Anonymous usage counts (docs/native/privacy.md): the
    /// update check and a heartbeat carry a random install id, the version,
    /// the macOS version and the architecture. On by default; mirrored into
    /// the data folder for `socode_core::telemetry`.
    pub share_usage_counts: bool,
    /// The terminal's text size in points.
    pub terminal_font_size: u32,
    /// Lines of history each new terminal keeps above the screen.
    pub terminal_scrollback: u32,
    /// Selecting text in a terminal copies it.
    pub terminal_copy_on_select: bool,
    // Appearance
    pub theme: String,
    pub wayland_window_decorations: bool,
    /// The Dock icon: "dark" (the bundle's) or "light".
    pub app_icon: String,
    pub workspace_theme: String,
    // Retain the legacy inset-only key when reading and saving preferences.
    // Window materials now use the shared opacity and main-pane glass values.
    pub inset_glass: bool,
    pub accent_color: Option<String>,
    pub diff_palette: String,
    pub theme_hue: u32,
    pub theme_saturation: u32,
    pub theme_dark_lightness: u32,
    pub sidebar_opacity: u32,
    // Retain the saved value for compatibility; native window blur is fixed.
    pub sidebar_blur: u32,
    pub body_glass: bool,
    pub chat_background: Option<String>,
    pub chat_background_effect: String,
    pub chat_background_scope: String,
    pub chat_background_empty: u32,
    pub chat_background_session: u32,
    pub collapsed_project_rail: String,
    /// The apps offered under each project in the tree: "inbox", "notes", "database".
    pub project_apps: Vec<String>,
    /// Which apps `project_apps` was last updated for, so an app added later is
    /// offered once to saved preferences and then left to the user.
    #[serde(default)]
    pub project_apps_rev: u32,
    /// Where each sidebar app sits, in the order the rail shows them: on
    /// every project's row, at the top of the sidebar, or in the rail's
    /// More menu. Replaces `project_apps` and the workspace's per-app
    /// switches, which pulled against each other.
    pub sidebar_apps: Vec<SidebarApp>,
    /// 1: `sidebar_apps` was built from `project_apps` and the workspace's
    /// switches.
    #[serde(default)]
    pub sidebar_layout_rev: u32,
    /// The search field at the top of the sidebar.
    pub sidebar_search: bool,
    /// The live agents preview under the sidebar.
    pub sidebar_activity: bool,
    /// Single-line session cards in the Focused layout's session list.
    pub compact_session_cards: bool,
    pub ui_scale: u32,
    pub show_excluded_files: bool,
    /// Which default `show_excluded_files` was last migrated to, so the switch
    /// to showing ignored files by default reaches saved preferences once.
    #[serde(default)]
    pub show_excluded_files_rev: u32,
    /// The project tools and the terminal dock as icons on a bar along the
    /// window's right edge, instead of in the title bar's corner.
    pub tool_window_bar: bool,
    /// What the bar's menu took off it, by key (`shell::tool_bar`).
    pub tool_bar_hidden: Vec<String>,
    // Chat
    pub transcript_layout: String,
    pub anchor_prompts: bool,
    pub paced_reveal: bool,
    /// Tool groups stay closed, even while they run, until clicked open.
    pub collapse_tool_groups: bool,
    /// A finished reply folds its work under "worked for"; off keeps the
    /// text and tool groups inline.
    pub fold_finished_work: bool,
    pub follow_up: String,
    pub model_controls: String,
    pub autocorrect: bool,
    pub format_on_save: bool,
    pub autosave: bool,
    pub diff_view: String,
    pub composer_mascot: bool,
    /// What fills an empty session: "ink", "games" or "none".
    pub empty_session: String,
    // Providers
    pub show_remaining_usage: bool,
    pub mask_emails: bool,
    /// Agent processes kept running between turns, across conversations
    /// (Settings → Performance); 0 starts a process for every turn.
    pub idle_agents: u32,
    /// Minutes an idle agent waits for its conversation's next turn before
    /// it stops; 0 never stops it for being idle.
    pub idle_agent_minutes: u32,
    pub claude_hooks: bool,
    /// Start Claude Code with its Chrome integration.
    pub claude_chrome: bool,
    /// Agents get the code tools: language servers, runs and the debugger.
    pub code_agents: bool,
    /// Every web link clicked in a reply or a terminal opens in a browser
    /// pane. Off, only local addresses do and the rest go to the user's own
    /// browser.
    pub browser_all_links: bool,
    /// Link routing rules (docs/native/modes.md §Link routing), tried in
    /// order before `browser_all_links` and the default rule decide.
    pub browser_link_routes: Vec<crate::shell::browser_links::LinkRoute>,
    /// `browser_all_links` was chosen: on the Settings page, or in the
    /// question the first reply link that would leave SOCode asks.
    pub browser_links_asked: bool,
    /// Tools outside SOCode (Playwright, dev-browser) may connect to the
    /// browser over CDP. On by default.
    pub browser_external_cdp: bool,
    /// Which default `browser_external_cdp` was last set to, so saved
    /// preferences get the new default once and the user's choice after.
    #[serde(default)]
    pub browser_external_cdp_rev: u32,
    /// Browser Battery Saver: on a low battery, pages out
    /// of sight freeze; the shown page and agents' pages keep full speed.
    /// On by default.
    pub browser_battery_saver: bool,
    /// Memory Saver: a page out of sight and unused for
    /// this many minutes is discarded, and loads again when shown. 0 is
    /// off; 30 by default.
    pub browser_memory_saver: u32,
    /// The browser's password manager: offers to save
    /// sign-ins and suggests saved logins on sign-in forms. On by default.
    pub browser_offer_passwords: bool,
    /// A video playing with sound opens in Picture in Picture when its tab
    /// is left, and comes back when the tab shows again. On by default.
    pub browser_auto_pip: bool,
    /// Sites that open with WebKit instead of Chromium, for their DRM
    /// protected media (`browser/webkit.rs`): "spotify.com" and its
    /// subdomains.
    pub browser_webkit_sites: Vec<String>,
    /// Protected media sites whose offer to switch to WebKit was turned
    /// down: it does not come back.
    pub browser_webkit_declined: Vec<String>,
    /// Experimental: report SOCode instead of `sdk-cli` as Claude's entrypoint.
    pub claude_entrypoint: bool,
    pub binary_paths: HashMap<String, String>,
    pub disabled_skill_paths: Vec<String>,
    pub skill_source_paths: Vec<String>,
    pub default_provider: Option<String>,
    pub default_models: HashMap<String, String>,
    pub hidden_providers: Vec<String>,
    pub project_providers: HashMap<String, ProviderDefaults>,
    pub favorite_models: Vec<ModelChoice>,
    pub recent_models: Vec<ModelChoice>,
    /// The options last used in the Merge window, offered again next time.
    pub merge_options: socode_core::scm::MergeOptions,
    pub model_picker_tab: Option<String>,
    /// The last access mode picked in a composer; new chats start with it.
    pub default_access: Option<String>,
    /// Last explicit effort choice for each provider, shared across projects.
    pub provider_efforts: HashMap<String, String>,
    /// The model for session titles, branch names, commit messages and pull
    /// requests; `None` lets each use its own harness's quick model.
    pub background_model: Option<ModelChoice>,
    /// Chats (`crate::chats`) at the top of the project rail. Off hides it
    /// everywhere; its conversations stay in history.
    pub chats: bool,
    /// The onboarding was finished (or this install predates it). A fresh
    /// install starts without it and opens the onboarding instead of a
    /// project picked for the user; saved preferences without the key are
    /// an install from before the onboarding, which counts as done.
    pub onboarded: bool,
    // Monos
    pub monos: bool,
    pub rail_monos_pinned: bool,
    pub mono_menu_bar_icon: bool,
    // Keep computer awake: "on", "agent" (while an agent works) or "off".
    pub keep_awake: String,
    // Archive
    pub show_archived: bool,
    // Keybindings: a changed shortcut, or `None` for a disabled one.
    pub keybindings: HashMap<String, Option<String>>,
}

pub(crate) const UI_SCALE_PERCENTS: [u32; 17] = [
    50, 60, 70, 80, 85, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200,
];

impl Default for Preferences {
    fn default() -> Self {
        Self {
            sounds: true,
            notifications: false,
            project_notifications: serde_json::json!({}),
            notification_projects: serde_json::json!([]),
            file_tabs: "pane".into(),
            file_word_wrap: true,
            file_view_mode: "preview".into(),
            tab_animations: false,
            close_session_tab: "ask".into(),
            notes: true,
            quick_composer: true,
            search_panel: false,
            working_agents: true,
            close_to_tray: true,
            action_opens_terminal: true,
            share_usage_counts: true,
            terminal_font_size: 13,
            terminal_scrollback: 2000,
            terminal_copy_on_select: false,
            theme: "dark".into(),
            wayland_window_decorations: true,
            app_icon: "dark".into(),
            workspace_theme: "default".into(),
            inset_glass: true,
            accent_color: None,
            diff_palette: "default".into(),
            theme_hue: 240,
            theme_saturation: 0,
            theme_dark_lightness: 9,
            sidebar_opacity: 85,
            sidebar_blur: 24,
            body_glass: true,
            chat_background: None,
            chat_background_effect: "none".into(),
            chat_background_scope: "all".into(),
            chat_background_empty: 24,
            chat_background_session: 24,
            collapsed_project_rail: "compact".into(),
            project_apps: vec![
                "inbox".into(),
                "notes".into(),
                "database".into(),
                "api".into(),
                "redis".into(),
            ],
            project_apps_rev: PROJECT_APPS_REV,
            sidebar_apps: SidebarApp::defaults(),
            sidebar_layout_rev: 0,
            sidebar_search: true,
            sidebar_activity: true,
            compact_session_cards: true,
            ui_scale: 100,
            show_excluded_files: true,
            show_excluded_files_rev: SHOW_EXCLUDED_FILES_REV,
            tool_window_bar: false,
            tool_bar_hidden: Vec::new(),
            transcript_layout: "chat".into(),
            anchor_prompts: true,
            paced_reveal: true,
            collapse_tool_groups: false,
            fold_finished_work: true,
            follow_up: "steer".into(),
            model_controls: "menu".into(),
            autocorrect: false,
            format_on_save: true,
            autosave: false,
            diff_view: "editor".into(),
            composer_mascot: true,
            empty_session: "ink".into(),
            show_remaining_usage: false,
            mask_emails: true,
            idle_agents: 3,
            idle_agent_minutes: socode_core::provider::DEFAULT_IDLE_MINUTES as u32,
            claude_hooks: true,
            claude_chrome: false,
            code_agents: true,
            browser_all_links: false,
            browser_link_routes: Vec::new(),
            browser_links_asked: false,
            browser_external_cdp: true,
            browser_external_cdp_rev: BROWSER_EXTERNAL_CDP_REV,
            browser_battery_saver: true,
            browser_memory_saver: crate::browser::lifecycle::DEFAULT_DISCARD_MINUTES,
            browser_offer_passwords: true,
            browser_auto_pip: true,
            browser_webkit_sites: Vec::new(),
            browser_webkit_declined: Vec::new(),
            claude_entrypoint: false,
            binary_paths: HashMap::new(),
            disabled_skill_paths: Vec::new(),
            skill_source_paths: Vec::new(),
            default_provider: None,
            default_models: HashMap::new(),
            hidden_providers: Vec::new(),
            project_providers: HashMap::new(),
            favorite_models: Vec::new(),
            recent_models: Vec::new(),
            merge_options: Default::default(),
            model_picker_tab: None,
            default_access: None,
            provider_efforts: HashMap::new(),
            background_model: None,
            chats: false,
            onboarded: true,
            monos: true,
            rail_monos_pinned: false,
            mono_menu_bar_icon: true,
            keep_awake: "off".into(),
            show_archived: false,
            keybindings: HashMap::new(),
        }
    }
}

/// 1: the API app.
/// 2: the Redis app.
const PROJECT_APPS_REV: u32 = 2;
/// 1: the explorer shows ignored files by default.
const SHOW_EXCLUDED_FILES_REV: u32 = 1;
/// 1: external CDP connections became on by default.
const BROWSER_EXTERNAL_CDP_REV: u32 = 1;
/// 1: one place per sidebar app.
const SIDEBAR_LAYOUT_REV: u32 = 1;

/// Where a sidebar app sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SidebarPlace {
    /// An icon on every project's row; opens as that project's tab.
    Projects,
    /// A row at the top of the sidebar.
    Top,
    /// Only in the rail's More menu (⋯ beside Projects).
    Menu,
}

impl SidebarPlace {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Projects => "projects",
            Self::Top => "top",
            Self::Menu => "menu",
        }
    }
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        match id {
            "projects" => Some(Self::Projects),
            "top" => Some(Self::Top),
            "menu" => Some(Self::Menu),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SidebarApp {
    pub app: String,
    pub place: SidebarPlace,
}

/// Every sidebar app: id, label, icon, and whether it belongs to a project.
pub(crate) const SIDEBAR_APPS: [(&str, &str, &str, bool); 6] = [
    ("inbox", "Inbox", "inbox", true),
    ("notes", "Notes", "file", true),
    ("automations", "Automations", "zap", false),
    ("database", "Database", "database", true),
    ("api", "API", "api", true),
    ("redis", "Redis", "redis", true),
];

impl SidebarApp {
    fn defaults() -> Vec<Self> {
        SIDEBAR_APPS
            .iter()
            .map(|&(app, _, _, project)| Self {
                app: app.into(),
                place: if project {
                    SidebarPlace::Projects
                } else {
                    SidebarPlace::Top
                },
            })
            .collect()
    }
}

/// The sidebar switches an earlier build kept in the workspace, read once
/// to build `sidebar_apps`.
pub(crate) struct LegacySidebar {
    /// Apps whose row at the top was switched off.
    pub hidden_top: Vec<&'static str>,
    pub search: bool,
    pub activity: bool,
    pub compact: bool,
}

impl Default for LegacySidebar {
    fn default() -> Self {
        Self {
            hidden_top: Vec::new(),
            search: true,
            activity: true,
            compact: true,
        }
    }
}

impl Preferences {
    /// What a fresh install starts with, and what Restore defaults returns
    /// to. `Default` keeps the baseline that tests and older saves rely on.
    pub(crate) fn fresh_install() -> Self {
        Self {
            notifications: true,
            close_session_tab: "archive".into(),
            terminal_font_size: 12,
            terminal_scrollback: 100_000,
            terminal_copy_on_select: true,
            workspace_theme: "harbor".into(),
            theme_hue: 217,
            theme_saturation: 37,
            theme_dark_lightness: 7,
            ui_scale: 90,
            show_excluded_files: true,
            monos: false,
            mono_menu_bar_icon: false,
            onboarded: false,
            idle_agents: 5,
            // A fresh install keeps Automations in the More menu, as its
            // workspace once switched the row off, and Redis there too.
            sidebar_apps: SidebarApp::defaults()
                .into_iter()
                .map(|mut a| {
                    if a.app == "automations" || a.app == "redis" {
                        a.place = SidebarPlace::Menu;
                    }
                    a
                })
                .collect(),
            sidebar_layout_rev: SIDEBAR_LAYOUT_REV,
            ..Self::default()
        }
    }

    /// Offers apps added since these preferences were saved. Runs once per
    /// revision, so switching one off afterwards sticks.
    #[cfg(test)]
    pub(crate) fn migrate(&mut self) {
        self.migrate_with(&LegacySidebar::default());
    }

    /// `migrate`, with the sidebar switches the workspace saved.
    pub(crate) fn migrate_with(&mut self, legacy: &LegacySidebar) {
        if self.project_apps_rev < 1 {
            self.legacy_project_app("api");
        }
        if self.project_apps_rev < 2 {
            self.legacy_project_app("redis");
        }
        self.project_apps_rev = PROJECT_APPS_REV;
        if self.sidebar_layout_rev < 1 {
            self.sidebar_apps = SIDEBAR_APPS
                .iter()
                .map(|&(app, _, _, project)| SidebarApp {
                    app: app.into(),
                    place: if project && self.project_apps.iter().any(|a| a == app) {
                        SidebarPlace::Projects
                    } else if legacy.hidden_top.contains(&app) {
                        SidebarPlace::Menu
                    } else {
                        SidebarPlace::Top
                    },
                })
                .collect();
            self.sidebar_search = legacy.search;
            self.sidebar_activity = legacy.activity;
            self.compact_session_cards = legacy.compact;
        }
        self.sidebar_layout_rev = SIDEBAR_LAYOUT_REV;
        self.normalize_sidebar_apps();
        if self.show_excluded_files_rev < 1 {
            self.show_excluded_files = true;
        }
        self.show_excluded_files_rev = SHOW_EXCLUDED_FILES_REV;
        if self.browser_external_cdp_rev < 1 {
            self.browser_external_cdp = true;
        }
        self.browser_external_cdp_rev = BROWSER_EXTERNAL_CDP_REV;
    }

    /// Whether the tree offers this app ("inbox", "notes", "database") under each project.
    #[cfg(test)]
    pub(crate) fn project_app_shown(&self, app: &str) -> bool {
        self.sidebar_place(app) == SidebarPlace::Projects
    }

    /// Puts the app on every project's row, or (off) in the More menu.
    #[cfg(test)]
    pub(crate) fn set_project_app_shown(&mut self, app: &str, on: bool) {
        if on {
            self.set_sidebar_place(app, SidebarPlace::Projects);
        } else if self.project_app_shown(app) {
            self.set_sidebar_place(app, SidebarPlace::Menu);
        }
    }

    /// Where the app sits; an app the list lacks sits in the More menu.
    pub(crate) fn sidebar_place(&self, app: &str) -> SidebarPlace {
        self.sidebar_apps
            .iter()
            .find(|a| a.app == app)
            .map_or(SidebarPlace::Menu, |a| a.place)
    }

    /// Moves the app; one that belongs to no project goes to the top instead
    /// of onto project rows.
    pub(crate) fn set_sidebar_place(&mut self, app: &str, place: SidebarPlace) {
        let project = SIDEBAR_APPS.iter().any(|&(a, _, _, p)| a == app && p);
        let place = if place == SidebarPlace::Projects && !project {
            SidebarPlace::Top
        } else {
            place
        };
        match self.sidebar_apps.iter_mut().find(|a| a.app == app) {
            Some(slot) => slot.place = place,
            None => self.sidebar_apps.push(SidebarApp {
                app: app.into(),
                place,
            }),
        }
    }

    /// Moves the app `step` places in the shared order.
    pub(crate) fn move_sidebar_app(&mut self, app: &str, step: isize) {
        let Some(ix) = self.sidebar_apps.iter().position(|a| a.app == app) else {
            return;
        };
        let to = ix
            .saturating_add_signed(step)
            .min(self.sidebar_apps.len() - 1);
        let slot = self.sidebar_apps.remove(ix);
        self.sidebar_apps.insert(to, slot);
    }

    /// The apps in `place`, in order. Notes waits on its own switch.
    pub(crate) fn sidebar_apps_in(&self, place: SidebarPlace) -> Vec<&'static str> {
        self.sidebar_apps
            .iter()
            .filter(|a| a.place == place)
            .filter_map(|a| SIDEBAR_APPS.iter().find(|(id, ..)| *id == a.app))
            .map(|&(id, ..)| id)
            .filter(|id| *id != "notes" || self.notes)
            .collect()
    }

    /// Drops unknown apps and adds missing ones where they start out.
    fn normalize_sidebar_apps(&mut self) {
        self.sidebar_apps
            .retain(|a| SIDEBAR_APPS.iter().any(|(id, ..)| *id == a.app));
        let mut seen = Vec::new();
        self.sidebar_apps.retain(|a| {
            let new = !seen.contains(&a.app);
            seen.push(a.app.clone());
            new
        });
        for slot in SidebarApp::defaults() {
            if !self.sidebar_apps.iter().any(|a| a.app == slot.app) {
                self.sidebar_apps.push(slot);
            }
        }
    }

    /// The pre-`sidebar_apps` list, kept current for older builds.
    fn legacy_project_app(&mut self, app: &str) {
        self.project_apps.retain(|a| a != app);
        self.project_apps.push(app.to_owned());
        // Keep one order on disk whatever order they were switched in.
        let rank = |a: &String| {
            ["inbox", "notes", "database", "api", "redis"]
                .iter()
                .position(|x| x == a)
        };
        self.project_apps.sort_by_key(rank);
    }

    pub(crate) fn apply_workspace_theme(&mut self, id: String) {
        let color: gpui::Hsla = gpui::rgb(super::palette(&id, false).surface).into();
        self.theme_hue = (color.h * 360.).round() as u32;
        self.theme_saturation = (color.s * 100.).round() as u32;
        self.theme_dark_lightness = ((color.l * 100.).round() as u32).min(30);
        self.workspace_theme = id;
    }

    /// The color settings a project copies when it gets its own theme.
    pub(crate) fn project_theme(&self) -> socode_core::project_appearance::ProjectTheme {
        socode_core::project_appearance::ProjectTheme {
            workspace_theme: self.workspace_theme.clone(),
            accent_color: self.accent_color.clone(),
            hue: self.theme_hue,
            saturation: self.theme_saturation,
            dark_lightness: self.theme_dark_lightness,
        }
    }

    pub(crate) fn wayland_decorations(&self, compositor: &str) -> Option<gpui::WindowDecorations> {
        (compositor == "Wayland").then_some(if self.wayland_window_decorations {
            gpui::WindowDecorations::Server
        } else {
            gpui::WindowDecorations::Client
        })
    }

    /// SettingsView's Restore defaults: the Appearance page only.
    pub(crate) fn restore_appearance(&mut self) {
        let d = Self::fresh_install();
        self.theme = d.theme;
        self.wayland_window_decorations = d.wayland_window_decorations;
        self.app_icon = d.app_icon;
        self.accent_color = d.accent_color;
        self.workspace_theme = d.workspace_theme;
        self.sidebar_opacity = d.sidebar_opacity;
        self.sidebar_blur = d.sidebar_blur;
        self.theme_hue = d.theme_hue;
        self.theme_saturation = d.theme_saturation;
        self.theme_dark_lightness = d.theme_dark_lightness;
        self.body_glass = d.body_glass;
        self.inset_glass = d.inset_glass;
        self.show_excluded_files = d.show_excluded_files;
        self.tool_window_bar = d.tool_window_bar;
        self.chat_background_empty = d.chat_background_empty;
        self.chat_background_session = d.chat_background_session;
        self.chat_background_scope = d.chat_background_scope;
        self.diff_palette = d.diff_palette;
        self.chat_background_effect = d.chat_background_effect;
        self.chat_background = d.chat_background;
        self.ui_scale = d.ui_scale;
        self.collapsed_project_rail = d.collapsed_project_rail;
        self.project_apps = d.project_apps;
        self.sidebar_apps = d.sidebar_apps;
        self.sidebar_search = d.sidebar_search;
        self.sidebar_activity = d.sidebar_activity;
        self.compact_session_cards = d.compact_session_cards;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ProviderDefaults {
    pub provider: Option<String>,
    pub models: HashMap<String, String>,
    pub hidden: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModelChoice {
    pub provider: String,
    pub model: Option<String>,
}

impl gpui::Global for Preferences {}
impl Preferences {
    /// The background model picked in Settings, if any.
    pub(crate) fn background_text_model(&self) -> Option<(Kind, Option<String>)> {
        let choice = self.background_model.as_ref()?;
        Some((Kind::parse(&choice.provider)?, choice.model.clone()))
    }
    pub(crate) fn hidden_for(&self, project: &str) -> Vec<String> {
        let mut hidden = self.hidden_providers.clone();
        if let Some(settings) = self.project_providers.get(project) {
            hidden.extend(settings.hidden.clone());
        }
        hidden.sort();
        hidden.dedup();
        hidden
    }
    /// saveRecentModelChoice: the pick moves to the front of the six recents.
    pub(crate) fn remember_model(&mut self, kind: Kind, model: Option<String>) {
        let choice = ModelChoice {
            provider: kind.id().into(),
            model,
        };
        self.recent_models.retain(|old| old != &choice);
        self.recent_models.insert(0, choice);
        self.recent_models.truncate(6);
    }
    /// Global Settings > Providers "Use by default": updates the default
    /// provider and moves it to the front of recents so it decides the next
    /// new session.
    pub(crate) fn set_default_provider(&mut self, kind: Kind) {
        self.default_provider = Some(kind.id().into());
        let model = self.default_models.get(kind.id()).cloned();
        self.remember_model(kind, model);
    }
    /// Global Settings > Providers model select: updates the provider's
    /// default model and moves it to the front of recents.
    pub(crate) fn set_default_model(&mut self, kind: Kind, model: String) {
        self.default_models.insert(kind.id().into(), model.clone());
        self.remember_model(kind, Some(model));
    }
}

#[cfg(test)]
mod decoration_tests {
    use super::{LegacySidebar, Preferences, SidebarPlace};

    #[test]
    fn decoration_requests_are_scoped_to_the_wayland_backend() {
        for enabled in [true, false] {
            let prefs = Preferences {
                wayland_window_decorations: enabled,
                ..Default::default()
            };
            for compositor in ["X11", "Headless", ""] {
                assert_eq!(prefs.wayland_decorations(compositor), None);
            }
            assert_eq!(
                prefs.wayland_decorations("Wayland"),
                Some(if enabled {
                    gpui::WindowDecorations::Server
                } else {
                    gpui::WindowDecorations::Client
                })
            );
        }
    }

    #[test]
    fn decorations_default_persist_and_restore() {
        let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert!(prefs.wayland_window_decorations);
        prefs.wayland_window_decorations = false;
        let saved = serde_json::to_string(&prefs).unwrap();
        let mut restored: Preferences = serde_json::from_str(&saved).unwrap();
        assert!(!restored.wayland_window_decorations);
        restored.restore_appearance();
        assert!(restored.wayland_window_decorations);
    }

    #[test]
    fn saved_preferences_are_offered_the_api_app_once() {
        let mut saved: Preferences =
            serde_json::from_str(r#"{"project_apps":["inbox","notes","database"]}"#).unwrap();
        assert!(!saved.project_apps.iter().any(|a| a == "api"));
        saved.migrate();
        assert_eq!(
            saved.project_apps,
            ["inbox", "notes", "database", "api", "redis"]
        );
        // Switching it off afterwards sticks across the next load.
        saved.set_project_app_shown("api", false);
        let mut again: Preferences =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        again.migrate();
        assert!(!again.project_app_shown("api"));
        // New preferences already have it and are not touched.
        let mut fresh = Preferences::default();
        fresh.migrate();
        assert!(fresh.project_app_shown("api"));
    }

    #[test]
    fn the_old_sidebar_switches_become_one_place_per_app_once() {
        let mut saved: Preferences = serde_json::from_str(
            r#"{"project_apps":["inbox","notes","database","api"],"project_apps_rev":2}"#,
        )
        .unwrap();
        saved.migrate_with(&LegacySidebar {
            hidden_top: vec!["automations"],
            search: false,
            ..LegacySidebar::default()
        });
        // Redis was off the project rows and on at the top.
        assert_eq!(saved.sidebar_place("redis"), SidebarPlace::Top);
        assert_eq!(saved.sidebar_place("automations"), SidebarPlace::Menu);
        assert_eq!(saved.sidebar_place("inbox"), SidebarPlace::Projects);
        assert!(!saved.sidebar_search);
        // Later choices stick across the next load.
        saved.set_sidebar_place("redis", SidebarPlace::Menu);
        let mut again: Preferences =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        again.migrate();
        assert_eq!(again.sidebar_place("redis"), SidebarPlace::Menu);
        assert!(!again.sidebar_search);
    }

    #[test]
    fn ignored_files_are_shown_by_default_once() {
        assert!(Preferences::default().show_excluded_files);
        let mut saved: Preferences =
            serde_json::from_str(r#"{"show_excluded_files":false}"#).unwrap();
        saved.migrate();
        assert!(saved.show_excluded_files);
        // Hiding them afterwards with the eye sticks across the next load.
        saved.show_excluded_files = false;
        let mut again: Preferences =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        again.migrate();
        assert!(!again.show_excluded_files);
    }

    #[test]
    fn the_browser_battery_saver_is_on_unless_turned_off() {
        assert!(Preferences::default().browser_battery_saver);
        assert!(Preferences::fresh_install().browser_battery_saver);
        let saved: Preferences = serde_json::from_str("{}").unwrap();
        assert!(saved.browser_battery_saver);
        let off: Preferences = serde_json::from_str(r#"{"browser_battery_saver":false}"#).unwrap();
        assert!(!off.browser_battery_saver);
    }

    #[test]
    fn the_browser_offers_to_save_passwords_unless_turned_off() {
        assert!(Preferences::default().browser_offer_passwords);
        assert!(Preferences::fresh_install().browser_offer_passwords);
        let saved: Preferences = serde_json::from_str("{}").unwrap();
        assert!(saved.browser_offer_passwords);
        let off: Preferences =
            serde_json::from_str(r#"{"browser_offer_passwords":false}"#).unwrap();
        assert!(!off.browser_offer_passwords);
    }

    #[test]
    fn memory_saver_discards_after_30_minutes_unless_changed() {
        assert_eq!(Preferences::default().browser_memory_saver, 30);
        assert_eq!(Preferences::fresh_install().browser_memory_saver, 30);
        let saved: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(saved.browser_memory_saver, 30);
        let off: Preferences = serde_json::from_str(r#"{"browser_memory_saver":0}"#).unwrap();
        assert_eq!(off.browser_memory_saver, 0);
    }

    #[test]
    fn external_cdp_connections_are_on_by_default_once() {
        assert!(Preferences::default().browser_external_cdp);
        assert!(Preferences::fresh_install().browser_external_cdp);
        let mut saved: Preferences =
            serde_json::from_str(r#"{"browser_external_cdp":false}"#).unwrap();
        saved.migrate();
        assert!(saved.browser_external_cdp);
        // Turning it off afterwards sticks across the next load.
        saved.browser_external_cdp = false;
        let mut again: Preferences =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        again.migrate();
        assert!(!again.browser_external_cdp);
    }
}
