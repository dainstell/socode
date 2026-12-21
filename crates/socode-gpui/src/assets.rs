use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;
pub(crate) struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes:&'static [u8]=match path{
   "pencil-edit-02"=>include_bytes!("../assets/hugeicons/pencil-edit-02.svg"),
   "login-01"=>include_bytes!("../assets/hugeicons/login-01.svg"),
   "logout-01"=>include_bytes!("../assets/hugeicons/logout-01.svg"),
   "smart-phone"=>include_bytes!("../assets/hugeicons/smart-phone.svg"),
   // The emulator picker's tablet row and platform headers, drawn for SOCode
   // in the hugeicons stroke style (no Apple or Android marks).
   "device-tablet"=>include_bytes!("../assets/device-tablet.svg"),
   "platform-ios"=>include_bytes!("../assets/platform-ios.svg"),
   "platform-android"=>include_bytes!("../assets/platform-android.svg"),
   // The emulator tab's device audio toggle (headphones, hugeicons stroke).
   "emulator-audio"=>include_bytes!("../assets/emulator-audio.svg"),
   "home-01"=>include_bytes!("../assets/hugeicons/home-01.svg"),
   "power-service"=>include_bytes!("../assets/hugeicons/power-service.svg"),
   "rotate-clockwise"=>include_bytes!("../assets/hugeicons/rotate-clockwise.svg"),
   "copy-01"=>include_bytes!("../assets/hugeicons/copy-01.svg"),
   "delete-02"=>include_bytes!("../assets/hugeicons/delete-02.svg"),
   "account-user"=>include_bytes!("../assets/hugeicons/account-user.svg"),
   "queue-list"=>include_bytes!("../assets/hugeicons/queue-list.svg"),
   "queue-steer"=>include_bytes!("../assets/hugeicons/queue-steer.svg"),
   "queue-pause"=>include_bytes!("../assets/hugeicons/queue-pause.svg"),
   "queue-play"=>include_bytes!("../assets/hugeicons/queue-play.svg"),
   "play"=>include_bytes!("../assets/hugeicons/play.svg"),
   "test-tube"=>include_bytes!("../assets/hugeicons/test-tube.svg"),
   "hammer"=>include_bytes!("../assets/hugeicons/hammer.svg"),
   "rocket"=>include_bytes!("../assets/hugeicons/rocket.svg"),
   "bug"=>include_bytes!("../assets/hugeicons/bug.svg"),
   "package"=>include_bytes!("../assets/hugeicons/package.svg"),
   "smile"=>include_bytes!("../assets/hugeicons/smile.svg"),
   "sticky-note"=>include_bytes!("../assets/hugeicons/sticky-note.svg"),
   "pipette"=>include_bytes!("../assets/hugeicons/pipette.svg"),
   "square"=>include_bytes!("../assets/hugeicons/square.svg"),
   "cancel-01"=>include_bytes!("../assets/hugeicons/cancel-01.svg"),
   "window-maximize"=>include_bytes!("../assets/hugeicons/window-maximize.svg"),
   "window-restore"=>include_bytes!("../assets/hugeicons/window-restore.svg"),
   "dashboard"=>include_bytes!("../assets/hugeicons/dashboard.svg"),
   "file"=>include_bytes!("../assets/hugeicons/file.svg"),
   "mono-send"=>include_bytes!("../assets/hugeicons/mono-send.svg"),
   "mono-arrow-up"=>include_bytes!("../assets/hugeicons/mono-arrow-up.svg"),
   "mono-attach"=>include_bytes!("../assets/hugeicons/mono-attach.svg"),
   "gauge"=>include_bytes!("../assets/hugeicons/gauge.svg"),
   "chatting"=>include_bytes!("../assets/hugeicons/chatting.svg"),
   "check-circle"=>include_bytes!("../assets/hugeicons/check-circle.svg"),
   // The title tab's done check, at the React tab's 2 stroke.
   "check-circle-2"=>include_bytes!("../assets/hugeicons/check-circle-2.svg"),
   "circle-x"=>include_bytes!("../assets/hugeicons/circle-x.svg"),
   "loader-03"=>include_bytes!("../assets/hugeicons/loader-03.svg"),
   "alert-circle"=>include_bytes!("../assets/hugeicons/alert-circle.svg"),
   "circle-dashed-hi"=>include_bytes!("../assets/hugeicons/circle-dashed-hi.svg"),
   "chart-square"=>include_bytes!("../assets/hugeicons/chart-square.svg"),
   "command-btw"=>include_bytes!("../assets/hugeicons/command-btw.svg"),
   "command-visualize"=>include_bytes!("../assets/hugeicons/command-visualize.svg"),
   "command-compact"=>include_bytes!("../assets/hugeicons/command-compact.svg"),
   "message-multiple"=>include_bytes!("../assets/hugeicons/message-multiple.svg"),
   "folder-01"=>include_bytes!("../assets/hugeicons/folder-01.svg"),
   "plus"=>include_bytes!("../assets/plus.svg"),
   "tool-branch"=>include_bytes!("../assets/tool-branch.svg"),
   "response-copy"=>include_bytes!("../assets/hugeicons/response-copy.svg"),
   "response-note"=>include_bytes!("../assets/hugeicons/response-note.svg"),
   "response-activity"=>include_bytes!("../assets/hugeicons/response-activity.svg"),
   "response-handoff"=>include_bytes!("../assets/hugeicons/response-handoff.svg"),
   "response-fork"=>include_bytes!("../assets/hugeicons/response-fork.svg"),
   "response-opinion"=>include_bytes!("../assets/hugeicons/response-opinion.svg"),
   "response-metrics"=>include_bytes!("../assets/hugeicons/response-metrics.svg"),
   "close"=>include_bytes!("../assets/close.svg"),
   "sidebar"=>include_bytes!("../assets/sidebar.svg"),
   // The sidebar toggle mirrored, for the right panel.
   "sidebar-right"=>include_bytes!("../assets/sidebar-right.svg"),
   "search"=>include_bytes!("../assets/search.svg"),
   "case-sensitive"=>include_bytes!("../assets/hugeicons/case-sensitive.svg"),
   "whole-word"=>include_bytes!("../assets/hugeicons/whole-word.svg"),
   "regex"=>include_bytes!("../assets/hugeicons/regex.svg"),
   "folder"=>include_bytes!("../assets/folder.svg"),
   "open-folder"=>include_bytes!("../assets/open-folder.svg"),
   "chevron-down"=>include_bytes!("../assets/chevron-down.svg"),
   "chevrons-up-down"=>include_bytes!("../assets/chevrons-up-down.svg"),
   "chevron-left"=>include_bytes!("../assets/chevron-left.svg"),
   "chevron-right"=>include_bytes!("../assets/chevron-right.svg"),
   "inbox"=>include_bytes!("../assets/inbox.svg"),
   "database"=>include_bytes!("../assets/database.svg"),
   "api"=>include_bytes!("../assets/api.svg"),
   "redis"=>include_bytes!("../assets/redis.svg"),
   "db-table"=>include_bytes!("../assets/db-table.svg"),
   "db-key"=>include_bytes!("../assets/db-key.svg"),
   "db-column"=>include_bytes!("../assets/db-column.svg"),
   "db-disconnect"=>include_bytes!("../assets/db-disconnect.svg"),
   "db-export"=>include_bytes!("../assets/db-export.svg"),
   "db-format"=>include_bytes!("../assets/db-format.svg"),
   "db-view"=>include_bytes!("../assets/db-view.svg"),
   "db-console"=>include_bytes!("../assets/db-console.svg"),
   "square-plus"=>include_bytes!("../assets/square-plus.svg"),
   "circle-dot"=>include_bytes!("../assets/hugeicons/circle-dot.svg"),
   "inbox-github"=>include_bytes!("../assets/inbox-github.svg"),
   "inbox-linear"=>include_bytes!("../assets/inbox-linear.svg"),
   "inbox-jira"=>include_bytes!("../assets/inbox-jira.svg"),
   "inbox-gitlab"=>include_bytes!("../assets/inbox-gitlab.svg"),
   "inbox-gitlab-color.svg"=>include_bytes!("../assets/inbox-gitlab-color.svg"),
   "inbox-azuredevops"=>include_bytes!("../assets/inbox-azuredevops.svg"),
   "inbox-monday"=>include_bytes!("../assets/inbox-monday.svg"),
   "inbox-monday-color.svg"=>include_bytes!("../assets/inbox-monday-color.svg"),

   "note"=>include_bytes!("../assets/note.svg"),
   "zap"=>include_bytes!("../assets/zap.svg"),
   "filter"=>include_bytes!("../assets/filter.svg"),
   "settings"=>include_bytes!("../assets/settings.svg"),
   // Hugeicons as the React app draws them: their own caps and joins,
   // at its 1.75 stroke (checks at 2 and 2.25).
   "ai-idea"=>include_bytes!("../assets/hugeicons/ai-idea.svg"),
   "app-window"=>include_bytes!("../assets/hugeicons/app-window.svg"),
   "archive"=>include_bytes!("../assets/hugeicons/archive.svg"),
   "bell-off"=>include_bytes!("../assets/hugeicons/bell-off.svg"),
   "moon"=>include_bytes!("../assets/hugeicons/moon.svg"),
   "dot"=>include_bytes!("../assets/hugeicons/dot.svg"),
   "coffee"=>include_bytes!("../assets/hugeicons/coffee.svg"),
   "sun"=>include_bytes!("../assets/hugeicons/sun.svg"),
   "check"=>include_bytes!("../assets/hugeicons/check.svg"),
   "check-2"=>include_bytes!("../assets/hugeicons/check-2.svg"),
   "cursor-magic"=>include_bytes!("../assets/hugeicons/cursor-magic.svg"),
   "file-add"=>include_bytes!("../assets/hugeicons/file-add.svg"),
   "folder-open"=>include_bytes!("../assets/hugeicons/folder-open.svg"),
   "folder-tree"=>include_bytes!("../assets/hugeicons/folder-tree.svg"),
   "image-add"=>include_bytes!("../assets/hugeicons/image-add.svg"),
   "image-01"=>include_bytes!("../assets/hugeicons/image-01.svg"),
   "pencil-edit"=>include_bytes!("../assets/hugeicons/pencil-edit.svg"),
   "pin"=>include_bytes!("../assets/hugeicons/pin.svg"),
   "pin-off"=>include_bytes!("../assets/hugeicons/pin-off.svg"),
   "share"=>include_bytes!("../assets/hugeicons/share.svg"),
   "shield-alert"=>include_bytes!("../assets/hugeicons/shield-alert.svg"),
   "sliders"=>include_bytes!("../assets/hugeicons/sliders.svg"),
   "sparkles"=>include_bytes!("../assets/hugeicons/sparkles.svg"),
   "square-lock"=>include_bytes!("../assets/hugeicons/square-lock.svg"),
   "star"=>include_bytes!("../assets/hugeicons/star.svg"),
   "star-filled"=>include_bytes!("../assets/hugeicons/star-filled.svg"),
   "trash"=>include_bytes!("../assets/hugeicons/trash.svg"),
   "chevron-up"=>include_bytes!("../assets/hugeicons/chevron-up.svg"),
   "unfold-vertical"=>include_bytes!("../assets/hugeicons/unfold-vertical.svg"),
   "comment-add"=>include_bytes!("../assets/hugeicons/comment-add.svg"),
   "git-compare"=>include_bytes!("../assets/hugeicons/git-compare.svg"),
   "more-horizontal"=>include_bytes!("../assets/hugeicons/more-horizontal.svg"),
   "loader"=>include_bytes!("../assets/hugeicons/loader.svg"),
   "refresh-cw"=>include_bytes!("../assets/hugeicons/refresh-cw.svg"),
   "eye"=>include_bytes!("../assets/hugeicons/eye.svg"),
   "key"=>include_bytes!("../assets/hugeicons/key-01.svg"),
   "chevron-down-2"=>include_bytes!("../assets/hugeicons/chevron-down-2.svg"),
   "wand"=>include_bytes!("../assets/hugeicons/wand.svg"),
   "x"=>include_bytes!("../assets/hugeicons/x.svg"),
   "terminal"=>include_bytes!("../assets/hugeicons/terminal.svg"),
   "panel-bottom"=>include_bytes!("../assets/hugeicons/panel-bottom.svg"),
   "panel-top"=>include_bytes!("../assets/hugeicons/panel-top.svg"),
   "panel-left"=>include_bytes!("../assets/hugeicons/panel-left.svg"),
   "panel-right"=>include_bytes!("../assets/hugeicons/panel-right.svg"),
   "file-script"=>include_bytes!("../assets/hugeicons/file-script.svg"),
   "git-branch"=>include_bytes!("../assets/hugeicons/git-branch.svg"),
   "clock"=>include_bytes!("../assets/hugeicons/clock.svg"),
   "list-bullet"=>include_bytes!("../assets/hugeicons/list-bullet.svg"),
   "file-diff"=>include_bytes!("../assets/hugeicons/file-diff.svg"),
   "minus-sign"=>include_bytes!("../assets/hugeicons/minus-sign.svg"),
   "undo"=>include_bytes!("../assets/hugeicons/undo.svg"),
   "cloud-upload"=>include_bytes!("../assets/hugeicons/cloud-upload.svg"),
   "git-merge"=>include_bytes!("../assets/hugeicons/git-merge.svg"),
   "git-commit"=>include_bytes!("../assets/hugeicons/git-commit.svg"),
   "git-pull-request-draft"=>include_bytes!("../assets/hugeicons/git-pull-request-draft.svg"),
   "git-pull-request-closed"=>include_bytes!("../assets/hugeicons/git-pull-request-closed.svg"),
   "git-pull-request"=>include_bytes!("../assets/hugeicons/git-pull-request.svg"),
   "external-link"=>include_bytes!("../assets/hugeicons/external-link.svg"),
   "folder-add"=>include_bytes!("../assets/hugeicons/folder-add.svg"),
   "fold-vertical"=>include_bytes!("../assets/hugeicons/fold-vertical.svg"),
   "git-branch-2"=>include_bytes!("../assets/hugeicons/git-branch-2.svg"),
   "layers-01"=>include_bytes!("../assets/hugeicons/layers-01.svg"),
   "git-branch-hi"=>include_bytes!("../assets/hugeicons/git-branch-hi.svg"),
   "git-branch-dot"=>include_bytes!("../assets/hugeicons/git-branch-dot.svg"),
   // Settings: its rail, rows and page actions (SettingsRail.tsx, SettingsView.tsx).
   "internet"=>include_bytes!("../assets/hugeicons/internet.svg"),
   "palette"=>include_bytes!("../assets/hugeicons/palette.svg"),
   "keyboard"=>include_bytes!("../assets/hugeicons/keyboard.svg"),
   "message-square"=>include_bytes!("../assets/hugeicons/message-square.svg"),
   "bot"=>include_bytes!("../assets/hugeicons/bot.svg"),
   "globe"=>include_bytes!("../assets/hugeicons/globe.svg"),
   "volume-high"=>include_bytes!("../assets/hugeicons/volume-high.svg"),
   "volume-off"=>include_bytes!("../assets/hugeicons/volume-off.svg"),
   "ghost"=>include_bytes!("../assets/hugeicons/ghost.svg"),
   // The Memory panel's code-service tile and its Disk usage link.
   "source-code"=>include_bytes!("../assets/hugeicons/source-code.svg"),
   "hard-drive"=>include_bytes!("../assets/hugeicons/hard-drive.svg"),
   "arrow-left"=>include_bytes!("../assets/hugeicons/arrow-left.svg"),
   "rotate-ccw"=>include_bytes!("../assets/hugeicons/rotate-ccw.svg"),
   "search-01"=>include_bytes!("../assets/hugeicons/search-01.svg"),
   "add-01"=>include_bytes!("../assets/hugeicons/add-01.svg"),
   "arrow-down-circle"=>include_bytes!("../assets/hugeicons/arrow-down-circle.svg"),
   "inbox-hi"=>include_bytes!("../assets/hugeicons/inbox-hi.svg"),
   "chevron-down-hi"=>include_bytes!("../assets/hugeicons/chevron-down-hi.svg"),
   "check-hi"=>include_bytes!("../assets/hugeicons/check-hi.svg"),
   // Kanban notes: the board's mark and its cards' move arrows.
   "kanban"=>include_bytes!("../assets/hugeicons/kanban.svg"),
   "arrow-left-2"=>include_bytes!("../assets/hugeicons/arrow-left-2.svg"),
   "arrow-right-2"=>include_bytes!("../assets/hugeicons/arrow-right-2.svg"),
   "socode.png"=>include_bytes!("../assets/socode.png"),
   // The onboarding: the app icon and the welcome page's backdrop.
   "app-icon-dark.png"=>include_bytes!("../assets/app-icon-dark.png"),
   "onboarding-welcome.jpg"=>include_bytes!("../assets/onboarding-welcome.jpg"),
   "codex.svg"=>include_bytes!("../assets/codex.svg"),
   "codex-glyph.svg"=>include_bytes!("../assets/codex-glyph.svg"),
   "prompt.svg"=>include_bytes!("../assets/prompt.svg"),
   "claude.svg"=>include_bytes!("../assets/claude.svg"),
   "cursor.svg"=>include_bytes!("../assets/cursor.svg"),
   "grok.svg"=>include_bytes!("../assets/grok.svg"),
   "opencode.svg"=>include_bytes!("../assets/opencode.svg"),
   "antigravity.svg"=>include_bytes!("../assets/antigravity.svg"),
   "pi.svg"=>include_bytes!("../assets/pi.svg"),
   "omp.svg"=>include_bytes!("../assets/omp.svg"),
   "fx.svg"=>include_bytes!("../assets/fx.svg"),
   "hermes.svg"=>include_bytes!("../assets/hermes.svg"),
   "devin.svg"=>include_bytes!("../assets/devin.svg"),
   _ if path.starts_with("mi/")=>return Ok(crate::file_icons::svg(path).map(Cow::Borrowed)),
   _=>return Ok(icon_body(path).map(|body|Cow::Owned(format!("<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='white' stroke-width='1.6' stroke-linecap='round' stroke-linejoin='round'>{body}</svg>").into_bytes())))
  };
        Ok(Some(Cow::Borrowed(bytes)))
    }
    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
fn icon_body(path: &str) -> Option<&'static str> {
    Some(match path {
        "circle-alert" => "<circle cx='12' cy='12' r='9'/><path d='M12 7v6m0 4h.01'/>",
        "refresh" => {
            "<path d='M20 7v5h-5M4 17v-5h5'/><path d='M6 6a8 8 0 0 1 13 2l1 4M4 12l1 4a8 8 0 0 0 13 2'/>"
        }
        "plus" => "<path d='M12 5v14M5 12h14'/>",
        "close" => "<path d='m7 7 10 10M17 7 7 17'/>",
        "grip-vertical" => {
            "<circle cx='9' cy='5' r='1'/><circle cx='9' cy='12' r='1'/><circle cx='9' cy='19' r='1'/><circle cx='15' cy='5' r='1'/><circle cx='15' cy='12' r='1'/><circle cx='15' cy='19' r='1'/>"
        }
        "sidebar" => "<rect x='3' y='4' width='18' height='16' rx='3'/><path d='M9 4v16'/>",
        "search" => "<circle cx='10.5' cy='10.5' r='6.5'/><path d='m16 16 4.5 4.5'/>",
        "folder" => {
            "<path d='M3 8V6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z'/>"
        }
        "chevron-down" => "<path d='m7 10 5 5 5-5'/>",
        "chevron-right" => "<path d='m10 7 5 5-5 5'/>",
        "chat" => {
            "<path d='M21 11.5a8.5 8.5 0 0 1-8.5 8.5H4l-1 1v-9.5A8.5 8.5 0 0 1 11.5 3h1A8.5 8.5 0 0 1 21 11.5Z'/><path d='M8 10h8M8 14h5'/>"
        }
        "arrow-up" => "<path d='M12 19V5m-6 6 6-6 6 6'/>",
        "arrow-down" => "<path d='M12 5v14m-6-6 6 6 6-6'/>",
        "stop" => "<rect x='6' y='6' width='12' height='12' rx='2' fill='white' stroke='none'/>",
        "lock" => {
            "<rect x='5' y='10' width='14' height='11' rx='3'/><path d='M8 10V7a4 4 0 0 1 8 0v3'/>"
        }
        "open-folder" => {
            "<path d='M3 8V6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v3M3 8v10a2 2 0 0 0 2 2h13l4-8H7l-4 8'/>"
        }
        // Hugeicons ArrowUp01 at the composer submit's 2.25 stroke.
        "send" => "<path d='M18 15s-4.42-6-6-6-6 6-6 6' stroke-width='2.25'/>",
        "git-branch" => {
            "<path d='M7 19h6c2.83 0 4.24 0 5.12-.88C19 17.24 19 15.83 19 13v-3m0 0c.7 0 2.01 1.99 2.5 2.5M19 10c-.7 0-2.01 1.99-2.5 2.5M5 7v10' stroke-width='1.75'/><circle cx='5' cy='5' r='2' stroke-width='1.75'/><circle cx='19' cy='5' r='2' stroke-width='1.75'/><circle cx='5' cy='19' r='2' stroke-width='1.75'/>"
        }
        // ContextMeter's empty 14px ring (radius 6, stroke 2) on a 24 grid.
        "context-ring" => "<circle cx='12' cy='12' r='10.29' stroke-width='3.43'/>",
        "window" => "<rect x='3' y='4' width='18' height='16' rx='3'/><path d='M3 9h18'/>",
        // lucide's Maximize2, Shield and Pencil, as in QuickComposer.tsx.
        "maximize-2" => "<path d='M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7'/>",
        "minimize-2" => "<path d='M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7'/>",
        "shield" => {
            "<path d='M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z'/>"
        }
        "pencil" => {
            "<path d='M21.17 6.81a1 1 0 0 0-3.98-3.98L3.84 16.17a2 2 0 0 0-.5.83l-1.32 4.35a.5.5 0 0 0 .62.62l4.35-1.32a2 2 0 0 0 .83-.5zM15 5l4 4'/>"
        }
        "copy" => {
            "<path d='M14 4H6a2 2 0 0 0-2 2v8'/><rect x='8' y='8' width='12' height='12' rx='2'/>"
        }
        "code" => "<path d='m8 7-5 5 5 5m8-10 5 5-5 5m-3-14-2 18'/>",
        // The image viewer's bar (lucide's zoom-in, download, message-square).
        "zoom-in" => "<circle cx='11' cy='11' r='7'/><path d='m20.5 20.5-4.5-4.5M11 8v6M8 11h6'/>",
        "download" => "<path d='M12 4v11m-5-5 5 5 5-5M5 20h14'/>",
        "annotate" => "<path d='M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z'/>",
        // The browser's Site Control Center and Capture (lucide's).
        "scan" => {
            "<path d='M3 7V5a2 2 0 0 1 2-2h2M17 3h2a2 2 0 0 1 2 2v2M21 17v2a2 2 0 0 1-2 2h-2M7 21H5a2 2 0 0 1-2-2v-2'/>"
        }
        "camera" => {
            "<path d='M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3z'/><circle cx='12' cy='13' r='3'/>"
        }
        "mic" => {
            "<path d='M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z'/><path d='M19 10v2a7 7 0 0 1-14 0v-2M12 19v3'/>"
        }
        "map-pin" => {
            "<path d='M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0z'/><circle cx='12' cy='10' r='3'/>"
        }
        "bell" => {
            "<path d='M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9'/><path d='M10.3 21a1.94 1.94 0 0 0 3.4 0'/>"
        }
        "zoom-glass" => "<circle cx='11' cy='11' r='8'/><path d='m21 21-4.3-4.3M11 8v6M8 11h6'/>",
        // The modes: a compass for Browser mode's button.
        "compass" => {
            "<circle cx='12' cy='12' r='9'/><path d='m15.6 8.4-2.1 5.1-5.1 2.1 2.1-5.1z'/>"
        }
        // lucide's SquareDashedMousePointer: the browser's element grab.
        "grab" => {
            "<path d='M12.03 12.68a.5.5 0 0 1 .65-.65l9 3.5a.5.5 0 0 1-.03.94l-3.45 1.07a1 1 0 0 0-.66.66l-1.07 3.44a.5.5 0 0 1-.94.03zM5 3a2 2 0 0 0-2 2m16-2a2 2 0 0 1 2 2M5 21a2 2 0 0 1-2-2M9 3h1m-1 18h2m3-18h1M3 9v1m18-1v2M3 14v1'/>"
        }
        "minus" => "<path d='M6 12h12'/>",
        "pencil-line" => "<path d='M12 20h9M16.5 3.5a2.12 2.12 0 0 1 3 3L9 17l-4 1 1-4Z'/>",
        "circle-dashed" => {
            "<path d='M12 3a9 9 0 0 1 4.5 1.2m3.3 3.3A9 9 0 0 1 21 12m-1.2 4.5a9 9 0 0 1-3.3 3.3M12 21a9 9 0 0 1-4.5-1.2m-3.3-3.3A9 9 0 0 1 3 12m1.2-4.5a9 9 0 0 1 3.3-3.3'/>"
        }
        // lucide's Replace and ReplaceAll, for Replace in Files.
        "replace" => {
            "<path d='M14 4a2 2 0 0 1 2-2M16 10a2 2 0 0 1-2-2M20 2a2 2 0 0 1 2 2M22 8a2 2 0 0 1-2 2M3 7l3 3 3-3M6 10V5a3 3 0 0 1 3-3h1'/><rect x='2' y='14' width='8' height='8' rx='2'/>"
        }
        "replace-all" => {
            "<path d='M14 14a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2M14 4a2 2 0 0 1 2-2M16 10a2 2 0 0 1-2-2M20 14a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2M20 2a2 2 0 0 1 2 2M22 8a2 2 0 0 1-2 2M3 7l3 3 3-3M6 10V5a3 3 0 0 1 3-3h1'/><rect x='2' y='14' width='8' height='8' rx='2'/>"
        }
        _ => return None,
    })
}
