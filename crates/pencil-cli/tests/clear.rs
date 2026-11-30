//! What's around a figure's panels is clear in a frame and a poster, for the page behind them, and
//! the paper in a card and a video, which have none.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Two panels 100 px square, 20 apart, under bands 30 high, framed, each with a disk shaded by its
/// distance, so that a WebP of it is smaller than the PNG and a build writes both.
const DOC: &str = "let P = (0.5, 0.5)
panel left \"Left\" { viewport { x: 0..1, y: 0..1 }\n curve c = circle(P, (0.9, 0.5)) }
panel right \"Right\" { viewport { x: 0..1, y: 0..1 }\n curve d = circle(P, (0.8, 0.5)) }";
const SHEET: &str = "style paper { fill: rgb(242, 240, 235) }
style panels { columns: 2; gap: 20px; title: 30px }
style panel { width: 100px; height: 100px; stroke: rgb(214, 212, 207); border: 1px; radius: 6px }
style c::inside, d::inside { fill: hue(cos(40·self.dist)) }";

const PAPER: [u8; 3] = [242, 240, 235];

fn files(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("clear")
        .join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let (doc, sheet) = (dir.join("panels.pen"), dir.join("panels.style"));
    std::fs::write(&doc, DOC).unwrap();
    std::fs::write(&sheet, SHEET).unwrap();
    (doc, sheet, dir)
}

fn pencil(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pencil"))
        .args(args)
        .output()
        .unwrap()
}

/// Whether a command that needs a GPU found none, which can't say either way.
fn no_gpu(output: &Output) -> bool {
    let said = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() && said.contains("no GPU") {
        eprintln!("skipped, with no GPU: {said}");
        return true;
    }
    assert!(output.status.success(), "{said}");
    false
}

/// A PNG's pixels, straight, as a file holds them, and its width.
fn png(path: &Path) -> (Vec<u8>, u32) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    (pixels, info.width)
}

fn at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

/// Where the gap, a title's band, a corner and a panel's inside are, at the design size.
fn clear_around_and_filled_inside(pixels: &[u8], width: u32, scale: u32) {
    let at = |x: u32, y: u32| at(pixels, width, x * scale, y * scale);
    assert_eq!(at(110, 80)[3], 0, "the gap");
    assert_eq!(
        at(90, 5)[3],
        0,
        "the band above the left panel, past its title"
    );
    assert_eq!(at(0, 30)[3], 0, "the left panel's corner");
    assert_eq!(at(10, 60), [242, 240, 235, 255], "the left panel's paper");
    assert_eq!(at(50, 30)[3], 255, "the frame");
}

#[test]
fn a_frame_from_the_oracle_is_clear_around_its_panels() {
    let (doc, sheet, dir) = files("render");
    let out = dir.join("frame.png");
    let output = pencil(&[
        "render",
        doc.to_str().unwrap(),
        "--style",
        sheet.to_str().unwrap(),
        "--size",
        "220",
        "--cpu",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (pixels, width) = png(&out);
    assert_eq!(width, 220);
    clear_around_and_filled_inside(&pixels, width, 1);
}

#[test]
fn a_poster_is_clear_around_its_panels_and_a_card_is_opaque() {
    let (doc, sheet, dir) = files("build");
    let output = pencil(&[
        "build",
        doc.to_str().unwrap(),
        "--style",
        sheet.to_str().unwrap(),
        "--card",
        "--out",
        dir.to_str().unwrap(),
    ]);
    if no_gpu(&output) {
        return;
    }
    for (name, scale) in [("panels.png", 1), ("panels-2x.png", 2)] {
        let (pixels, width) = png(&dir.join(name));
        assert_eq!(width, 220 * scale);
        clear_around_and_filled_inside(&pixels, width, scale);
    }
    // The WebP keeps its alpha too.
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("panels.json")).unwrap()).unwrap();
    let webp = manifest["poster"]["images"][0]["webp"]
        .as_str()
        .expect("a WebP poster, smaller than the PNG");
    let bytes = std::fs::read(dir.join(webp)).unwrap();
    let image = webp::Decoder::new(&bytes).decode().unwrap();
    assert!(image.is_alpha());
    let at = |x: u32, y: u32| at(&image, image.width(), x, y);
    assert_eq!(at(110, 80)[3], 0, "the gap");
    assert_eq!(at(0, 30)[3], 0, "a corner");
    assert_eq!(at(10, 60)[3], 255, "a panel");

    // A card has no page behind it: the paper is everywhere the figure isn't.
    let (card, width) = png(&dir.join("panels.card.png"));
    assert_eq!(width, 1200);
    assert!(card.chunks(4).all(|p| p[3] == 255), "every pixel is opaque");
    // The gap is down the card's middle.
    let gap = at_card(&card, 600, 315);
    assert_eq!(gap, [PAPER[0], PAPER[1], PAPER[2], 255]);
}

fn at_card(card: &[u8], x: u32, y: u32) -> [u8; 4] {
    at(card, 1200, x, y)
}

/// A card lays a toned figure on its paper as its panels show it: the margin, a round corner and the
/// panel's own ground are one color, and it isn't the paper before its tone.
#[test]
fn a_card_lays_a_toned_figure_on_the_paper_as_it_shows() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("clear")
        .join("toned");
    std::fs::create_dir_all(&dir).unwrap();
    let (doc, sheet) = (dir.join("toned.pen"), dir.join("toned.style"));
    std::fs::write(
        &doc,
        "viewport { x: 0..1, y: 0..1 }\nlet P = (0.8, 0.2)\ndot P",
    )
    .unwrap();
    std::fs::write(
        &sheet,
        "style paper { fill: rgb(242, 240, 235); tone: tanh }
         style figure { width: 200px; height: 100px }
         style panel { stroke: rgb(214, 212, 207); border: 1px; radius: 20px }",
    )
    .unwrap();
    let output = pencil(&[
        "build",
        doc.to_str().unwrap(),
        "--style",
        sheet.to_str().unwrap(),
        "--card",
        "--out",
        dir.to_str().unwrap(),
    ]);
    if no_gpu(&output) {
        return;
    }
    let (card, width) = png(&dir.join("toned.card.png"));
    assert_eq!(width, 1200);
    // The figure is 1104 wide and 552 high, from (48, 39).
    let margin = at_card(&card, 10, 10);
    assert_ne!(
        margin,
        [242, 240, 235, 255],
        "the paper goes through its tone"
    );
    assert_eq!(
        at_card(&card, 49, 40),
        margin,
        "a round corner, outside its radius"
    );
    assert_eq!(at_card(&card, 300, 300), margin, "the panel's own ground");
}

/// A video's frame is opaque, so what's around the panels is the paper. Skipped on a machine with
/// no GPU or no ffmpeg.
#[test]
fn a_video_lays_its_panels_on_the_paper() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped, with no ffmpeg");
        return;
    }
    let (doc, sheet, dir) = files("video");
    let movie = dir.join("panels.mp4");
    let output = pencil(&[
        "video",
        doc.to_str().unwrap(),
        "--style",
        sheet.to_str().unwrap(),
        "--size",
        "220",
        "--fps",
        "2",
        "--seconds",
        "1",
        "--out",
        movie.to_str().unwrap(),
    ]);
    if !String::from_utf8_lossy(&output.stdout).contains("gpu:") {
        eprintln!(
            "skipped, with no GPU: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let decoded = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i", movie.to_str().unwrap()])
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    let rgb = decoded.stdout;
    assert_eq!(rgb.len(), 220 * 130 * 3);
    // What the encoder leaves of the paper, which a clear pixel laid on black wouldn't be.
    for (x, y, what) in [
        (110, 80, "the gap"),
        (60, 8, "a title's band"),
        (0, 30, "a corner"),
    ] {
        let i = (y * 220 + x) * 3;
        let pixel = &rgb[i..i + 3];
        assert!(
            pixel.iter().zip(PAPER).all(|(a, b)| a.abs_diff(b) <= 6),
            "{what} is {pixel:?}, not the paper"
        );
    }
}
