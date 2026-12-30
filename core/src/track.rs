//! A recording to play along with, and when the pages turn in it.

use crate::model::{escape, FileRef};
use crate::Result;
use roxmltree::Node;
use std::fmt::Write as _;

/// Turns that follow each other within this many seconds are one, over several
/// pages.
const TOGETHER: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Seconds from the start of the recording.
    pub time: f32,
    /// What is at the edge of the screen from then on, in pages from the start
    /// of the song: 2.5 is halfway through the third page.
    pub page: f32,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub file: FileRef,
    /// In the order of their times.
    pub turns: Vec<Turn>,
}

impl Track {
    /// Where the music is at this time.
    pub fn page_at(&self, time: f32) -> f32 {
        let passed = self.turns.len() - self.turns_after(time).len();
        self.turns[..passed].last().map_or(0.0, |t| t.page)
    }

    /// The turns that are still to come.
    pub fn turns_after(&self, time: f32) -> &[Turn] {
        &self.turns[self.turns.partition_point(|t| t.time <= time)..]
    }

    /// When a page is first reached, to start from there.
    pub fn time_of(&self, page: usize) -> f32 {
        let page = page as f32;
        if page < 1.0 {
            return 0.0;
        }
        self.turns
            .iter()
            .find(|t| (page..page + 1.0).contains(&t.page))
            .or_else(|| {
                // It never gets to the edge. Start with it further in.
                let next = self.turns.iter().position(|t| t.page > page);
                let before = next.unwrap_or(self.turns.len());
                self.turns[..before].last()
            })
            .map_or(0.0, |t| t.time)
    }

    /// The places on a page that the music turns to, and when. The start of
    /// the page is always among them, except on the first page.
    pub fn times_of(&self, page: usize) -> Vec<(f32, Option<f32>)> {
        let start = page as f32;
        let turns = self.turns.iter().map(|t| (t.page, Some(t.time)));
        let mut times: Vec<_> = turns
            .filter(|(p, _)| (start..start + 1.0).contains(p))
            .collect();
        if page > 0 && times.iter().all(|(p, _)| *p != start) {
            times.insert(0, (start, None));
        }
        times
    }

    /// Set when a page turns, as someone typed it. Nothing means that it
    /// doesn't.
    pub fn set_time(&mut self, page: f32, time: &str) -> Result<()> {
        let mut turns = self.turns.clone();
        turns.retain(|t| t.page != page);
        if !time.trim().is_empty() {
            let time = seconds(time.trim()).filter(|t| t.is_finite());
            let time = time.ok_or("The time should be like 1:23.4")?;
            turns.push(Turn {
                time: rounded(time),
                page,
            });
        }
        self.turns = in_order(turns)?;
        Ok(())
    }

    pub(crate) fn read(song: Node) -> Option<Self> {
        let node = song.children().find(|n| n.has_tag_name("Track"))?;
        let file = node.children().find(|n| n.has_tag_name("sourceFile"))?;
        let mut turns: Vec<_> = node
            .children()
            .filter(|n| n.has_tag_name("turn"))
            .filter_map(|n| {
                let number = |name| n.attribute(name)?.parse::<f32>().ok();
                Turn::checked(number("time")?, number("page")?)
            })
            .collect();
        sort(&mut turns);
        Some(Self {
            file: FileRef::read(file)?,
            turns,
        })
    }

    pub(crate) fn to_xml(&self) -> String {
        let mut x = format!(
            "  <Track>\n    <sourceFile{}>{}</sourceFile>\n",
            self.file.attribute(),
            escape(&self.file.path)
        );
        for t in &self.turns {
            let _ = writeln!(
                x,
                "    <turn time=\"{}\" page=\"{}\"/>",
                t.time,
                t.number()
            );
        }
        x.push_str("  </Track>\n");
        x
    }
}

impl Turn {
    /// A turn as it's written: pages count from 1.
    fn checked(time: f32, page: f32) -> Option<Self> {
        let fine = time.is_finite() && time >= 0.0;
        (fine && page.is_finite() && page >= 1.0).then_some(Self {
            time,
            page: page - 1.0,
        })
    }

    fn number(self) -> f32 {
        number_of(self.page)
    }
}

/// The page as it's written: from 1, and not too precise.
pub fn number_of(page: f32) -> f32 {
    ((page + 1.0) * 1000.0).round() / 1000.0
}

fn sort(turns: &mut [Turn]) {
    turns.sort_by(|a, b| a.time.total_cmp(&b.time));
}

/// Sort the turns, and make sure that the music only goes forward.
fn in_order(mut turns: Vec<Turn>) -> Result<Vec<Turn>> {
    sort(&mut turns);
    for pair in turns.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a.time >= b.time || a.page >= b.page {
            return Err(format!(
                "Page {} at {} and page {} at {} are not in order.",
                a.number(),
                clock(a.time),
                b.number(),
                clock(b.time)
            ));
        }
    }
    Ok(turns)
}

/// A tenth of a second is close enough, and easier to edit.
fn rounded(time: f32) -> f32 {
    (time * 10.0).round() / 10.0
}

/// Minutes and seconds.
pub fn clock(time: f32) -> String {
    let tenths = (time * 10.0).round() as u32;
    format!("{}:{:02}.{}", tenths / 600, tenths % 600 / 10, tenths % 10)
}

/// The turns as lines of text, to edit by hand.
pub fn to_text(turns: &[Turn]) -> String {
    turns.iter().fold(String::new(), |mut text, t| {
        let _ = writeln!(text, "{}   {}", clock(t.time), t.number());
        text
    })
}

/// Read what `to_text` wrote, after it was edited.
pub fn from_text(text: &str, pages: usize) -> Result<Vec<Turn>> {
    let mut turns = vec![];
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fail =
            |why: &str| format!("Line {}, “{}”: {why}", i + 1, line.trim());
        let words: Vec<&str> = line.split_whitespace().collect();
        let &[time, page] = &words[..] else {
            return Err(fail("this should be a time and a page."));
        };
        let turn = seconds(time)
            .zip(number(page))
            .and_then(|(time, page)| Turn::checked(rounded(time), page))
            .ok_or_else(|| fail("this should be like 1:23.4   5"))?;
        if turn.page >= pages as f32 {
            return Err(fail(&format!("the song has {pages} page(s).")));
        }
        turns.push(turn);
    }
    in_order(turns)
}

fn number(text: &str) -> Option<f32> {
    text.replace(',', ".").parse().ok()
}

/// `1:23.4`, `83.4` or `1:02:03`.
fn seconds(text: &str) -> Option<f32> {
    text.split(':').try_fold(0.0, |sum, part| {
        let part = number(part).filter(|p| *p >= 0.0)?;
        Some(sum * 60.0 + part)
    })
}

/// Notes the turns made by hand while the recording plays.
#[derive(Default)]
pub struct Recorder {
    turns: Vec<Turn>,
    /// When the last of them was made. `None` if another one can't belong to
    /// it.
    last: Option<f32>,
}

impl Recorder {
    pub fn turn(&mut self, time: f32, page: f32) {
        const SAME: f32 = 1e-3;
        let together = self.last.is_some_and(|last| time - last < TOGETHER);
        let mut start = rounded(time);
        let mut undone = false;
        // Music only goes forward, so turning back corrects a mistake.
        while let Some(t) = self.turns.pop_if(|t| t.page > page + SAME) {
            start = t.time;
            undone = true;
        }
        if !undone && together {
            start = self.turns.pop().map_or(start, |t| t.time);
        }
        let shown = self.turns.last().map_or(0.0, |t| t.page);
        if page > shown + SAME {
            self.turns.push(Turn { time: start, page });
        }
        self.last = (!undone).then_some(time);
    }

    pub fn finish(self) -> Vec<Turn> {
        self.turns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(time: f32, page: f32) -> Turn {
        Turn { time, page }
    }

    fn track(turns: &[Turn]) -> Track {
        Track {
            file: FileRef::from(std::path::Path::new("/a.mp3")),
            turns: turns.to_vec(),
        }
    }

    #[test]
    fn follows_the_music() {
        let t = track(&[turn(10.0, 1.0), turn(30.0, 1.5), turn(40.0, 3.0)]);
        let pages = [0.0, 9.9, 10.0, 35.0, 99.0].map(|s| t.page_at(s));
        assert_eq!(pages, [0.0, 0.0, 1.0, 1.5, 3.0]);
        assert_eq!(t.turns_after(10.0)[0], turn(30.0, 1.5));
        assert_eq!(t.turns_after(40.0), []);
        // Page 3 is only ever seen to the right of page 2.
        let times = [0, 1, 2, 3, 4].map(|p| t.time_of(p));
        assert_eq!(times, [0.0, 10.0, 30.0, 40.0, 40.0]);
        assert_eq!(track(&[]).time_of(2), 0.0);
    }

    #[test]
    fn pages_have_times() {
        let mut t = track(&[turn(10.0, 1.0), turn(20.0, 1.5)]);
        assert_eq!(t.times_of(0), []);
        assert_eq!(t.times_of(1), [(1.0, Some(10.0)), (1.5, Some(20.0))]);
        assert_eq!(t.times_of(2), [(2.0, None)]);
        t.set_time(2.0, " 0:30.24 ").unwrap();
        t.set_time(1.0, "12").unwrap();
        t.set_time(1.5, "").unwrap();
        let turns = [turn(12.0, 1.0), turn(30.2, 2.0)];
        assert_eq!(t.turns, turns);
        for bad in ["40", "30.2", "soon", "inf"] {
            assert!(t.set_time(1.0, bad).is_err(), "{bad}");
        }
        assert_eq!(t.turns, turns, "mistakes change nothing");
    }

    #[test]
    fn records_turns() {
        let mut r = Recorder::default();
        r.turn(5.04, 1.0);
        // Two pages at once.
        r.turn(12.0, 2.0);
        r.turn(12.8, 3.0);
        // Too early: back, and again at the right time.
        r.turn(30.0, 4.0);
        r.turn(33.0, 3.0);
        r.turn(33.5, 4.0);
        // One page too many.
        r.turn(50.0, 5.0);
        r.turn(50.5, 6.0);
        r.turn(52.0, 5.0);
        assert_eq!(
            r.finish(),
            [
                turn(5.0, 1.0),
                turn(12.0, 3.0),
                turn(33.5, 4.0),
                turn(50.0, 5.0)
            ]
        );
    }

    #[test]
    fn turns_can_be_edited() {
        let turns = [turn(5.2, 1.0), turn(83.4, 2.5), turn(3725.0, 3.0)];
        let text = to_text(&turns);
        assert_eq!(text, "0:05.2   2\n1:23.4   3.5\n62:05.0   4\n");
        assert_eq!(from_text(&text, 4).unwrap(), turns);
        // Any order, and other ways to write a time.
        assert_eq!(
            from_text("\n1:02:05 4\n 83,4\t3.5 \n5.2 2", 4).unwrap(),
            turns
        );
        for bad in ["1:20", "x 2", "1:20 0", "-5 2", "1:-5 2", "nan 2"] {
            let e = from_text(&format!("0:01 1\n{bad}"), 4).unwrap_err();
            assert!(e.starts_with("Line 2"), "{bad}: {e}");
        }
        // Music doesn't go back.
        assert!(from_text("0:05 3\n0:09 2", 4).is_err());
        assert!(from_text("5 4.9", 4).is_ok() && from_text("5 5", 4).is_err());
    }
}
