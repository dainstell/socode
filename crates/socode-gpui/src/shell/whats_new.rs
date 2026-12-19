//! The "What's New" tab (`socode_core::whats_new`): every
//! embedded version's release notes on one read-only page, this version's
//! first, rendered by the same Markdown view as the editor's preview. It is
//! a view pane (`TitleTab::WhatsNew`), one in the whole window, opened once
//! on the first launch after an update and again from Help > What's New or
//! the command palette. It is not restored after a restart.
//!
//! A release with a feature tour shows the tour first (`feature_tour`),
//! once its images are on disk; finishing it opens the tab. Help > Feature
//! Tour plays the newest tour again.
use super::tab_router::OpenIn;
use super::*;
use crate::feature_tour::{FeatureTourEvent, FeatureTourView};
use crate::transcript::TranscriptView;
use socode_core::whats_new;
use std::time::{Duration, Instant};

actions!(application, [WhatsNew, FeatureTour]);

/// How long the tour's images may take to arrive before the notes open
/// without it.
const TOUR_IMAGES_WAIT: Duration = Duration::from_secs(8);

pub(super) struct OpenTour {
    pub(super) view: Entity<FeatureTourView>,
    _events: Subscription,
}

/// The tab's title and icon.
pub(super) const TITLE: &str = "What's New";
pub(super) const ICON: &str = "sparkles";

/// The page's content, built once: the notes never change while the app runs.
pub(super) enum Page {
    Notes(Entity<TranscriptView>),
    Empty,
}

impl Shell {
    /// Opens the What's New tab in the current scope, or shows it when it is
    /// open there already. A What's New tab in another scope closes first,
    /// so the window has one.
    pub(super) fn open_whats_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.tab_scope();
        let elsewhere: Vec<i64> = (self.workspace.view_panes.iter())
            .filter(|(pane, tab)| {
                **tab == TitleTab::WhatsNew && self.workspace.view_scopes.get(*pane) != Some(&scope)
            })
            .map(|(pane, _)| *pane)
            .collect();
        for pane in elsewhere {
            if self.workspace.tab_of(pane).is_some() && !self.workspace.close_pane(pane) {
                self.workspace.close(pane);
            }
        }
        self.workspace.prune_view_panes();
        self.open_view_tab(TitleTab::WhatsNew, OpenIn::default(), window, cx);
    }

    /// The What's New pane's body: the notes page, or a short note when the
    /// build has no release notes.
    pub(super) fn whats_new_surface(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let page = self.whats_new_page.get_or_insert_with(|| {
            match whats_new::page_markdown(&whats_new::all(), crate::version()) {
                Some(text) => Page::Notes(cx.new(|cx| TranscriptView::document(text, cx))),
                None => Page::Empty,
            }
        });
        match page {
            Page::Notes(view) => div()
                .id("whats-new-page")
                .debug_selector(|| "whats-new-page".into())
                .size_full()
                .min_w_0()
                .min_h_0()
                .child(view.clone())
                .into_any_element(),
            Page::Empty => div()
                .id("whats-new-empty")
                .debug_selector(|| "whats-new-empty".into())
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .child(icon(ICON, 20.).text_color(content(0.4)))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(content(0.6))
                        .child("No release notes yet"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.45))
                        .child(format!("SOCode {} has no release notes.", crate::version())),
                )
                .into_any_element(),
        }
    }

    /// On launch: records this version and, when it is an update with
    /// notes, opens the What's New tab once (not on a fresh install).
    pub(crate) fn whats_new_after_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = crate::version();
        let Ok(store) = locked(&self.store) else {
            return;
        };
        let previous = store.setting(whats_new::LAST_VERSION_KEY).ok().flatten();
        if previous.as_deref() == Some(current) {
            return;
        }
        if let Some(dir) = store.data_dir() {
            remove_old_note_files(&dir.join("whats-new"));
        }
        if let Err(error) = store.save_setting(whats_new::LAST_VERSION_KEY, current) {
            eprintln!("Cannot record the launched version: {error}");
            return;
        }
        drop(store);
        let notes = whats_new::current();
        if whats_new::show_after_launch(previous.as_deref(), current, notes.is_some()) {
            // After the restored tabs are in place.
            cx.defer_in(window, move |this, window, cx| match notes {
                Some(notes) if notes.tour.is_some() => this.start_feature_tour(notes, window, cx),
                _ => this.open_whats_new(window, cx),
            });
        }
    }

    /// Help > Feature Tour: the newest tour, or the notes when no release
    /// has one.
    pub(super) fn open_feature_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match whats_new::latest_tour() {
            Some(notes) => self.start_feature_tour(notes, window, cx),
            None => self.open_whats_new(window, cx),
        }
    }

    /// Gets the tour's images (from the data folder, downloading those it
    /// lacks), then shows the tour; the What's New tab instead when they do
    /// not arrive in time or the tour cannot start.
    fn start_feature_tour(
        &mut self,
        notes: whats_new::Notes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.feature_tour.is_some() || self.feature_tour_loading {
            return;
        }
        let (Some(tour), Some(script)) = (notes.tour, whats_new::tour_script(&notes.version))
        else {
            self.open_whats_new(window, cx);
            return;
        };
        let cache = locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(|dir| dir.join("tour")));
        let version = notes.version.clone();
        let names = tour.images.clone();
        let deadline = Instant::now() + TOUR_IMAGES_WAIT;
        let work = cx.background_executor().spawn(async move {
            let cache = cache.ok_or("SOCode has no data folder for the tour's images.")?;
            whats_new::load_tour_images(&version, &names, &cache, deadline)
        });
        self.feature_tour_loading = true;
        let title = notes.title;
        cx.spawn_in(window, async move |this, cx| {
            let images = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.feature_tour_loading = false;
                let ready = images.and_then(|images| {
                    let runtime = socode_core::visual::VisualRuntime::new(script)?;
                    Ok((runtime, images))
                });
                match ready {
                    Ok((runtime, images)) => {
                        let view = cx
                            .new(|cx| FeatureTourView::new(title, tour.steps, runtime, images, cx));
                        this.show_feature_tour(view, window, cx);
                    }
                    Err(error) => {
                        eprintln!("The feature tour is skipped: {error}");
                        this.open_whats_new(window, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn show_feature_tour(
        &mut self,
        view: Entity<FeatureTourView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(cx);
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            FeatureTourEvent::Finish => {
                this.feature_tour = None;
                this.open_whats_new(window, cx);
                cx.notify();
            }
        });
        window.focus(&view.focus_handle(cx), cx);
        self.feature_tour = Some(OpenTour {
            view,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn feature_tour_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.feature_tour.as_ref()?;
        // Keys go to the tour while it is open.
        let focus = open.view.focus_handle(cx);
        if !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .child(open.view.clone())
                .into_any_element(),
        )
    }
}

/// Builds before the What's New tab wrote each version's notes to
/// `<data>/whats-new/What's new in X.md` and opened that file: those files,
/// and the folder once empty, go.
fn remove_old_note_files(folder: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("What's new in ") && name.ends_with(".md") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let _ = std::fs::remove_dir(folder);
}

#[cfg(test)]
mod tests {
    #[test]
    fn old_note_files_go() {
        let data = tempfile::tempdir().unwrap();
        let folder = data.path().join("whats-new");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("What's new in 0.15.0.md"), "x").unwrap();
        super::remove_old_note_files(&folder);
        assert!(!folder.exists());
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("mine.txt"), "x").unwrap();
        super::remove_old_note_files(&folder);
        assert!(folder.join("mine.txt").exists(), "other files stay");
        super::remove_old_note_files(&data.path().join("missing"));
    }
}
