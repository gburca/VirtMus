//! Renders every page of every song in a library and reports problems.
//! Read-only.
//!
//!     cargo run --release --example check_library -- \
//!         LIBRARY [PIXEL_HEIGHT] [SECONDS] [PDFIUM_LIB]
//!
//! Set SHARD=0/4, 1/4, ... to split the songs over several processes.

use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use virtmus_core::{
    engine::{Hayro, PdfEngine, Pdfium},
    library::Library,
    marks::{Change, Marks},
    model::{Page, Playlist, Song},
    render::{Layer, Renderer},
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().expect(
        "usage: check_library LIBRARY [HEIGHT] [SECONDS] [PDFIUM_LIB]",
    );
    let lib = Library::new([dir.into()]);
    let height: u32 = args.get(1).map_or(1080, |s| s.parse().expect("height"));
    let limit = Duration::from_secs(
        args.get(2).map_or(3600, |s| s.parse().expect("seconds")),
    );
    let engine: Arc<dyn PdfEngine> = match args.get(3) {
        #[cfg(feature = "pdfium")]
        Some(path) => Arc::new(Pdfium::load(Some(path.as_ref())).unwrap()),
        _ => Arc::new(Hayro),
    };
    let renderer = Renderer::new(engine);

    let start = Instant::now();
    let mut index = Library::scan(dir.as_ref());
    println!(
        "scan: {} songs, {} playlists in {:?}",
        index.songs.len(),
        index.playlists.len(),
        start.elapsed()
    );
    for p in &index.playlists {
        match Playlist::load(p) {
            Ok(list) => {
                let missing = list
                    .songs
                    .iter()
                    .filter(|s| lib.resolve(s, p).is_none())
                    .count();
                if missing > 0 {
                    println!(
                        "playlist {:?}: {missing} of {} songs missing",
                        list.display_name(),
                        list.songs.len()
                    );
                }
            }
            Err(e) => println!("PLAYLIST ERROR {e}"),
        }
    }

    if let Some((i, n)) = std::env::var("SHARD").ok().and_then(|s| {
        let (i, n) = s.split_once('/')?;
        Some((i.parse::<usize>().ok()?, n.parse::<usize>().ok()?))
    }) {
        index.songs = index.songs.into_iter().skip(i).step_by(n).collect();
    }

    let [next, skipped, annotated, marks] = [const { AtomicUsize::new(0) }; 4];
    let times = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..12 {
            s.spawn(|| {
                while let Some(path) =
                    index.songs.get(next.fetch_add(1, Relaxed))
                {
                    if start.elapsed() > limit {
                        skipped.fetch_add(1, Relaxed);
                        continue;
                    }
                    let song = match Song::load(path) {
                        Ok(s) => s,
                        Err(e) => {
                            println!("SONG ERROR {e}");
                            continue;
                        }
                    };
                    match Song::parse(&song.to_xml(), path) {
                        Ok(s) if same(&song, &s) => {}
                        Ok(_) => println!(
                            "SAVE ERROR {}: a saved copy would differ",
                            path.display()
                        ),
                        Err(e) => println!("SAVE ERROR {e}"),
                    }
                    for (i, a) in
                        song.pages.iter().enumerate().filter_map(|(i, p)| {
                            Some((i, p.annotation.as_ref()?))
                        })
                    {
                        match check_marks(a) {
                            Ok(n) => {
                                marks.fetch_add(n, Relaxed);
                            }
                            Err(e) => println!(
                                "MARK ERROR {} p{}: {e}",
                                path.display(),
                                i + 1
                            ),
                        }
                    }
                    for (i, page) in
                        renderer.prepare(&song, &lib).iter().enumerate()
                    {
                        let t = Instant::now();
                        let width =
                            (height as f32 * page.size().0 / page.size().1)
                                .round() as u32;
                        match renderer.render(
                            page,
                            Layer::Finished,
                            width,
                            height,
                        ) {
                            Ok(_) => {
                                times.lock().unwrap().push((
                                    t.elapsed().as_millis(),
                                    format!("{} p{}", path.display(), i + 1),
                                ));
                                if page.annotation.is_some() {
                                    annotated.fetch_add(1, Relaxed);
                                }
                            }
                            Err(e) => println!(
                                "PAGE ERROR {} p{}: {}",
                                path.display(),
                                i + 1,
                                e.replace('\n', " ")
                            ),
                        }
                    }
                }
            });
        }
    });
    let mut t = times.into_inner().unwrap();
    t.sort();
    let q = |f: f64| {
        t.get(((t.len() as f64 - 1.0) * f) as usize)
            .map_or(0, |t| t.0)
    };
    println!(
        "{}: {} pages ({} annotated, {} marks) in {:?}; ms p50 {} p90 {} p99 \
         {} max {}; {} songs skipped (time limit)",
        renderer.engine_name(),
        t.len(),
        annotated.load(Relaxed),
        marks.load(Relaxed),
        start.elapsed(),
        q(0.5),
        q(0.9),
        q(0.99),
        q(1.0),
        skipped.load(Relaxed)
    );
    for (ms, page) in t.iter().rev().take(3) {
        println!("slow: {ms} ms {page}");
    }
}

/// Every mark must move by what it's told to, and take a colour. Returns how
/// many there are.
fn check_marks(
    a: &virtmus_core::annot::Annotation,
) -> virtmus_core::Result<usize> {
    let marks = Marks::new(a)?;
    for i in 0..marks.len() {
        let moved =
            Marks::new(&marks.changed(i, &Change::Move(30.0, -20.0))?)?;
        let (old, new) = (marks.area(i), moved.area(i));
        let off = (new.0 - old.0 - 30.0)
            .abs()
            .max((new.1 - old.1 + 20.0).abs())
            .max((new.2 - old.2).abs());
        if moved.len() != marks.len() || off > 1.0 {
            return Err(format!("mark {i} went from {old:?} to {new:?}"));
        }
        let colored =
            Marks::new(&marks.changed(i, &Change::Color([1, 2, 3]))?)?;
        if colored.look(i).rgb != [1, 2, 3] {
            return Err(format!("mark {i} didn't take a colour"));
        }
        if marks.without(i).is_some_and(|a| {
            Marks::new(&a).map(|m| m.len()) != Ok(marks.len() - 1)
        }) {
            return Err(format!("mark {i} can't be removed"));
        }
    }
    Ok(marks.len())
}

fn same(a: &Song, b: &Song) -> bool {
    let page = |p: &Page| {
        (
            p.name.clone(),
            p.source.clone(),
            p.page_num,
            p.rotation,
            p.annotation.clone(),
        )
    };
    (&a.name, &a.tags, &a.notes) == (&b.name, &b.tags, &b.notes)
        && a.pages.iter().map(page).eq(b.pages.iter().map(page))
}
