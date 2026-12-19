use gpui::{App, Bounds, DisplayId, Pixels, PlatformDisplay, Size, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct WindowState {
    size: [f32; 2],
    maximized: bool,
    fullscreen: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            size: [1180., 800.],
            maximized: false,
            fullscreen: false,
        }
    }
}

impl WindowState {
    pub fn bounds(self, cx: &App) -> WindowBounds {
        let [width, height] = self.size;
        let size = if width.is_finite() && height.is_finite() && width > 0. && height > 0. {
            size(px(width.max(820.)), px(height.max(520.)))
        } else {
            size(px(1180.), px(800.))
        };
        let bounds = Bounds::centered(None, size, cx);
        if self.fullscreen {
            WindowBounds::Fullscreen(bounds)
        } else if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }

    pub fn from_bounds(bounds: WindowBounds) -> Option<Self> {
        let mut state = Self::default();
        let inner = bounds.get_bounds();
        let width = inner.size.width.as_f32();
        let height = inner.size.height.as_f32();
        if matches!(bounds, WindowBounds::Windowed(_))
            && (!width.is_finite() || !height.is_finite() || width <= 0. || height <= 0.)
        {
            return None;
        }
        if width.is_finite() && height.is_finite() && width > 0. && height > 0. {
            state.size = [width, height];
        }
        state.maximized = matches!(bounds, WindowBounds::Maximized(_));
        state.fullscreen = matches!(bounds, WindowBounds::Fullscreen(_));
        Some(state)
    }

    /// Restores this state centered on `display` (or the primary display),
    /// clamped to at least `min_size` and at most the display's visible area.
    pub fn bounds_on_display(
        self,
        display: Option<Rc<dyn PlatformDisplay>>,
        min_size: Size<Pixels>,
        cx: &App,
    ) -> (Option<DisplayId>, WindowBounds) {
        let [width, height] = self.size;
        let mut target = if width.is_finite() && height.is_finite() && width > 0. && height > 0. {
            size(px(width), px(height))
        } else {
            size(px(1180.), px(800.))
        };
        target.width = target.width.max(min_size.width);
        target.height = target.height.max(min_size.height);
        let (display_id, bounds) = match display.or_else(|| cx.primary_display()) {
            Some(display) => {
                let area = display.visible_bounds();
                let width = target.width.min(area.size.width);
                let height = target.height.min(area.size.height);
                let origin = point(
                    area.origin.x + (area.size.width - width) / 2.,
                    area.origin.y + (area.size.height - height) / 2.,
                );
                (Some(display.id()), Bounds::new(origin, size(width, height)))
            }
            None => (None, Bounds::centered(None, target, cx)),
        };
        let window_bounds = if self.fullscreen {
            WindowBounds::Fullscreen(bounds)
        } else if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        (display_id, window_bounds)
    }

    pub fn update(&mut self, bounds: WindowBounds) -> bool {
        let mut next = *self;
        next.maximized = matches!(bounds, WindowBounds::Maximized(_));
        next.fullscreen = matches!(bounds, WindowBounds::Fullscreen(_));
        if let WindowBounds::Windowed(bounds) = bounds {
            let width = bounds.size.width.as_f32();
            let height = bounds.size.height.as_f32();
            if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
                return false;
            }
            next.size = [width, height];
        }
        if next == *self {
            return false;
        }
        *self = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, point};

    #[gpui::test]
    fn window_state_restores_size_and_mode_without_losing_normal_size(cx: &mut TestAppContext) {
        let normal = Bounds::new(point(px(10.), px(20.)), size(px(1440.), px(900.)));
        let screen = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
        let mut state = WindowState::default();
        assert!(state.update(WindowBounds::Windowed(normal)));
        assert!(!state.update(WindowBounds::Windowed(normal)));
        for mode in [
            WindowBounds::Maximized(screen),
            WindowBounds::Fullscreen(screen),
        ] {
            assert!(state.update(mode));
            let saved = serde_json::to_string(&state).unwrap();
            let restored: WindowState = serde_json::from_str(&saved).unwrap();
            let bounds = cx.update(|cx| restored.bounds(cx));
            assert_eq!(bounds.get_bounds().size, normal.size);
            assert_eq!(
                std::mem::discriminant(&bounds),
                std::mem::discriminant(&mode)
            );
        }
        assert!(state.update(WindowBounds::Windowed(normal)));
        assert!(matches!(
            cx.update(|cx| state.bounds(cx)),
            WindowBounds::Windowed(_)
        ));
    }

    #[gpui::test]
    fn window_state_defaults_and_rejects_invalid_sizes(cx: &mut TestAppContext) {
        let state: WindowState = serde_json::from_str("{}").unwrap();
        assert_eq!(
            cx.update(|cx| state.bounds(cx)).get_bounds().size,
            size(px(1180.), px(800.))
        );
        for dimensions in [
            [0., 0.],
            [-1., 700.],
            [f32::NAN, 800.],
            [900., f32::INFINITY],
        ] {
            let mut invalid = WindowState {
                size: dimensions,
                ..state
            };
            assert_eq!(
                cx.update(|cx| invalid.bounds(cx)).get_bounds().size,
                size(px(1180.), px(800.))
            );
            assert!(!invalid.update(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(dimensions[0]), px(dimensions[1])),
            ))));
        }
        let small = WindowState {
            size: [100., 100.],
            ..state
        };
        assert_eq!(
            cx.update(|cx| small.bounds(cx)).get_bounds().size,
            size(px(820.), px(520.))
        );
    }

    #[gpui::test]
    fn bounds_on_display_centers_and_clamps_to_min_and_display_area(cx: &mut TestAppContext) {
        let mut state = WindowState::from_bounds(WindowBounds::Windowed(Bounds::new(
            point(px(15.), px(25.)),
            size(px(500.), px(300.)),
        )))
        .expect("valid windowed bounds");
        let display = cx
            .update(|cx| cx.primary_display())
            .expect("primary display");
        let area = display.visible_bounds();

        // Clamps up to the diff window's 640 x 420 minimum (not the main window's 820 x 520).
        let (display_id, bounds) = cx.update(|cx| {
            state.bounds_on_display(Some(display.clone()), size(px(640.), px(420.)), cx)
        });
        assert_eq!(display_id, Some(display.id()));
        assert!(matches!(bounds, WindowBounds::Windowed(_)));
        assert_eq!(bounds.get_bounds().size, size(px(640.), px(420.)));
        assert_eq!(
            bounds.get_bounds().origin,
            point(
                area.origin.x + (area.size.width - px(640.)) / 2.,
                area.origin.y + (area.size.height - px(420.)) / 2.,
            )
        );

        // Clamps down to the display's visible area when larger than the display.
        assert!(state.update(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(area.size.width + px(500.), area.size.height + px(500.)),
        ))));
        let (_, clamped) = cx.update(|cx| {
            state.bounds_on_display(Some(display.clone()), size(px(640.), px(420.)), cx)
        });
        assert_eq!(clamped.get_bounds().size, area.size);

        // Maximized and Fullscreen preserve the last windowed size while carrying the mode.
        assert!(state.update(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(900.), px(620.)),
        ))));
        assert!(state.update(WindowBounds::Maximized(area)));
        let (_, maximized) = cx.update(|cx| {
            state.bounds_on_display(Some(display.clone()), size(px(640.), px(420.)), cx)
        });
        assert!(matches!(maximized, WindowBounds::Maximized(_)));
        assert_eq!(maximized.get_bounds().size, size(px(900.), px(620.)));

        assert!(state.update(WindowBounds::Fullscreen(area)));
        let (_, fullscreen) = cx.update(|cx| {
            state.bounds_on_display(Some(display.clone()), size(px(640.), px(420.)), cx)
        });
        assert!(matches!(fullscreen, WindowBounds::Fullscreen(_)));
        assert_eq!(fullscreen.get_bounds().size, size(px(900.), px(620.)));
    }
}
