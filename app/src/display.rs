//! Choosing the display that shows the music.

use crate::{with_state, App, State};
use slint::winit_030::{
    winit::{
        dpi::LogicalPosition,
        monitor::MonitorHandle,
        window::{Fullscreen, Window},
    },
    WinitWindowAccessor,
};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode};
use std::time::Duration;

/// Which display to perform on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// The one the window is on.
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

/// What the options offer, and the way back from another display.
#[derive(Default)]
pub struct Displays {
    choices: Vec<Target>,
    /// Where the window was before it moved to another display.
    home: Option<LogicalPosition<f64>>,
    going_home: Timer,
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

    /// The display to move to. `None` if the window can stay where it is.
    fn choose(&self, names: &[&str], current: Option<usize>) -> Option<usize> {
        let wanted = match self {
            Self::Same => None,
            Self::Other => (0..names.len()).find(|i| Some(*i) != current),
            Self::Named(name) => names.iter().position(|n| n == name),
        };
        wanted.filter(|i| Some(*i) != current)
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

fn position(window: &Window) -> Option<LogicalPosition<f64>> {
    let at = window.outer_position().ok()?;
    Some(at.to_logical(window.scale_factor()))
}

/// The display to move the window to, if it has to move.
fn other_monitor(window: &Window, target: &Target) -> Option<MonitorHandle> {
    let displays = displays(window);
    let current = window.current_monitor();
    let current = displays
        .iter()
        .position(|d| Some(&d.monitor) == current.as_ref());
    let names: Vec<_> = displays.iter().map(|d| d.name.as_str()).collect();
    let chosen = target.choose(&names, current)?;
    Some(displays[chosen].monitor.clone())
}

impl State {
    /// Fill the display that is meant for the music. Slint can't choose one,
    /// so ask winit. Slint notices by itself, and gets confused if it's told
    /// as well.
    pub fn enter_fullscreen(&mut self) {
        let ui = self.ui();
        self.displays.going_home.stop();
        let target = &self.settings.live_display;
        let home = ui.window().with_winit_window(|w| {
            let monitor = other_monitor(w, target);
            let home = monitor.as_ref().and_then(|_| position(w));
            w.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
            home
        });
        match home {
            Some(home) => self.displays.home = self.displays.home.or(home),
            // The window doesn't exist yet.
            None => ui.window().set_fullscreen(true),
        }
    }

    pub fn leave_fullscreen(&mut self) {
        let ui = self.ui();
        let window = ui.window();
        let left = window.with_winit_window(|w| w.set_fullscreen(None));
        if left.is_none() {
            window.set_fullscreen(false);
        }
        // The other systems do this themselves, or don't allow it.
        if cfg!(target_os = "macos") {
            self.go_home();
        } else {
            self.displays.home = None;
        }
    }

    /// Move the window back to where it was, once macOS has finished leaving
    /// full-screen. If the window is moved during the animation, it can't
    /// become full-screen the next time.
    fn go_home(&mut self) {
        const EVERY: Duration = Duration::from_millis(250);
        const EARLIEST: u32 = 4;
        const LATEST: u32 = 20;
        let Some(home) = self.displays.home else {
            return;
        };
        let mut ticks = 0;
        let step = move || {
            ticks += 1;
            if ticks < EARLIEST || (animating() && ticks < LATEST) {
                return;
            }
            with_state(|s| {
                s.displays.home = None;
                s.displays.going_home.stop();
                s.ui()
                    .window()
                    .with_winit_window(|w| w.set_outer_position(home));
            });
        };
        let timer = &self.displays.going_home;
        timer.start(TimerMode::Repeated, EVERY, step);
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
            (Target::Same, Some(1), None),
            (Target::Other, Some(0), Some(1)),
            (Target::Other, Some(1), Some(0)),
            (one("TV (2)"), Some(0), Some(2)),
            // Already there.
            (one("TV"), Some(1), None),
            // Not connected.
            (one("Projector"), Some(0), None),
            // Wayland may not know where the window is.
            (one("Laptop"), None, Some(0)),
        ] {
            assert_eq!(target.choose(&names, current), expected, "{target:?}");
        }
        assert_eq!(Target::Other.choose(&["Laptop"], Some(0)), None);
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
