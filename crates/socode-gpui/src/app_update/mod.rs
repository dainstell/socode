//! Updating SOCode itself: a card in the
//! notification stack on the right asks first ("SOCode X is out", up to
//! three highlights, the release notes, Download / Later), then shows the
//! download, then offers Restart. Nothing downloads before the user asks; a
//! critical update has no Later. Sparkle does the work on macOS through
//! [`sparkle`]; the card is ours. Release builds check a few seconds after
//! launch and every four hours (Info.plist, scripts/bundle-macos.sh); the
//! app menu and the command palette have "Check for Updates…".
//!
//! Development builds, and bundles without Sparkle, a feed or a key, have no
//! updater: [`available`] is false and nothing here shows.
pub(crate) mod appcast;
#[cfg(target_os = "macos")]
mod sparkle;

use crate::theme::*;
use gpui::{
    App, AppContext, Context, Entity, FontWeight, Global, MouseButton, Render, Role, Window, div,
    prelude::*, px, relative,
};
use std::time::Duration;

gpui::actions!(application, [CheckForUpdates]);

/// How long after launch the first check waits, off the launch path.
const LAUNCH_DELAY: Duration = Duration::from_secs(8);

/// An update the feed offers, from its appcast item.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Offer {
    /// `sparkle:shortVersionString`.
    pub version: String,
    /// The `<li>` lines of the item's `<description>`, at most three.
    pub highlights: Vec<String>,
    /// `sparkle:releaseNotesLink`, else `sparkle:fullReleaseNotesLink` or
    /// `<link>`.
    pub notes_url: Option<String>,
    /// `sparkle:criticalUpdate`: no Later.
    pub critical: bool,
    /// `sparkle:informationalUpdate`: nothing to download, only a link.
    pub info_only: bool,
    /// The enclosure's length in bytes.
    pub size: Option<u64>,
}

/// How far an offered update already got (`SPUUserUpdateStage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    NotDownloaded,
    Downloaded,
    Installing,
}

/// What Sparkle's user driver reports, in order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DriverEvent {
    /// A check the user asked for began.
    Checking,
    Found {
        offer: Offer,
        stage: Stage,
    },
    DownloadStarted,
    ExpectedLength(u64),
    Received(u64),
    Extracting,
    ExtractProgress(f64),
    ReadyToRestart,
    Installing,
    /// A check the user asked for found nothing newer.
    UpToDate,
    Failed(String),
    /// The update session ended: hide the card.
    Dismiss,
    /// Sparkle wants the card seen (the user checked again meanwhile).
    Focus,
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    Hidden,
    Checking,
    Available(Stage),
    Downloading { received: u64, total: Option<u64> },
    Extracting(f64),
    Ready,
    Installing,
    UpToDate,
    Failed(String),
}

pub(crate) struct AppUpdate {
    enabled: bool,
    phase: Phase,
    offer: Offer,
    /// The progress text and bar step last drawn, so a download repaints
    /// only when what it shows changes.
    drawn: (String, u32),
    /// An offer is out and not installed yet; it outlives Later, so the
    /// footer's updates chip keeps it until the app restarts on it.
    waiting: bool,
    /// The footer chip's Dismiss hid the offer until the next check finds it.
    footer_dismissed: bool,
    /// The footer asked to update while the card was closed: the check it
    /// started downloads as soon as it finds the offer again.
    accept_on_find: bool,
}

/// What the footer's updates chip shows for SOCode itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FooterState {
    /// Out and not downloaded: the row starts the download.
    Available,
    Downloading,
    /// Downloaded: the row restarts into it.
    Ready,
    Installing,
}

/// SOCode's row in the footer's updates menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FooterRow {
    pub version: String,
    pub state: FooterState,
}

struct Updater(Entity<AppUpdate>);
impl Global for Updater {}

impl AppUpdate {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            phase: Phase::Hidden,
            offer: Offer::default(),
            drawn: (String::new(), 0),
            waiting: false,
            footer_dismissed: false,
            accept_on_find: false,
        }
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.phase != Phase::Hidden
    }

    /// SOCode's row for the footer's updates chip, while an offer waits.
    pub(crate) fn footer_row(&self) -> Option<FooterRow> {
        if !self.enabled || !self.waiting || self.footer_dismissed {
            return None;
        }
        let state = match self.phase {
            Phase::Downloading { .. } | Phase::Extracting(_) => FooterState::Downloading,
            Phase::Available(Stage::NotDownloaded) => FooterState::Available,
            Phase::Available(_) | Phase::Ready => FooterState::Ready,
            Phase::Installing => FooterState::Installing,
            Phase::Hidden | Phase::Checking | Phase::UpToDate | Phase::Failed(_) => {
                FooterState::Available
            }
        };
        Some(FooterRow {
            version: self.offer.version.clone(),
            state,
        })
    }

    /// The footer menu's SOCode row: download or restart from the card when
    /// it is up, else check again, bring the card back and download.
    pub(crate) fn update_from_footer(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Available(_) | Phase::Ready if self.offer.info_only => {
                if let Some(url) = self.offer.notes_url.clone() {
                    cx.open_url(&url);
                }
            }
            Phase::Available(_) | Phase::Ready => self.accept(cx),
            Phase::Downloading { .. } | Phase::Extracting(_) | Phase::Installing => {}
            Phase::Checking => self.accept_on_find = true,
            Phase::Hidden | Phase::UpToDate | Phase::Failed(_) => {
                if matches!(self.phase, Phase::UpToDate | Phase::Failed(_)) {
                    platform::acknowledge();
                }
                self.accept_on_find = true;
                platform::check_now();
            }
        }
    }

    /// The footer chip's Dismiss: the card, if up, stays.
    pub(crate) fn dismiss_footer(&mut self, cx: &mut Context<Self>) {
        self.footer_dismissed = true;
        self.accept_on_find = false;
        cx.notify();
    }

    fn apply(&mut self, event: DriverEvent, cx: &mut Context<Self>) {
        let phase = match event {
            DriverEvent::Checking => Phase::Checking,
            DriverEvent::Found { offer, stage } => {
                self.offer = offer;
                self.waiting = true;
                self.footer_dismissed = false;
                self.phase = Phase::Available(stage);
                if std::mem::take(&mut self.accept_on_find) && !self.offer.info_only {
                    self.accept(cx);
                }
                cx.notify();
                return;
            }
            DriverEvent::DownloadStarted => Phase::Downloading {
                received: 0,
                total: self.offer.size,
            },
            DriverEvent::ExpectedLength(length) => Phase::Downloading {
                received: 0,
                total: (length > 0).then_some(length).or(self.offer.size),
            },
            DriverEvent::Received(length) => {
                let Phase::Downloading { received, total } = self.phase else {
                    return;
                };
                let received = received.saturating_add(length);
                self.phase = Phase::Downloading { received, total };
                let drawn = (
                    appcast::progress_text(received, total),
                    (appcast::fraction(received, total) * 200.) as u32,
                );
                if drawn != self.drawn {
                    self.drawn = drawn;
                    cx.notify();
                }
                return;
            }
            DriverEvent::Extracting => Phase::Extracting(0.),
            DriverEvent::ExtractProgress(progress) => {
                let step = |p: f64| (p * 100.) as u32;
                if matches!(self.phase, Phase::Extracting(old) if step(old) == step(progress)) {
                    self.phase = Phase::Extracting(progress);
                    return;
                }
                Phase::Extracting(progress)
            }
            DriverEvent::ReadyToRestart => Phase::Ready,
            DriverEvent::Installing => Phase::Installing,
            DriverEvent::UpToDate => {
                self.waiting = false;
                self.accept_on_find = false;
                Phase::UpToDate
            }
            DriverEvent::Failed(message) => {
                self.accept_on_find = false;
                // Restart hid the app; an install that failed must be seen.
                if self.phase == Phase::Installing {
                    cx.activate(true);
                }
                Phase::Failed(message)
            }
            DriverEvent::Dismiss => Phase::Hidden,
            DriverEvent::Focus => {
                cx.activate(true);
                return;
            }
        };
        self.phase = phase;
        cx.notify();
    }

    /// A test run's log of what the driver reported (`SOCODE_TEST_UPDATE_FEED_URL`).
    fn trace(&self, event: &DriverEvent) {
        match event {
            DriverEvent::Received(_) | DriverEvent::ExtractProgress(_) => {}
            DriverEvent::Extracting => {
                if let Phase::Downloading { received, total } = self.phase {
                    eprintln!(
                        "app_update: downloaded {}",
                        appcast::progress_text(received, total)
                    );
                }
                eprintln!("app_update: {event:?}");
            }
            _ => eprintln!("app_update: {event:?}"),
        }
    }

    /// `SOCODE_TEST_UPDATE_AUTO=1` with a test feed: press Download, then
    /// Restart, as the user would, so the whole flow runs unattended.
    fn answer_for_test(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.phase,
            Phase::Available(Stage::NotDownloaded) | Phase::Ready
        ) {
            eprintln!("app_update: test run answers {:?}", self.phase);
            self.accept(cx);
        }
    }

    /// Download, or install what is already downloaded.
    fn accept(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Available(Stage::NotDownloaded) => {
                self.phase = Phase::Downloading {
                    received: 0,
                    total: self.offer.size,
                };
                cx.notify();
                platform::reply(Choice::Install);
            }
            Phase::Available(_) | Phase::Ready => self.restart(cx),
            _ => {}
        }
    }

    /// Stops the app's agents and processes the way Quit does, then lets
    /// Sparkle quit the app, install the update and open it again.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Installing;
        cx.notify();
        crate::hide_while_shutting_down(cx);
        let processes = cx
            .background_executor()
            .spawn(async { socode_core::process::shutdown_all() });
        let services = crate::code_agent::shutdown(cx);
        cx.spawn(async move |_, cx| {
            processes.await;
            services.await;
            cx.update(|_| platform::reply(Choice::Install));
        })
        .detach();
    }

    /// Later: Sparkle reminds again at a later check. A critical update
    /// cannot be put off.
    fn later(&mut self, cx: &mut Context<Self>) {
        if self.offer.critical && matches!(self.phase, Phase::Available(_) | Phase::Ready) {
            return;
        }
        match self.phase {
            Phase::Available(_) | Phase::Ready => platform::reply(Choice::Dismiss),
            Phase::Checking => platform::cancel(),
            Phase::UpToDate | Phase::Failed(_) => platform::acknowledge(),
            _ => return,
        }
        self.phase = Phase::Hidden;
        cx.notify();
    }
}

/// Sets up the updater: Sparkle in release bundles, nothing elsewhere.
/// Call once, before the first window opens.
pub(crate) fn install(cx: &mut App) {
    let (events, received) = async_channel::unbounded::<DriverEvent>();
    let entity = cx.new(|_| AppUpdate::new(false));
    cx.set_global(Updater(entity.clone()));
    cx.on_action(|_: &CheckForUpdates, cx| check_now(cx));
    if !platform::supported() {
        return;
    }
    let data_dir = crate::data_dir();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(LAUNCH_DELAY).await;
        let started = cx.update(|cx| match platform::start(events, data_dir) {
            Ok(()) => {
                entity.update(cx, |this, cx| {
                    this.enabled = true;
                    cx.notify();
                });
                crate::code_shell::commands::register_commands(
                    "app-update",
                    |_, _| {
                        vec![crate::code_shell::commands::Command {
                            title: "Check for Updates…".into(),
                            subtitle: "SOCode".into(),
                            run: std::rc::Rc::new(|_, cx| check_now(cx)),
                        }]
                    },
                    cx,
                );
                if let Some(prefs) = cx.try_global::<crate::settings::Preferences>().cloned() {
                    crate::app_menu::install(&prefs, cx);
                }
                platform::check_in_background();
                true
            }
            Err(reason) => {
                eprintln!("Updates are off: {reason}.");
                false
            }
        });
        if !started {
            return;
        }
        let testing = platform::test_run();
        while let Ok(event) = received.recv().await {
            cx.update(|cx| {
                entity.update(cx, |this, cx| {
                    if testing.is_some() {
                        this.trace(&event);
                    }
                    this.apply(event, cx);
                    if testing == Some(true) {
                        this.answer_for_test(cx);
                    }
                })
            });
        }
    })
    .detach();
}

/// Whether this build can update itself (the menu item and the command).
pub(crate) fn available(cx: &App) -> bool {
    cx.try_global::<Updater>()
        .is_some_and(|updater| updater.0.read(cx).enabled)
}

/// The card's entity, for the notification stack.
pub(crate) fn entity(cx: &App) -> Option<Entity<AppUpdate>> {
    cx.try_global::<Updater>().map(|updater| updater.0.clone())
}

fn check_now(cx: &mut App) {
    if available(cx) {
        platform::check_now();
    }
}

use platform::Choice;

#[cfg(target_os = "macos")]
mod platform {
    pub(super) use super::sparkle::{
        Choice, acknowledge, cancel, check_in_background, check_now, reply, start,
    };
    pub(super) fn supported() -> bool {
        !cfg!(debug_assertions)
    }
    /// `Some` in a test run against a local feed; `Some(true)` when it also
    /// answers the card by itself (`SOCODE_TEST_UPDATE_AUTO=1`).
    pub(super) fn test_run() -> Option<bool> {
        super::sparkle::test_feed_url()?;
        Some(std::env::var("SOCODE_TEST_UPDATE_AUTO").is_ok_and(|v| v == "1"))
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::DriverEvent;
    #[derive(Clone, Copy)]
    pub(super) enum Choice {
        Install,
        Dismiss,
    }
    pub(super) fn supported() -> bool {
        false
    }
    pub(super) fn test_run() -> Option<bool> {
        None
    }
    pub(super) fn start(
        _: async_channel::Sender<DriverEvent>,
        _: std::path::PathBuf,
    ) -> Result<(), String> {
        Err("updates are only built for macOS".into())
    }
    pub(super) fn check_now() {}
    pub(super) fn check_in_background() {}
    pub(super) fn reply(_: Choice) {}
    pub(super) fn acknowledge() {}
    pub(super) fn cancel() {}
}

fn card_button(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .cursor_pointer()
        .flex_shrink_0()
        .h(px(26.))
        .px(px(10.))
        .rounded_md()
        .flex()
        .items_center()
        .text_size(px(12.))
        .child(label)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn primary_button(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    let mut ink = shell_fill();
    ink.a = 1.;
    card_button(id, label)
        .bg(content(1.))
        .text_color(ink)
        .font_weight(FontWeight::MEDIUM)
        .hover(move |s| s.bg(content(0.85)).text_color(ink))
}

fn quiet_button(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    card_button(id, label)
        .text_color(content(0.6))
        .hover(|s| s.bg(content(0.08)).text_color(content(0.9)))
}

/// The update card: a solid card like the other notices, set apart by a
/// faint 1px edge in `tint` and a soft, blurred glow of it around the card
/// over the usual drop shadow. Light themes take a little less glow and a
/// little more edge, so the calm look holds on a pale page.
fn card_frame(tint: gpui::Hsla) -> gpui::Div {
    let light = is_light();
    crate::notifications::surface::glass_frame()
        .w_full()
        .occlude()
        .border_color(tint.opacity(if light { 0.38 } else { 0.32 }))
        .bg(content(0.1))
        .shadow(vec![
            gpui::BoxShadow::new(px(0.), px(4.), black(if light { 0.08 } else { 0.3 }))
                .blur_radius(px(14.))
                .spread_radius(px(-4.)),
            gpui::BoxShadow::new(
                px(0.),
                px(0.),
                tint.opacity(if light { 0.08 } else { 0.12 }),
            )
            .blur_radius(px(12.))
            .spread_radius(px(0.)),
        ])
}

fn progress_bar(fraction: f32) -> gpui::Div {
    div()
        .h(px(4.))
        .w_full()
        .rounded_full()
        .bg(content(0.12))
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(accent_color())
                .w(relative(fraction.clamp(0., 1.))),
        )
}

impl Render for AppUpdate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.phase == Phase::Hidden {
            return div().into_any_element();
        }
        let version = self.offer.version.clone();
        let critical = self.offer.critical;
        let (glyph, title): (&'static str, String) = match &self.phase {
            Phase::Checking => ("refresh-cw", "Checking for updates…".into()),
            Phase::Available(Stage::NotDownloaded) => {
                ("sparkles", format!("SOCode {version} is out"))
            }
            Phase::Available(_) | Phase::Ready => {
                ("sparkles", format!("SOCode {version} is ready"))
            }
            Phase::Downloading { .. } => {
                ("arrow-down-circle", format!("Downloading SOCode {version}"))
            }
            Phase::Extracting(_) => ("arrow-down-circle", format!("Preparing SOCode {version}")),
            Phase::Installing => ("refresh-cw", "Restarting to update…".into()),
            Phase::UpToDate => ("check-circle", "SOCode is up to date".into()),
            Phase::Failed(_) => ("alert-circle", "Update failed".into()),
            Phase::Hidden => unreachable!(),
        };
        let closable = matches!(
            self.phase,
            Phase::Checking | Phase::UpToDate | Phase::Failed(_)
        );
        let close_label = match self.phase {
            Phase::Checking => "Stop checking for updates",
            _ => "Dismiss",
        };
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                icon(glyph, 16.).text_color(if matches!(self.phase, Phase::Failed(_)) {
                    gpui::rgb(0xf43f5e).into()
                } else {
                    accent_color()
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(title),
            )
            .when(closable, |d| {
                d.child(
                    icon_button("app-update-close", close_label, "close")
                        .on_click(cx.listener(|this, _, _, cx| this.later(cx))),
                )
            });
        let body = div().flex().flex_col().gap(px(6.));
        let body = match &self.phase {
            Phase::Available(stage) => {
                let lines = self.offer.highlights.clone();
                let notes = self.offer.notes_url.clone();
                let primary = match (self.offer.info_only, stage) {
                    (true, _) => None,
                    (false, Stage::NotDownloaded) => Some("Download"),
                    (false, _) => Some("Restart"),
                };
                body.when(critical, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(content(0.7))
                            .child("This update is required."),
                    )
                })
                .children(lines.into_iter().map(|line| {
                    div()
                        .flex()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.8))
                        .child(div().flex_shrink_0().child("•"))
                        .child(div().flex_1().min_w_0().child(line))
                }))
                .child(
                    div()
                        .pt(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .when_some(notes, |d, url| {
                            d.child(
                                div()
                                    .id("app-update-notes")
                                    .debug_selector(|| "app-update-notes".into())
                                    .role(Role::Link)
                                    .aria_label("Release notes")
                                    .cursor_pointer()
                                    .text_size(px(12.))
                                    .text_color(content(0.6))
                                    .underline()
                                    .hover(|s| s.text_color(content(1.)))
                                    .child("Release notes")
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            )
                        })
                        .child(div().flex_1())
                        .when(!critical, |d| {
                            d.child(
                                quiet_button("app-update-later", "Later")
                                    .on_click(cx.listener(|this, _, _, cx| this.later(cx))),
                            )
                        })
                        .when_some(primary, |d, label| {
                            d.child(
                                primary_button("app-update-accept", label)
                                    .on_click(cx.listener(|this, _, _, cx| this.accept(cx))),
                            )
                        }),
                )
            }
            Phase::Downloading { received, total } => body
                .child(progress_bar(appcast::fraction(*received, *total)))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.6))
                        .child(appcast::progress_text(*received, *total)),
                ),
            Phase::Extracting(progress) => body.child(progress_bar(*progress as f32)).child(
                div()
                    .text_size(px(12.))
                    .text_color(content(0.6))
                    .child("Checking and unpacking the update…"),
            ),
            Phase::Ready => body
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.7))
                        .child("Restart SOCode to finish updating."),
                )
                .child(
                    div()
                        .pt(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1())
                        .when(!critical, |d| {
                            d.child(
                                quiet_button("app-update-later", "Later")
                                    .on_click(cx.listener(|this, _, _, cx| this.later(cx))),
                            )
                        })
                        .child(
                            primary_button("app-update-accept", "Restart")
                                .on_click(cx.listener(|this, _, _, cx| this.accept(cx))),
                        ),
                ),
            Phase::UpToDate => body.child(div().text_size(px(12.)).text_color(content(0.7)).child(
                format!("You have the latest version, {}.", crate::version()),
            )),
            Phase::Failed(message) => body.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(content(0.8))
                    .child(message.clone()),
            ),
            Phase::Checking | Phase::Installing | Phase::Hidden => body,
        };
        let failed = matches!(self.phase, Phase::Failed(_));
        card_frame(if failed {
            gpui::rgb(0xf43f5e).into()
        } else {
            accent_color()
        })
        .id("app-update")
        .debug_selector(|| "app-update".into())
        .role(if matches!(self.phase, Phase::Failed(_)) {
            Role::Alert
        } else {
            Role::Status
        })
        .child(
            div()
                .px(px(14.))
                .py_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .child(body),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn offer(critical: bool) -> Offer {
        Offer {
            version: "0.17.0".into(),
            highlights: vec!["One".into()],
            notes_url: Some("https://github.com/socodehq/socode/releases/tag/v0.17.0".into()),
            critical,
            info_only: false,
            size: Some(182_000_000),
        }
    }

    #[gpui::test]
    fn the_card_follows_the_driver(cx: &mut TestAppContext) {
        let update = cx.new(|_| AppUpdate::new(true));
        let send = |event: DriverEvent, cx: &mut TestAppContext| {
            update.update(cx, |this, cx| this.apply(event, cx));
        };
        send(
            DriverEvent::Found {
                offer: offer(false),
                stage: Stage::NotDownloaded,
            },
            cx,
        );
        update.read_with(cx, |this, _| {
            assert_eq!(this.phase, Phase::Available(Stage::NotDownloaded));
            assert!(this.is_visible());
        });
        send(DriverEvent::DownloadStarted, cx);
        send(DriverEvent::ExpectedLength(182_000_000), cx);
        send(DriverEvent::Received(50_000_000), cx);
        send(DriverEvent::Received(34_000_000), cx);
        update.read_with(cx, |this, _| {
            assert_eq!(
                this.phase,
                Phase::Downloading {
                    received: 84_000_000,
                    total: Some(182_000_000)
                }
            );
            assert_eq!(this.drawn.0, "84 / 182 MB");
        });
        send(DriverEvent::Extracting, cx);
        send(DriverEvent::ExtractProgress(0.5), cx);
        send(DriverEvent::ReadyToRestart, cx);
        update.read_with(cx, |this, _| assert_eq!(this.phase, Phase::Ready));
        send(DriverEvent::Dismiss, cx);
        update.read_with(cx, |this, _| assert!(!this.is_visible()));
    }

    #[gpui::test]
    fn the_footer_keeps_an_offer_put_off(cx: &mut TestAppContext) {
        let update = cx.new(|_| AppUpdate::new(true));
        update.update(cx, |this, cx| {
            assert_eq!(this.footer_row(), None);
            this.apply(
                DriverEvent::Found {
                    offer: offer(false),
                    stage: Stage::NotDownloaded,
                },
                cx,
            );
            let row = this.footer_row().expect("an offer waits");
            assert_eq!(row.version, "0.17.0");
            assert_eq!(row.state, FooterState::Available);
            this.later(cx);
            assert!(!this.is_visible());
            assert_eq!(
                this.footer_row().map(|r| r.state),
                Some(FooterState::Available)
            );
            this.dismiss_footer(cx);
            assert_eq!(this.footer_row(), None);
            this.apply(
                DriverEvent::Found {
                    offer: offer(false),
                    stage: Stage::Downloaded,
                },
                cx,
            );
            assert_eq!(this.footer_row().map(|r| r.state), Some(FooterState::Ready));
            this.apply(DriverEvent::UpToDate, cx);
            assert_eq!(this.footer_row(), None);
        });
    }

    #[gpui::test]
    fn a_critical_update_cannot_be_put_off(cx: &mut TestAppContext) {
        let update = cx.new(|_| AppUpdate::new(true));
        update.update(cx, |this, cx| {
            this.apply(
                DriverEvent::Found {
                    offer: offer(true),
                    stage: Stage::NotDownloaded,
                },
                cx,
            );
            this.later(cx);
            assert_eq!(this.phase, Phase::Available(Stage::NotDownloaded));
            this.apply(DriverEvent::ReadyToRestart, cx);
            this.later(cx);
            assert_eq!(this.phase, Phase::Ready);
        });
    }

    #[gpui::test]
    fn errors_and_no_update_close_with_dismiss(cx: &mut TestAppContext) {
        let update = cx.new(|_| AppUpdate::new(true));
        update.update(cx, |this, cx| {
            this.apply(DriverEvent::Failed("Offline.".into()), cx);
            assert_eq!(this.phase, Phase::Failed("Offline.".into()));
            this.later(cx);
            assert!(!this.is_visible());
            this.apply(DriverEvent::UpToDate, cx);
            this.later(cx);
            assert!(!this.is_visible());
        });
    }
}
