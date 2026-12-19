//! One file per Settings page, each a port of its SettingsView.tsx function.
mod appearance;
mod browser;
mod browser_import;
mod browser_users;
mod chat;
mod extensions;
mod general;
mod inbox;
pub(super) mod integrations;
mod keybindings;
mod link_routing;
mod mcp;
mod monos;
mod passwords;
mod performance;
mod plugins;
mod providers;
mod site_permissions;
mod skills;
mod terminal;
mod webkit_sites;
mod worktrees;

pub(super) use appearance::parse_hex;
pub(crate) use appearance::{ACCENTS, swatch};
pub(crate) use browser_import::{ImportPanel, ImportStatus, import_browser_profile};
pub(crate) use browser_users::BrowserUserAction;
pub(super) use browser_users::UsersState;
pub(super) use extensions::ExtensionsState;
pub(super) use integrations::IntegrationsState;
pub(crate) use keybindings::{command_shortcut, shortcut_label};
pub(super) use link_routing::LinkDraft;
pub(super) use passwords::PasswordsState;
pub(crate) use performance::{
    IDLE_AGENT_CHOICES, IDLE_TIMEOUT_CHOICES, idle_agents_label, idle_timeout_label,
};

use super::{Section, SettingsView};
use gpui::{AnyElement, Context, Window};

impl SettingsView {
    pub(super) fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.section {
            Section::General => self.general_page(cx),
            Section::Integrations => self.integrations_page(cx),
            Section::Appearance => self.appearance_page(window, cx),
            Section::Terminal => self.terminal_page(cx),
            Section::Keybindings => self.keybindings_page(cx),
            Section::Browser => self.browser_page(cx),
            Section::Chat => self.chat_page(cx),
            Section::Providers => self.providers_page(cx),
            Section::Performance => self.performance_page(cx),
            Section::Mcp => self.mcp_page(cx),
            Section::Skills => self.skills_page(cx),
            Section::Monos => self.monos_page(cx),
            Section::Plugins => self.plugins_page(cx),
            Section::Inbox => self.inbox_page(cx),
            Section::Worktrees => self.worktrees_page(cx),
        }
    }
}
