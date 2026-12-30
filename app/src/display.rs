//! Choosing the display that shows the music.

use crate::{with_state, App, LiveWindow, State};
use slint::winit_030::{
    winit::{
        event::WindowEvent,
        monitor::MonitorHandle,
        window::{Fullscreen, Window},
    },
    EventResult, WinitWindowAccessor,
};
use slint::{ComponentHandle, ModelRc, SharedString, Timer};
use std::time::Duration;

/// Which display to perform on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// The one the main window is on.
    #[default]
    Same,
    /// Any other, if there is one.
    Other,
    Named(String),
}

struct Display {
    name: String,
    /// In pixels.
    size: (u32, u32),
    monitor: MonitorHandle,
}

#[derive(Default)]
pub struct Displays {
    /// What the options offer.
    choices: Vec<Target>,
    /// How many music windows are on their way out.
    closing: u32,
}

impl Displays {
    pub fn closing(&self) -> bool {
        self.closing > 0
    }
}

impl Target {
    /// As it's kept in the settings.
    pub fn to_setting(&self) -> String {
        match self {
            Self::Same => String::new(),
            Self::Other => "*".into(),
            Self::Named(n) => n.clone(),
        }
    }

    pub fn from_setting(text: &str) -> Self {
        match text {
            "" => Self::Same,
            "*" => Self::Other,
            n => Self::Named(n.into()),
        }
    }

    /// The display to use. If the wanted one isn't there, stay on the
    /// current one, which Wayland may not know.
    fn choose(&self, names: &[&str], current: Option<usize>) -> Option<usize> {
        let wanted = match self {
            Self::Same => None,
            Self::Other => (0..names.len()).find(|i| Some(*i) != current),
            Self::Named(name) => names.iter().position(|n| n == name),
        };
        wanted.or(current)
    }
}

/// Tell displays of the same kind apart.
fn number_names(names: Vec<String>) -> Vec<String> {
    let mut all = Vec::<String>::new();
    for name in names {
        let mut unique = name.clone();
        let mut n = 1;
        while all.contains(&unique) {
            n += 1;
            unique = format!("{name} ({n})");
        }
        all.push(unique);
    }
    all
}

/// From left to right.
fn displays(window: &Window) -> Vec<Display> {
    let mut monitors: Vec<_> = window.available_monitors().collect();
    monitors.sort_by_key(|m| (m.position().x, m.position().y));
    let names = monitors.iter().map(name).collect();
    monitors
        .into_iter()
        .zip(number_names(names))
        .map(|(monitor, name)| Display {
            name,
            size: monitor.size().into(),
            monitor,
        })
        .collect()
}

fn name(monitor: &MonitorHandle) -> String {
    #[cfg(target_os = "macos")]
    if let Some(name) = mac_name(monitor) {
        return name;
    }
    let name = monitor.name().unwrap_or_else(|| "Display".into());
    // Windows calls them \\.\DISPLAY1.
    name.trim_start_matches(r"\\.\").into()
}

/// The name in the system settings. winit only has a number. Both know where
/// the displays are, but macOS counts from the bottom of the first one.
#[cfg(target_os = "macos")]
fn mac_name(monitor: &MonitorHandle) -> Option<String> {
    let main_thread = objc2::MainThreadMarker::new()?;
    let at = monitor.position().to_logical::<f64>(monitor.scale_factor());
    let screens = objc2_app_kit::NSScreen::screens(main_thread);
    let height = screens.firstObject()?.frame().size.height;
    let screen = screens.iter().find(|s| {
        let f = s.frame();
        let top = height - f.origin.y - f.size.height;
        (f.origin.x - at.x).abs() < 1.0 && (top - at.y).abs() < 1.0
    })?;
    Some(screen.localizedName().to_string())
}

/// Whether macOS is leaving full-screen. It shows a picture of the screen
/// meanwhile, in a window without any borders.
#[cfg(target_os = "macos")]
fn animating() -> bool {
    use objc2_app_kit::{NSApplication, NSWindowStyleMask};
    let Some(main_thread) = objc2::MainThreadMarker::new() else {
        return false;
    };
    let app = NSApplication::sharedApplication(main_thread);
    app.windows().iter().any(|w| {
        w.isVisible() && w.styleMask() == NSWindowStyleMask::Borderless
    })
}

#[cfg(not(target_os = "macos"))]
fn animating() -> bool {
    false
}

fn chosen_monitor(main: &Window, target: &Target) -> Option<MonitorHandle> {
    let displays = displays(main);
    let current = main.current_monitor();
    let current = displays
        .iter()
        .position(|d| Some(&d.monitor) == current.as_ref());
    let names: Vec<_> = displays.iter().map(|d| d.name.as_str()).collect();
    let chosen = target.choose(&names, current)?;
    Some(displays[chosen].monitor.clone())
}

/// Put a new window in the middle of a display.
fn place(window: &slint::Window, monitor: &MonitorHandle) {
    const SIZE: (f64, f64) = (1000.0, 700.0);
    let scale = monitor.scale_factor();
    let at = monitor.position().to_logical::<f64>(scale);
    let size = monitor.size().to_logical::<f64>(scale);
    let at = slint::LogicalPosition::new(
        (at.x + (size.width - SIZE.0) / 2.0) as f32,
        (at.y + (size.height - SIZE.1) / 2.0) as f32,
    );
    if cfg!(target_os = "macos") {
        window.set_position(at);
    } else {
        // These count pixels, which may differ between displays.
        window.set_position(at.to_physical(scale as f32));
    }
}

/// Close a music window, once macOS has finished leaving full-screen. If it
/// went away during the animation, it could leave an empty desktop behind.
fn close(window: LiveWindow, ticks: u32) {
    const EVERY: Duration = Duration::from_millis(250);
    const EARLIEST: u32 = 4;
    const LATEST: u32 = 20;
    let wait = cfg!(target_os = "macos")
        && (ticks < EARLIEST || (animating() && ticks < LATEST));
    if wait {
        return Timer::single_shot(EVERY, move || close(window, ticks + 1));
    }
    let _ = window.hide();
    with_state(|s| {
        s.displays.closing -= 1;
        let ui = s.ui();
        if s.live.is_none() {
            ui.window().with_winit_window(Window::focus_window);
            ui.invoke_focus_tree();
        }
    });
}

impl State {
    fn live_monitor(&self) -> Option<MonitorHandle> {
        let target = &self.settings.live_display;
        let ui = self.ui();
        let chosen = |w: &Window| chosen_monitor(w, target);
        ui.window().with_winit_window(chosen).flatten()
    }

    /// Show the music window, on the display that is meant for it.
    pub fn show_stage(&mut self) {
        let Some(live) = &self.live else { return };
        let stage = live.window.clone_strong();
        if let Some(monitor) = self.live_monitor() {
            place(stage.window(), &monitor);
        }
        // Draw the pages again with the right number of pixels, once Slint
        // knows about it.
        stage.window().on_winit_window_event(|_, event| {
            if let WindowEvent::ScaleFactorChanged { .. } = event {
                Timer::single_shot(Duration::ZERO, || {
                    with_state(State::live_layout);
                });
            }
            EventResult::Propagate
        });
        if let Err(e) = stage.show() {
            self.leave_live();
            return self.message(&e.to_string());
        }
        let windowed = self.windowed;
        let ui = self.ui();
        // It takes a moment until the window exists. When VirtMus starts with
        // the music, so does the main window, which tells the displays.
        let _ = slint::spawn_local(async move {
            let _ = ui.window().winit_window().await;
            let Ok(window) = stage.window().winit_window().await else {
                return;
            };
            let mut wanted = false;
            let mut monitor = None;
            with_state(|s| {
                wanted = s.live.as_ref().is_some_and(|l| {
                    std::ptr::eq(l.window.window(), stage.window())
                });
                monitor = s.live_monitor();
            });
            if !wanted {
                return;
            }
            // Slint can't choose the display, so ask winit.
            if !windowed {
                window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
            }
            window.focus_window();
            with_state(State::live_layout);
        });
    }

    pub fn close_stage(&mut self, stage: LiveWindow) {
        self.displays.closing += 1;
        let full = stage.window().with_winit_window(|w| {
            let full = w.fullscreen().is_some();
            w.set_fullscreen(None);
            full
        });
        let ticks = if full == Some(true) { 0 } else { u32::MAX };
        // Not now, because the window may be handling the key that closes it.
        Timer::single_shot(Duration::ZERO, move || close(stage, ticks));
    }

    /// Offer the displays that are there now. The chosen one stays, even if
    /// it isn't connected.
    pub fn show_displays(&mut self) {
        let ui = self.ui();
        let found = ui.window().with_winit_window(displays);
        let mut choices = vec![Target::Same, Target::Other];
        let mut labels: Vec<SharedString> = vec![
            "The display VirtMus is on".into(),
            "Another display, if there is one".into(),
        ];
        for d in found.unwrap_or_default() {
            let (width, height) = d.size;
            labels.push(format!("{} ({width} × {height})", d.name).into());
            choices.push(Target::Named(d.name));
        }
        let chosen = &self.settings.live_display;
        if let (Target::Named(name), false) =
            (chosen, choices.contains(chosen))
        {
            labels.push(format!("{name} (not connected)").into());
            choices.push(chosen.clone());
        }
        let index = choices.iter().position(|c| c == chosen).unwrap_or(0);
        let g = ui.global::<App>();
        g.set_displays(ModelRc::from(labels.as_slice()));
        g.set_live_display(index as i32);
        self.displays.choices = choices;
    }

    pub fn chosen_display(&self) -> Target {
        let index = self.ui().global::<App>().get_live_display();
        let chosen = self.displays.choices.get(index as usize);
        chosen.cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_a_display() {
        let names = ["Laptop", "TV", "TV (2)"];
        let one = |n: &str| Target::Named(n.into());
        for (target, current, expected) in [
            (Target::Same, Some(1), Some(1)),
            (Target::Other, Some(0), Some(1)),
            (Target::Other, Some(1), Some(0)),
            (one("TV (2)"), Some(0), Some(2)),
            // Already there.
            (one("TV"), Some(1), Some(1)),
            // Not connected.
            (one("Projector"), Some(0), Some(0)),
            // Wayland may not know where the window is.
            (one("Laptop"), None, Some(0)),
            (Target::Same, None, None),
        ] {
            assert_eq!(target.choose(&names, current), expected, "{target:?}");
        }
        assert_eq!(Target::Other.choose(&["Laptop"], Some(0)), Some(0));
    }

    #[test]
    fn numbers_equal_names() {
        let names = ["TV", "Laptop", "TV", "TV"].map(String::from);
        assert_eq!(
            number_names(names.into()),
            ["TV", "Laptop", "TV (2)", "TV (3)"]
        );
    }
}
