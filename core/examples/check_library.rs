//! Renders every page of every song in a library and reports problems. Read-only.
//!
//!     cargo run --release --example check_library -- LIBRARY [PIXEL_HEIGHT] [SECONDS] [PDFIUM_LIB]
//!
//! Set SHARD=0/4, 1/4, ... to split the songs over several processes.

use std::sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Arc, Mutex};
use std::time::{Duration, Instant};
use virtmus_core::{engine::*, library::Library, model::{Page, Playlist, Song}, render::*};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().expect("usage: check_library LIBRARY [HEIGHT] [SECONDS] [PDFIUM_LIB]");
    let lib = Library::new([dir.into()]);
    let height: u32 = args.get(1).map_or(1080, |s| s.parse().expect("height"));
    let limit = Duration::from_secs(args.get(2).map_or(3600, |s| s.parse().expect("seconds")));
    let engine: Arc<dyn PdfEngine> = match args.get(3) {
        #[cfg(feature = "pdfium")]
        Some(path) => Arc::new(Pdfium::load(Some(path.as_ref())).unwrap()),
        _ => Arc::new(Hayro),
    };
    let renderer = Renderer::new(engine);

    let start = Instant::now();
    let mut index = Library::scan(dir.as_ref());
    println!("scan: {} songs, {} playlists in {:?}", index.songs.len(), index.playlists.len(), start.elapsed());
    for p in &index.playlists {
        match Playlist::load(p) {
            Ok(list) => {
                let missing = list.songs.iter().filter(|s| lib.resolve(s, p).is_none()).count();
                if missing > 0 { println!("playlist {:?}: {missing} of {} songs missing", list.display_name(), list.songs.len()); }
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

    let (next, skipped, annotated) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let times = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..12 {
            s.spawn(|| while let Some(path) = index.songs.get(next.fetch_add(1, Relaxed)) {
                if start.elapsed() > limit { skipped.fetch_add(1, Relaxed); continue; }
                let song = match Song::load(path) { Ok(s) => s, Err(e) => { println!("SONG ERROR {e}"); continue } };
                match Song::parse(&song.to_xml(), path) {
                    Ok(s) if same(&song, &s) => {}
                    Ok(_) => println!("SAVE ERROR {}: a saved copy would differ", path.display()),
                    Err(e) => println!("SAVE ERROR {e}"),
                }
                for (i, page) in renderer.prepare(&song, &lib).iter().enumerate() {
                    let t = Instant::now();
                    let width = (height as f32 * page.size().0 / page.size().1).round() as u32;
                    match renderer.render(page, Layer::Finished, width, height) {
                        Ok(_) => {
                            times.lock().unwrap().push((t.elapsed().as_millis(), format!("{} p{}", path.display(), i + 1)));
                            if page.annotation.is_some() { annotated.fetch_add(1, Relaxed); }
                        }
                        Err(e) => println!("PAGE ERROR {} p{}: {}", path.display(), i + 1, e.replace('\n', " ")),
                    }
                }
            });
        }
    });
    let mut t = times.into_inner().unwrap();
    t.sort();
    let q = |f: f64| t.get(((t.len() as f64 - 1.0) * f) as usize).map_or(0, |t| t.0);
    println!("{}: {} pages ({} annotated) in {:?}; ms p50 {} p90 {} p99 {} max {}; {} songs skipped (time limit)",
        renderer.engine_name(), t.len(), annotated.load(Relaxed), start.elapsed(), q(0.5), q(0.9), q(0.99), q(1.0), skipped.load(Relaxed));
    for (ms, page) in t.iter().rev().take(3) {
        println!("slow: {ms} ms {page}");
    }
}

fn same(a: &Song, b: &Song) -> bool {
    let page = |p: &Page| (p.name.clone(), p.source.clone(), p.page_num, p.rotation, p.annotation.clone());
    (&a.name, &a.tags, &a.notes) == (&b.name, &b.tags, &b.notes)
        && a.pages.iter().map(page).eq(b.pages.iter().map(page))
}
