use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use virtmus_core::{
    annot::{self, Annotation, Brush, Shape},
    engine::Hayro,
    library::Library,
    marks::{Change, Kind, Marks},
    model::{real_path, FileRef, Page, Playlist, Rotation, Song},
    notation::Parts,
    queue::{Job, JobId, Purpose, RenderQueue},
    render::{Layer, PageSource, Renderer},
    repair::Repair,
    track::{Track, Turn},
    workspace::{self, Item, Workspace},
};

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir()
            .join(format!("virtmus-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn renderer() -> Renderer {
    Renderer::new(Arc::new(Hayro))
}

/// 40x20 image: left half red, right half blue.
fn image(dir: &Path) -> PathBuf {
    let path = dir.join("page.png");
    image::RgbImage::from_fn(40, 20, |x, _| {
        image::Rgb(if x < 20 { [255, 0, 0] } else { [0, 0, 255] })
    })
    .save(&path)
    .unwrap();
    path
}

fn page(file: PathBuf, rotation: Rotation, svg: Option<&str>) -> PageSource {
    let annotation = svg.map(|s| Annotation {
        svg: s.into(),
        saved_size: None,
    });
    PageSource {
        file: Ok(file),
        page_num: 0,
        rotation,
        annotation,
        native: (40.0, 20.0),
        is_pdf: false,
    }
}

#[test]
fn parses_old_and_new_songs() {
    let old = r"<song><name>Old</name><pages><page>
        <sourceFile>a.jpg</sourceFile>
        <rotation>Clockwise_90</rotation></page></pages></song>";
    let s = Song::parse(old, Path::new("x.song.xml")).unwrap();
    assert_eq!(
        (
            s.display_name().as_str(),
            s.pages.len(),
            s.pages[0].rotation
        ),
        ("Old", 1, Rotation::R90)
    );

    let new = r#"<song version="4.20"><Pages><page>
        <sourceFile pageNum="7">b.pdf</sourceFile>
        <rotation>Clockwise_0</rotation>
        <annotationSVG>&lt;svg/&gt;</annotationSVG></page></Pages></song>"#;
    let s = Song::parse(new, Path::new("/m/Țuștă.song.xml")).unwrap();
    assert_eq!(
        (s.display_name().as_str(), s.pages[0].page_num),
        ("Țuștă", 7)
    );
    assert_eq!(
        s.pages[0].annotation.as_ref().map(|a| &*a.svg),
        Some("<svg/>")
    );
}

#[test]
fn rejects_the_wrong_kind_of_file() {
    assert!(Song::parse("<PlayList/>", Path::new("x")).is_err());
    assert!(Playlist::parse("<song/>", Path::new("x")).is_err());
    assert!(Song::parse("not xml", Path::new("x")).is_err());
}

#[test]
fn maps_foreign_paths_onto_the_library() {
    let tmp = TempDir::new("paths");
    let root = tmp.0.join("Sheet");
    std::fs::create_dir_all(root.join("PDFs")).unwrap();
    let file = root.join("PDFs/x.pdf");
    std::fs::write(&file, "").unwrap();
    let lib = Library::new([root.clone()]);
    let want = Some(lib.roots[0].join("PDFs/x.pdf"));
    let song = lib.roots[0].join("PDFs/x.song.xml");
    for raw in [
        "C:\\Data\\Music\\Sheet\\PDFs\\x.pdf",
        "/Users/me/Sheet/PDFs/x.pdf",
        "x.pdf",
    ] {
        assert_eq!(lib.search(raw, &song), want, "{raw}");
    }
    // An unknown folder: use the file next to the song.
    assert_eq!(lib.search("C:\\Other\\x.pdf", &song), want);
    assert_eq!(lib.search("C:\\Music\\Sheet\\PDFs\\gone.pdf", &song), None);
}

#[test]
fn rotates_clockwise() {
    let tmp = TempDir::new("rotate");
    let b = renderer()
        .render(
            &page(image(&tmp.0), Rotation::R90, None),
            Layer::Finished,
            20,
            40,
        )
        .unwrap();
    assert_eq!((b.width, b.height), (20, 40));
    // The left (red) half ends up on top.
    assert_eq!(&b.rgba[..4], [255, 0, 0, 255]);
    assert_eq!(&b.rgba[b.rgba.len() - 4..], [0, 0, 255, 255]);
}

#[test]
fn scales_annotations_with_the_image() {
    let tmp = TempDir::new("svg");
    // In image pixels: covers the top-left quarter.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg">
        <rect width="20" height="10" fill="#00ff00"/></svg>"##;
    let b = renderer()
        .render(
            &page(image(&tmp.0), Rotation::R0, Some(svg)),
            Layer::Finished,
            80,
            40,
        )
        .unwrap();
    let px = |x: usize, y: usize| &b.rgba[(y * 80 + x) * 4..][..4];
    assert_eq!(px(10, 10), [0, 255, 0, 255]);
    assert_eq!(px(10, 30), [255, 0, 0, 255]);
    assert_eq!(px(70, 10), [0, 0, 255, 255]);
}

#[test]
fn bad_files_are_errors_not_crashes() {
    let tmp = TempDir::new("bad");
    for name in ["bad.pdf", "bad.jpg"] {
        let path = tmp.0.join(name);
        std::fs::write(&path, "garbage").unwrap();
        assert!(
            renderer()
                .render(
                    &page(path, Rotation::R0, None),
                    Layer::Finished,
                    10,
                    10
                )
                .is_err(),
            "{name}"
        );
    }
}

#[test]
fn queue_renders_what_is_wanted() {
    let tmp = TempDir::new("queue");
    let source = Arc::new(page(image(&tmp.0), Rotation::R0, None));
    let (tx, rx) = mpsc::channel();
    let queue = RenderQueue::new(2, Arc::new(renderer()), move |id, r| {
        tx.send((id.page, r.is_ok())).unwrap();
    });
    let job = |page| Job {
        id: JobId {
            purpose: Purpose::Live,
            set: 1,
            layer: Layer::Finished,
            page,
            width: 40,
            height: 20,
        },
        source: source.clone(),
    };
    queue.set_wanted(Purpose::Live, (0..5).map(job).collect());
    let mut done: Vec<_> = (0..5)
        .map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap())
        .collect();
    done.sort_unstable();
    assert_eq!(done, (0..5).map(|p| (p, true)).collect::<Vec<_>>());
}

const BRUSH: Brush = Brush {
    rgb: [1, 2, 3],
    opacity: 0.7,
    size: 10.0,
};

#[test]
fn songs_survive_saving() {
    let mut song =
        Song::parse("<song><Pages/></song>", Path::new("/m/a.song.xml"))
            .unwrap();
    song.name = Some("Țuștă & <co>".into());
    song.notes = Some("one\r\ntwo".into());
    let mut p = Page::new(Path::new("/m/a & b.pdf"), 3);
    p.source.relative = Some("../\"a\" & <b>.pdf".into());
    p.rotation = Rotation::R270;
    p.annotation = Some(
        annot::add_shape(
            None,
            (100.0, 200.0),
            &Shape::Line(vec![(1.0, 2.0)]),
            &BRUSH,
        )
        .unwrap(),
    );
    song.pages.push(p);
    let back = Song::parse(&song.to_xml(), &song.path).unwrap();
    assert_eq!(
        (&back.name, &back.notes, &back.tags),
        (&song.name, &song.notes, &None)
    );
    let (a, b) = (&song.pages[0], &back.pages[0]);
    assert_eq!(
        (&a.source, a.page_num, a.rotation, &a.annotation),
        (&b.source, b.page_num, b.rotation, &b.annotation)
    );
}

#[test]
fn shapes_go_into_existing_drawings() {
    let line = Shape::Line(vec![(1.0, 2.0), (3.0, 4.0)]);
    // As written by Batik, by Inkscape with a prefix, and an empty one.
    for svg in [
        "<svg xmlns='http://www.w3.org/2000/svg' width='50' height='60'>\
         <!-- </svg> --><g><path d='M0 0'/></g></svg >",
        "<?xml version='1.0'?>\
         <s:svg xmlns:s='http://www.w3.org/2000/svg'><s:g/></s:svg>",
        "<svg xmlns='http://www.w3.org/2000/svg'/>",
    ] {
        let old = Annotation {
            svg: svg.into(),
            saved_size: None,
        };
        let new =
            annot::add_shape(Some(&old), (50.0, 60.0), &line, &BRUSH).unwrap();
        let doc = roxmltree::Document::parse(&new.svg).unwrap();
        let last = doc
            .root_element()
            .children()
            .rfind(roxmltree::Node::is_element)
            .unwrap();
        assert_eq!(last.tag_name().name(), "path");
        assert_eq!(
            last.tag_name().namespace(),
            Some("http://www.w3.org/2000/svg")
        );
        assert_eq!(
            annot::canvas(Some(&new), (5.0, 6.0), true),
            (50.0, 60.0),
            "{svg}"
        );
    }
}

#[test]
fn canvas_does_not_depend_on_the_last_save() {
    // Real case: drawn on a 1920x2484 canvas, then saved on a computer with a
    // smaller screen.
    let a = Annotation {
        svg: "<svg xmlns='http://www.w3.org/2000/svg' width='1920' \
              height='2484'/>"
            .into(),
        saved_size: Some((1484.0, 1920.0)),
    };
    assert_eq!(
        annot::canvas(Some(&a), (612.0, 792.0), true),
        (1920.0, 2484.0)
    );
    assert_eq!(
        annot::canvas(Some(&a), (2130.0, 3167.0), false),
        (2130.0, 3167.0)
    );
    assert_eq!(annot::canvas(None, (612.0, 792.0), true), (1920.0, 2485.0));
}

#[test]
fn external_editor_round_trip() {
    let canvas = (100.0, 200.0);
    let old = annot::add_shape(
        None,
        canvas,
        &Shape::Rect {
            from: (9.0, 9.0),
            to: (1.0, 1.0),
        },
        &BRUSH,
    )
    .unwrap();
    let sent =
        annot::with_background(Some(&old), canvas, "/tmp/a & b.png").unwrap();
    assert!(
        sent.find("VirtMusBackground").unwrap() < sent.find("<rect").unwrap()
    );
    let back = annot::from_editor(&sent, canvas).unwrap().unwrap();
    assert!(
        !back.svg.contains("VirtMusBackground") && back.svg.contains("<rect")
    );
    let nothing = annot::with_background(None, canvas, "/tmp/a.png").unwrap();
    assert_eq!(annot::from_editor(&nothing, canvas).unwrap(), None);
    assert!(annot::from_editor("not svg", canvas).is_err());
}

#[test]
fn page_ranges() {
    assert_eq!(
        workspace::parse_range("1-3, 5,9-20", 10),
        [1, 2, 3, 5, 9, 10]
    );
    assert_eq!(workspace::parse_range("0-2", 10), [1, 2]);
    assert_eq!(workspace::parse_range("x,-,", 10), [] as [usize; 0]);
}

/// Two songs and a playlist that also names a file that is gone.
fn workspace(tmp: &TempDir) -> Workspace {
    let dir = &tmp.0;
    image(dir);
    for (name, title) in [("a", "beta"), ("b", "Alpha")] {
        let xml = format!(
            "<song><Name>{title}</Name><Tags>x, \
             {name}</Tags><Pages><page>\
             <sourceFile>C:\\old\\page.png</sourceFile></page></Pages></song>"
        );
        std::fs::write(dir.join(format!("{name}.song.xml")), xml).unwrap();
    }
    let list = "<PlayList><Tags>x</Tags><SongFiles>\
                <file>a.song.xml</file><file>/gone/z.song.xml</file>\
                <file>b.song.xml</file></SongFiles></PlayList>";
    std::fs::write(dir.join("p.playlist.xml"), list).unwrap();
    Workspace::load(dir, dir)
}

fn titles(ws: &Workspace, list: usize) -> Vec<String> {
    ws.lists[list]
        .song_ids()
        .map(|s| ws.song(s).display_name())
        .collect()
}

#[test]
fn loads_a_workspace() {
    let tmp = TempDir::new("ws");
    let ws = workspace(&tmp);
    assert_eq!(titles(&ws, 1), ["Alpha", "beta"]);
    assert_eq!(titles(&ws, 2), ["beta", "Alpha"]);
    assert_eq!(ws.lists[2].name(), "p");
    assert!(ws.lists[2].is_missing_songs() && !ws.is_dirty());
    let tags = ws.tags();
    assert_eq!(tags.keys().collect::<Vec<_>>(), ["a", "b", "x"]);
    assert_eq!((tags["x"].lists.len(), tags["x"].songs.len()), (1, 2));
}

#[test]
fn edits_are_shared_and_saved() {
    let tmp = TempDir::new("edit");
    let mut ws = workspace(&tmp);
    let list = ws.lists[2].id;
    let Item::Song(song) = ws.lists[2].items[0].item else {
        panic!()
    };
    ws.edit_song(song, |s| s.name = Some("Zeta".into()));
    assert_eq!(ws.reorder(list, 0, 3), 2);
    assert_eq!(
        ws.reorder(list, 0, 1),
        0,
        "dropping an item on itself changes nothing"
    );
    assert_eq!(ws.save_all(), (2, vec![]));
    assert!(!ws.is_dirty());
    let again = Workspace::load(&tmp.0, &tmp.0);
    assert_eq!(titles(&again, 2), ["Alpha", "Zeta"]);
    assert!(
        again.lists[2].is_missing_songs(),
        "the missing song is still listed"
    );
    assert!(again.song(0).pages[0].source.path.ends_with("page.png"));
    assert!(Path::new(&again.lists[2].file.songs[2].path).is_file());
    assert!(!std::fs::read_dir(&tmp.0).unwrap().flatten().any(|f| f
        .path()
        .extension()
        .unwrap()
        == "tmp"));
}

#[test]
fn save_as_keeps_the_original() {
    let tmp = TempDir::new("saveas");
    let mut ws = workspace(&tmp);
    let Item::Song(song) = ws.lists[2].items[0].item else {
        panic!()
    };
    let original = ws.song(song).path.clone();
    let before = std::fs::read(&original).unwrap();
    ws.edit_song(song, |s| s.name = Some("Copy".into()));
    std::fs::create_dir(tmp.0.join("sub")).unwrap();
    ws.save_song_as(song, &tmp.0.join("sub/c.song.xml"))
        .unwrap();
    assert_eq!(std::fs::read(&original).unwrap(), before);
    assert_eq!(titles(&ws, 1), ["Alpha", "beta", "Copy"]);
    assert_eq!(titles(&ws, 2), ["Copy", "Alpha"]);
    let page = &ws.song(song).pages[0].source.path;
    assert!(Path::new(page).is_file(), "{page}");
}

#[test]
fn failed_saves_keep_the_changes() {
    let tmp = TempDir::new("fail");
    let mut ws = workspace(&tmp);
    let Item::Song(song) = ws.lists[2].items[0].item else {
        panic!()
    };
    ws.edit_song(song, |s| s.path = tmp.0.join("no/such/dir.song.xml"));
    let (saved, errors) = ws.save_all();
    assert_eq!((saved, errors.len()), (0, 1));
    assert!(ws.is_dirty());
}

#[test]
fn revert_and_delete() {
    let tmp = TempDir::new("revert");
    let mut ws = workspace(&tmp);
    let list = ws.lists[2].id;
    ws.remove(list, 0);
    assert!(ws.lists[2].dirty);
    ws.revert_list(list).unwrap();
    assert_eq!(
        (ws.lists[2].id, ws.lists[2].items.len(), ws.lists[2].dirty),
        (list, 3, false)
    );
    ws.delete_list(list).unwrap();
    assert!(
        !tmp.0.join("p.playlist.xml").exists()
            && tmp.0.join("a.song.xml").exists()
    );
    ws.delete_list(ws.lists[1].id).unwrap();
    assert_eq!(ws.lists.len(), 2, "All Songs can't be deleted");
}

fn near(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)]
        .iter()
        .all(|(a, b)| (a - b).abs() < 0.6)
}

#[test]
fn marks_can_be_picked_and_changed() {
    let canvas = (200.0, 200.0);
    let rect = Shape::Rect {
        from: (10.0, 10.0),
        to: (50.0, 30.0),
    };
    let a = annot::add_shape(None, canvas, &rect, &BRUSH).unwrap();
    let a = annot::add_shape(
        Some(&a),
        canvas,
        &Shape::Line(vec![(0.0, 100.0), (100.0, 200.0)]),
        &BRUSH,
    )
    .unwrap();
    let text = Shape::Text {
        at: (120.0, 20.0),
        text: Parts::parse("a < b"),
    };
    let a = annot::add_shape(
        Some(&a),
        canvas,
        &text,
        &Brush {
            size: 20.0,
            ..BRUSH
        },
    )
    .unwrap();
    let m = Marks::new(&a).unwrap();
    assert_eq!(m.len(), 3);
    assert_eq!(
        (
            m.at((30.0, 20.0), 3.0),
            m.at((52.0, 20.0), 3.0),
            m.at((60.0, 20.0), 3.0)
        ),
        (Some(0), Some(0), None)
    );
    // Inside the box around the line, but not on it.
    assert_eq!(
        (m.at((50.0, 150.0), 3.0), m.at((80.0, 120.0), 3.0)),
        (Some(1), None)
    );
    assert_eq!(
        (m.at((130.0, 30.0), 1.0), m.text(2)),
        (Some(2), Some(Parts::parse("a < b")))
    );
    let look = m.look(1);
    assert_eq!(
        (look.kind, look.rgb, look.size, look.opacity),
        (Kind::Stroke, [1, 2, 3], 10.0, 0.7)
    );
    assert_eq!(
        (m.look(0).kind, m.look(2).kind, m.look(2).size),
        (Kind::Rect, Kind::Text, 20.0)
    );

    let change =
        |a: &Annotation, i, c| Marks::new(a).unwrap().changed(i, &c).unwrap();
    let b = change(
        &change(&a, 0, Change::Move(5.0, 7.0)),
        0,
        Change::Move(5.0, 3.0),
    );
    assert!(near(
        Marks::new(&b).unwrap().area(0),
        (20.0, 20.0, 40.0, 20.0)
    ));
    assert_eq!(b.svg.matches("matrix").count(), 1);
    let b = change(&b, 0, Change::Stretch(2.0, 0.5));
    assert!(near(
        Marks::new(&b).unwrap().area(0),
        (20.0, 20.0, 80.0, 10.0)
    ));
    let mut b = a.clone();
    for i in 0..3 {
        for c in [
            Change::Color([9, 8, 7]),
            Change::Opacity(0.25),
            Change::Size(6.0),
        ] {
            b = change(&b, i, c);
        }
        let look = Marks::new(&b).unwrap().look(i);
        assert_eq!((look.rgb, look.size), ([9, 8, 7], 6.0), "{i}");
        assert!((look.opacity - 0.25).abs() < 0.01);
    }
    let b = change(&a, 2, Change::Text(Parts::parse("p & q")));
    assert_eq!(Marks::new(&b).unwrap().text(2), Some(Parts::parse("p & q")));

    let b = m.without(1).unwrap();
    assert!(!b.svg.contains("<path") && b.svg.contains("<rect"));
    let b = Marks::new(&b).unwrap().without(0).unwrap();
    assert_eq!(Marks::new(&b).unwrap().without(0), None);
}

#[test]
fn marks_from_other_programs() {
    // Groups that move, scale, turn and colour what's in them; definitions; a
    // prefix.
    let svg = r##"<?xml version="1.0"?>
        <s:svg xmlns:s="http://www.w3.org/2000/svg" width="200" height="200">
        <s:defs><s:rect id="r" width="9" height="9"/></s:defs>
        <s:g transform="translate(20 0) scale(2)"
          style="stroke:rgb(1,2,3); stroke-width:4">
          <s:path transform="rotate(90)" style="fill:none; opacity:0.5"
            d="M10 -10 L30 -10"/></s:g>
        <s:circle cx="100" cy="100" r="10" fill="#ff0000" opacity="0.5"/>
        </s:svg>"##;
    let a = Annotation {
        svg: svg.into(),
        saved_size: None,
    };
    let m = Marks::new(&a).unwrap();
    assert_eq!(m.len(), 2);
    // The path goes from 40,20 to 40,60 on the page, 8 wide.
    assert!(near(m.area(0), (36.0, 20.0, 8.0, 40.0)), "{:?}", m.area(0));
    assert_eq!(
        (m.at((42.0, 40.0), 1.0), m.look(0).size, m.look(0).rgb),
        (Some(0), 8.0, [1, 2, 3])
    );
    let b = m.changed(0, &Change::Move(10.0, 5.0)).unwrap();
    let b = Marks::new(&b).unwrap();
    assert!(near(b.area(0), (46.0, 25.0, 8.0, 40.0)), "{:?}", b.area(0));
    let b =
        Marks::new(&b.changed(0, &Change::Color([4, 5, 6])).unwrap()).unwrap();
    assert_eq!(b.look(0).rgb, [4, 5, 6]);
    let c =
        Marks::new(&m.changed(1, &Change::Color([4, 5, 6])).unwrap()).unwrap();
    assert_eq!((c.look(1).rgb, c.look(1).size), ([4, 5, 6], 20.0));
}

#[test]
fn chords_are_marks_too() {
    let brush = Brush {
        size: 20.0,
        ..BRUSH
    };
    let chord = |typed| {
        let text = Shape::Text {
            at: (50.0, 50.0),
            text: Parts::parse(typed),
        };
        annot::add_shape(None, (200.0, 200.0), &text, &brush).unwrap()
    };
    let typed = |a: &Annotation| {
        Marks::new(a).unwrap().text(0).map(|text| text.typed())
    };
    for text in ["C^maj7", "F♯m^7♭5", "G^sus4^/D", "C^7 F^7", "V_7", "^a<b"]
    {
        let a = chord(text);
        let marks = Marks::new(&a).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(typed(&a).as_deref(), Some(text));
        // Also if there's nothing on the line.
        assert_eq!(marks.look(0).size, 20.0, "{text}");
        let b = marks.changed(0, &Change::Size(30.0)).unwrap();
        assert_eq!(Marks::new(&b).unwrap().look(0).size.round(), 30.0);
        assert_eq!(typed(&b).as_deref(), Some(text));
        let new = Change::Text(Parts::parse("D^9"));
        let b = marks.changed(0, &new).unwrap();
        assert_eq!(typed(&b).as_deref(), Some("D^9"));
    }
    let area = |typed| Marks::new(&chord(typed)).unwrap().area(0);
    let (line, raised, lowered) = (area("C7"), area("C^7"), area("C_7"));
    assert!(raised.1 < line.1 && raised.2 < line.2, "{raised:?}");
    assert!(lowered.1 + lowered.3 > line.1 + line.3, "{lowered:?}");

    // From other programs. Typing it again must not lose anything.
    let read = |inside: &str| {
        let svg = format!(
            "<s:svg xmlns:s=\"http://www.w3.org/2000/svg\" width=\"99\" \
             height=\"99\"><s:text y=\"50\">{inside}</s:text></s:svg>"
        );
        let a = Annotation {
            svg: svg.into(),
            saved_size: None,
        };
        (typed(&a), a)
    };
    let (text, a) = read(
        "\n C<s:tspan id=\"t\" style=\"font-size:65%;baseline-shift:super\">\
         7</s:tspan> ",
    );
    assert_eq!(text.as_deref(), Some("C^7"));
    let new = Change::Text(Parts::parse("D_2"));
    let b = Marks::new(&a).unwrap().changed(0, &new).unwrap();
    assert_eq!(typed(&b).as_deref(), Some("D_2"));
    assert!(b.svg.contains("</s:tspan></s:text>"));
    assert_eq!(read("C<s:tspan fill=\"red\">7</s:tspan>").0, None);
    assert_eq!(read("a^b").0.as_deref(), Some(r"a\^b"));
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A library in `Sheet`, with a picture apart from its song.
fn old_library(tmp: &TempDir, svg: &str) -> PathBuf {
    let root = real_path(&tmp.0).unwrap().join("Sheet");
    std::fs::create_dir_all(root.join("Scans 1 & 2")).unwrap();
    image(&root.join("Scans 1 & 2"));
    let svg = svg.replace('<', "&lt;");
    write(
        &root.join("Songs/a.song.xml"),
        &format!(
            "<song><Pages><page><sourceFile>C:\\Music\\Sheet\\Scans 1 &amp; \
             2\\page.png</sourceFile><annotationSVG width=\"9\" \
             height=\"9\">{svg}</annotationSVG></page></Pages></song>"
        ),
    );
    write(
        &root.join("p.playlist.xml"),
        "<PlayList><SongFiles><file>/old/Sheet/Songs/a.song.xml</file>\
         <file>/old/gone.song.xml</file></SongFiles></PlayList>",
    );
    root
}

#[test]
fn relative_paths_survive_moving_the_library() {
    let tmp = TempDir::new("relative");
    let root = old_library(&tmp, "<svg/>");
    let mut ws = Workspace::load(&root, &root);
    let (list, Item::Song(song)) =
        (ws.lists[2].id, ws.lists[2].items[0].item.clone())
    else {
        panic!()
    };
    ws.edit_song(song, |_| {});
    ws.edit_list(list, |_| {});
    assert_eq!(ws.save_all(), (2, vec![]));
    let song_file = root.join("Songs/a.song.xml");
    let saved = Song::load(&song_file).unwrap().pages[0].source.clone();
    let picture = root.join("Scans 1 & 2").join("page.png");
    assert_eq!(
        saved,
        FileRef {
            relative: Some("../Scans 1 & 2/page.png".into()),
            ..FileRef::from(&*picture)
        }
    );
    let text = |p: &Path| std::fs::read_to_string(p).unwrap();
    assert!(text(&root.join("p.playlist.xml"))
        .contains("<file relative=\"Songs/a.song.xml\">"));

    // A copy uses its own files although the full paths still lead to the
    // original.
    let copy = real_path(&tmp.0).unwrap().join("Copy");
    for f in ["Songs/a.song.xml", "p.playlist.xml", "Scans 1 & 2/page.png"] {
        std::fs::create_dir_all(copy.join(f).parent().unwrap()).unwrap();
        std::fs::copy(root.join(f), copy.join(f)).unwrap();
    }
    let mut ws = Workspace::load(&copy, &copy);
    let (list, Item::Song(song)) =
        (ws.lists[2].id, ws.lists[2].items[0].item.clone())
    else {
        panic!()
    };
    assert_eq!(ws.song(song).path, copy.join("Songs/a.song.xml"));
    assert_eq!(
        ws.library.resolve(&saved, &ws.song(song).path),
        Some(copy.join("Scans 1 & 2/page.png"))
    );
    // Nor does saving there touch paths that work.
    let before = [
        text(&copy.join("Songs/a.song.xml")),
        text(&copy.join("p.playlist.xml")),
    ];
    ws.edit_song(song, |_| {});
    ws.edit_list(list, |_| {});
    ws.save_all();
    assert_eq!(
        [
            text(&copy.join("Songs/a.song.xml")),
            text(&copy.join("p.playlist.xml"))
        ],
        before
    );

    // Saved elsewhere, the way to the picture is another one.
    ws.save_song_as(song, &copy.join("b.song.xml")).unwrap();
    assert_eq!(
        ws.song(song).pages[0].source.relative.as_deref(),
        Some("Scans 1 & 2/page.png")
    );
}

#[test]
fn repairs_a_library() {
    let tmp = TempDir::new("repair");
    // The size is wrong: pictures are measured in pixels, and this one has 40
    // x 20.
    let root = old_library(
        &tmp,
        "<svg xmlns='http://www.w3.org/2000/svg' width='800' \
         height='600'><rect width='20' height='10'/></svg>",
    );
    let (song, list) =
        (root.join("Songs/a.song.xml"), root.join("p.playlist.xml"));
    let old = [std::fs::read(&song).unwrap(), std::fs::read(&list).unwrap()];
    let r = Arc::new(renderer());
    let repair = Repair::scan(&root, &root, &r, |_| {});
    assert!(repair.unsure.is_empty() && repair.has_changes());
    let details = repair.details().join("\n");
    assert!(
        details.contains("NOT FOUND\n    p.playlist.xml: /old/gone.song.xml")
            && details.contains("Page 1: the drawing is 40 x 20"),
        "{details}"
    );
    assert_eq!(
        [std::fs::read(&song).unwrap(), std::fs::read(&list).unwrap()],
        old,
        "scanning changes nothing"
    );

    let backup = tmp.0.join("backup");
    let done = repair.apply(&backup, |_| {}).unwrap();
    assert_eq!((done.files, done.problems.len()), (2, 0));
    assert_eq!(
        [
            std::fs::read(backup.join("Sheet/Songs/a.song.xml")).unwrap(),
            std::fs::read(backup.join("Sheet/p.playlist.xml")).unwrap()
        ],
        old
    );
    let page = Song::load(&song).unwrap().pages.remove(0);
    assert!(
        Path::new(&page.source.path).is_file()
            && page.source.relative.is_some()
    );
    let drawing = page.annotation.unwrap();
    assert_eq!(drawing.saved_size, Some((40.0, 20.0)));
    assert!(
        drawing.svg.contains(" width=\"40\" height=\"20\"")
            && !drawing.svg.contains("800"),
        "{}",
        drawing.svg
    );
    assert_eq!(
        Playlist::load(&list).unwrap().songs[1].path,
        "/old/gone.song.xml",
        "missing songs stay listed"
    );

    assert!(
        !Repair::scan(&root, &root, &r, |_| {}).has_changes(),
        "once is enough"
    );
    assert!(
        repair.apply(&backup, |_| {}).is_err(),
        "never writes over a backup"
    );
    let late = repair.apply(&tmp.0.join("backup2"), |_| {}).unwrap();
    assert_eq!(
        (late.files, late.problems.len()),
        (0, 2),
        "files changed meanwhile are left alone"
    );
}

#[test]
fn repair_asks_which_of_several_files() {
    let tmp = TempDir::new("unsure");
    let root = old_library(&tmp, "<svg/>");
    for dir in ["x", "y"] {
        std::fs::create_dir(root.join(dir)).unwrap();
        image(&root.join(dir));
    }
    write(
        &root.join("Songs/a.song.xml"),
        "<song><Pages><page>\
         <sourceFile>/z/elsewhere/page.png</sourceFile></page></Pages></song>",
    );
    let r = Arc::new(renderer());
    let mut repair = Repair::scan(&root, &root, &r, |_| {});
    assert_eq!(
        (repair.unsure.len(), repair.unsure[0].candidates.len()),
        (1, 3)
    );
    let y = repair.unsure[0]
        .candidates
        .iter()
        .position(|c| c.starts_with(root.join("y")));
    repair.choose(y);
    repair.apply(&tmp.0.join("backup"), |_| {}).unwrap();
    let page = Song::load(&root.join("Songs/a.song.xml"))
        .unwrap()
        .pages
        .remove(0);
    assert_eq!(page.source.relative.as_deref(), Some("../y/page.png"));
}

#[test]
fn songs_keep_their_recording() {
    let tmp = TempDir::new("track");
    let root = old_library(&tmp, "<svg/>");
    write(&root.join("Audio/a & b.mp3"), "not music, but a file");
    let mut ws = Workspace::load(&root, &root);
    let Item::Song(song) = ws.lists[2].items[0].item.clone() else {
        panic!()
    };
    assert!(ws.song(song).track.is_none());
    let turns = vec![
        Turn {
            time: 12.3,
            page: 1.0,
        },
        Turn {
            time: 75.0,
            page: 2.4,
        },
    ];
    ws.edit_song(song, |s| {
        s.track = Some(Track {
            file: root.join("Audio/a & b.mp3").as_path().into(),
            turns: turns.clone(),
        });
    });
    ws.save_song(song).unwrap();
    let file = root.join("Songs/a.song.xml");
    let saved = Song::load(&file).unwrap();
    let track = saved.track.unwrap();
    assert_eq!(saved.pages.len(), 1);
    assert_eq!(track.file.relative.as_deref(), Some("../Audio/a & b.mp3"));
    assert_eq!(track.turns.len(), 2);
    for (a, b) in track.turns.iter().zip(&turns) {
        assert!(a.time == b.time && (a.page - b.page).abs() < 1e-3);
    }

    // Elsewhere, the way to it is another one.
    ws.save_song_as(song, &root.join("b.song.xml")).unwrap();
    let relative = |file: &str| {
        let song = Song::load(&root.join(file)).unwrap();
        song.track.unwrap().file.relative
    };
    assert_eq!(relative("b.song.xml").unwrap(), "Audio/a & b.mp3");

    // The repair finds it like it finds pages.
    std::fs::rename(root.join("Audio"), root.join("Music")).unwrap();
    let repair = Repair::scan(&root, &root, &Arc::new(renderer()), |_| {});
    repair.apply(&tmp.0.join("backup"), |_| {}).unwrap();
    assert_eq!(relative("b.song.xml").unwrap(), "Music/a & b.mp3");
    assert_eq!(relative("Songs/a.song.xml").unwrap(), "../Music/a & b.mp3");
}
