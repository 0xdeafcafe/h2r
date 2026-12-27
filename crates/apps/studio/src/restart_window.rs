use serde::{Deserialize, Serialize};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window, WindowAttributes};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    rect: Option<Rect>,
    monitor: Option<Monitor>,
    maximised: bool,
    fullscreen: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Rect {
    monitor: Option<Monitor>,
    offset: Option<[i32; 2]>,
    size: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Monitor {
    name: Option<String>,
    origin: [i32; 2],
    size: [u32; 2],
}

impl Monitor {
    fn of(monitor: &MonitorHandle) -> Self {
        let origin = monitor.position();
        let size = monitor.size();
        Self {
            name: monitor.name(),
            origin: [origin.x, origin.y],
            size: [size.width, size.height],
        }
    }

    fn find(&self, event_loop: &ActiveEventLoop) -> Option<MonitorHandle> {
        if let Some(exact) = event_loop
            .available_monitors()
            .find(|m| Self::of(m) == *self)
        {
            return Some(exact);
        }
        let name = self.name.as_ref()?;
        let mut named = event_loop
            .available_monitors()
            .filter(|m| m.name().as_ref() == Some(name));
        let monitor = named.next()?;
        named.next().is_none().then_some(monitor)
    }
}

impl SavedWindow {
    pub fn remember(&mut self, window: &Window) {
        self.fullscreen = window.fullscreen().is_some();
        self.maximised = window.is_maximized();
        let monitor = window.current_monitor().as_ref().map(Monitor::of);
        // Some compositors can't name a monitor until the window is mapped.
        if monitor.is_some() {
            self.monitor = monitor.clone();
        }
        if self.fullscreen || self.maximised || window.is_minimized() == Some(true) {
            return;
        }
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        if size.width <= 0.0 || size.height <= 0.0 {
            return;
        }
        let [x, y] = monitor.as_ref().map_or([0, 0], |m| m.origin);
        let offset = window
            .outer_position()
            .ok()
            .map(|pos| [pos.x.saturating_sub(x), pos.y.saturating_sub(y)]);
        self.rect = Some(Rect {
            monitor,
            offset,
            size: [size.width, size.height],
        });
    }

    pub fn attributes(
        &self,
        mut look: WindowAttributes,
        event_loop: &ActiveEventLoop,
    ) -> WindowAttributes {
        if let Some(rect) = &self.rect {
            let [w, h] = rect.size;
            if w > 0.0
                && h > 0.0
                && w.is_finite()
                && h.is_finite()
                && w <= 32_768.0
                && h <= 32_768.0
            {
                look = look.with_inner_size(LogicalSize::new(w, h));
            }
            if let Some([x, y]) = rect.offset
                && let Some(monitor) = rect.monitor.as_ref().and_then(|m| m.find(event_loop))
            {
                let origin = monitor.position();
                let extent = monitor.size();
                // Preserve an intentionally overhanging window, but keep
                // its title reachable after a display resolution changes.
                let bounded = |offset: i32, size: u32| {
                    offset.clamp(-32, size.saturating_sub(32).min(i32::MAX as u32) as i32)
                };
                let [x, y] = if rect
                    .monitor
                    .as_ref()
                    .is_some_and(|m| m.size == [extent.width, extent.height])
                {
                    [x, y]
                } else {
                    [bounded(x, extent.width), bounded(y, extent.height)]
                };
                look = look.with_position(PhysicalPosition::new(
                    origin.x.saturating_add(x),
                    origin.y.saturating_add(y),
                ));
            }
        }
        if self.fullscreen {
            let monitor = self.monitor.as_ref().and_then(|m| m.find(event_loop));
            look = look.with_fullscreen(Some(Fullscreen::Borderless(monitor)));
        } else if self.maximised {
            look = look.with_maximized(true);
        }
        look
    }
}
