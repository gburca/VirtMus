//! Page strip geometry, in logical pixels. Positions are measured in pages, so
//! 2.5 is halfway through the third page.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Side by side, as high as the window.
    Horizontal,
    /// Below each other, as wide as the window.
    Vertical,
    /// One whole page at a time, centred.
    Single,
}

pub struct Strip {
    pub pages: Vec<Rect>,
    /// Where each page's part of the strip starts, and how long it is.
    slots: Vec<(f32, f32)>,
    /// Window length along the strip.
    window: f32,
    /// The last position: the last page at the edge of the window, or further
    /// on if that page is longer than the window.
    end: f32,
}

const EPS: f32 = 1e-3;

impl Strip {
    pub fn new(
        sizes: &[(f32, f32)],
        (win_w, win_h): (f32, f32),
        mode: Mode,
    ) -> Self {
        let vertical = mode == Mode::Vertical;
        let window = if vertical { win_h } else { win_w };
        let (mut pages, mut slots, mut at) = (vec![], vec![], 0.0);
        for &(w, h) in sizes {
            let scale = if vertical {
                win_w / w
            } else {
                (win_h / h).min(win_w / w)
            };
            let (w, h) = (w * scale, h * scale);
            let y = (win_h - h) / 2.0;
            let (rect, len) = match mode {
                Mode::Horizontal => (Rect { x: at, y, w, h }, w),
                Mode::Vertical => (
                    Rect {
                        x: 0.0,
                        y: at,
                        w,
                        h,
                    },
                    h,
                ),
                Mode::Single => (
                    Rect {
                        x: at + (win_w - w) / 2.0,
                        y,
                        w,
                        h,
                    },
                    win_w,
                ),
            };
            pages.push(rect);
            slots.push((at, len));
            at += len;
        }
        let end = slots.last().map_or(0.0, |(_, len)| {
            (slots.len() - 1) as f32 + ((len - window) / len).max(0.0)
        });
        Self {
            pages,
            slots,
            window,
            end,
        }
    }

    pub fn offset(&self, pos: f32) -> f32 {
        if self.slots.is_empty() {
            return 0.0;
        }
        let i = (pos.max(0.0) as usize).min(self.slots.len() - 1);
        let (start, len) = self.slots[i];
        start + (pos - i as f32) * len
    }

    /// Split `step` evenly if it would move by more than a window and skip
    /// unseen music.
    fn safe_step(&self, step: f32) -> f32 {
        let longest = self.slots.iter().map(|s| s.1).fold(0.0, f32::max);
        step / (step * longest / self.window - EPS).ceil().max(1.0)
    }

    /// The next stop, `step` pages on (or back). `None` at the end (or start).
    /// Stops are multiples of `step`, so turning back always lands where you
    /// came from.
    pub fn turn(&self, pos: f32, step: f32, forward: bool) -> Option<f32> {
        let step = self.safe_step(step);
        if forward {
            let next = ((pos / step + EPS).floor() + 1.0) * step;
            (pos < self.end - EPS).then_some(next.min(self.end))
        } else {
            let prev = ((pos / step - EPS).ceil() - 1.0) * step;
            (pos > EPS).then_some(prev.max(0.0))
        }
    }

    pub fn clamp(&self, pos: f32) -> f32 {
        pos.clamp(0.0, self.end)
    }

    /// Pages at least partly on screen at `pos`.
    pub fn visible(&self, pos: f32) -> std::ops::Range<usize> {
        let from = self.offset(pos);
        let to = from + self.window;
        // Slots are in order, so this stays quick with thousands of pages.
        let first = self
            .slots
            .partition_point(|(start, len)| start + len <= from + 0.01);
        let last = self.slots.partition_point(|(start, _)| *start < to - 0.01);
        first..last.max(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LETTER: (f32, f32) = (612.0, 792.0);
    const WIDE: (f32, f32) = (1920.0, 1080.0);

    #[test]
    fn side_by_side_pages_fill_the_height() {
        let s = Strip::new(&[LETTER; 5], WIDE, Mode::Horizontal);
        assert!((s.pages[0].h - 1080.0).abs() < 0.01);
        assert_eq!(s.visible(0.0), 0..3);
        assert_eq!(s.offset(1.0), s.pages[1].x);
    }

    #[test]
    fn one_page_at_a_time() {
        let s = Strip::new(&[LETTER, (792.0, 612.0)], WIDE, Mode::Single);
        assert!((s.pages[0].x * 2.0 + s.pages[0].w - WIDE.0).abs() < 0.01);
        assert_eq!((s.visible(0.0), s.visible(1.0)), (0..1, 1..2));
        assert_eq!(
            (s.turn(0.0, 1.0, true), s.turn(1.0, 1.0, true)),
            (Some(1.0), None)
        );
    }

    #[test]
    fn turning_back_retraces_the_same_stops() {
        use Mode::*;
        for (mode, step) in [
            (Horizontal, 1.0),
            (Horizontal, 0.5),
            (Vertical, 1.0),
            (Vertical, 0.5),
            (Vertical, 0.4),
        ] {
            let s = Strip::new(&[LETTER; 7], WIDE, mode);
            let mut stops = vec![0.0];
            while let Some(p) = s.turn(*stops.last().unwrap(), step, true) {
                stops.push(p);
            }
            let end = *stops.last().unwrap();
            let (start, len) = s.slots[6];
            assert!(
                s.offset(end) >= start - 0.5,
                "the last page reaches the edge"
            );
            assert!(
                s.offset(end) + s.window >= start + len - 0.5,
                "and is shown to its end"
            );
            // Every turn moves the page, so no pedal press is wasted.
            assert!(stops.windows(2).all(|w| s.offset(w[0]) < s.offset(w[1])));
            // And none skips music that was never shown.
            assert!(stops
                .windows(2)
                .all(|w| s.offset(w[1]) - s.offset(w[0]) <= s.window + 0.5));
            while let Some(p) = s.turn(*stops.last().unwrap(), step, false) {
                stops.pop();
                assert!((p - stops.last().unwrap()).abs() < 1e-3);
            }
            assert_eq!(stops, [0.0]);
        }
    }

    #[test]
    fn mixed_page_sizes_and_no_pages() {
        let s = Strip::new(
            &[LETTER, (792.0, 612.0), (100.0, 1000.0)],
            WIDE,
            Mode::Horizontal,
        );
        assert!(s
            .pages
            .iter()
            .all(|r| r.w <= WIDE.0 + 0.01 && r.h <= WIDE.1 + 0.01));
        let s = Strip::new(&[], WIDE, Mode::Horizontal);
        assert_eq!((s.offset(0.0), s.turn(0.0, 1.0, true)), (0.0, None));
        assert_eq!(s.visible(0.0), 0..0);
    }
}
