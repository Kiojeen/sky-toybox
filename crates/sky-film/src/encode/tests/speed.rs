//! Speeds on this machine. Run with
//! `cargo test --release -p sky-film speed -- --ignored --nocapture --test-threads 1`.

use std::time::Instant;

use super::super::colour::{Converter, Layout};
use super::super::gif::GifWriter;
use super::*;

/// Fine grain that slides with the ground, as costly as any real picture.
fn add_detail(rgba: &mut [u8], w: usize, n: usize) {
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % w + n * 3) as u32, (i / w) as u32);
        let mut s = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
        s = (s ^ s >> 15).wrapping_mul(0x2C1B_3C6D);
        let grain = (s >> 27) as u8;
        for v in &mut px[..3] {
            *v = v.saturating_add(grain);
        }
    }
}

/// A second of film, repeated; drawing it would otherwise take longer than encoding it.
fn film(w: u32, h: u32, detail: bool) -> Vec<Vec<u8>> {
    let film: Vec<_> = (0..30).map(|n| std::sync::Mutex::new((n, Vec::new()))).collect();
    std::thread::scope(|s| {
        for part in film.chunks(5) {
            s.spawn(move || {
                for frame in part {
                    let mut frame = frame.lock().unwrap();
                    frame.1 = draw(w as usize, h as usize, frame.0);
                    if detail {
                        let n = frame.0;
                        add_detail(&mut frame.1, w as usize, n);
                    }
                }
            });
        }
    });
    film.into_iter().map(|f| f.into_inner().unwrap().1).collect()
}

#[test]
#[ignore = "a measurement"]
fn speed_of_conversion() {
    for (w, h) in [(1920, 1080), (3840, 2160)] {
        let frame = picture(w as usize, h as usize, 1);
        for (format, layout) in
            [(VideoFormat::Mp4H264, Layout::Yuv420), (VideoFormat::MovProRes4444, Layout::Yuva444P10)]
        {
            let settings = VideoSettings { width: w, height: h, format, ..Default::default() };
            let converter = Converter::new(&settings, layout);
            let mut out = Vec::new();
            converter.convert(&frame, &mut out);
            // The quickest of many, so other programs do not count.
            let best = (0..300)
                .map(|_| {
                    let start = Instant::now();
                    converter.convert(&frame, &mut out);
                    start.elapsed()
                })
                .min()
                .unwrap();
            eprintln!("{w}x{h} {layout:?}: {:.0} frames/s", 1.0 / best.as_secs_f64());
        }
    }
}

#[test]
#[ignore = "a measurement"]
fn speed_of_exports() {
    let dir = Scratch::new("speed");
    let mut backends = vec![Backend::BuiltIn];
    backends.extend(ffmpeg("speed_of_exports"));
    for (w, h, frames) in [(1920, 1080, 600u32), (3840, 2160, 240)] {
        for detail in [false, true] {
            let film = film(w, h, detail);
            for (backend, quality) in backends.iter().flat_map(|b| {
                [Quality::Draft, Quality::Good, Quality::Best].map(|q| (b, q))
            }) {
                let settings = VideoSettings { width: w, height: h, quality, ..Default::default() };
                let start = Instant::now();
                let path = dir.file("film.mp4");
                let length = Some(u64::from(frames));
                let mut encoder = Encoder::open(&path, &settings, length, backend.clone()).unwrap();
                encoder.push_audio(&music(f64::from(frames) / 30.0)).unwrap();
                for n in 0..frames as usize {
                    encoder.push_frame(&film[n % 30]).unwrap();
                }
                let done = encoder.finish().unwrap();
                eprintln!(
                    "{w}x{h} {} {quality:?} {}: {:.0} frames/s, {:.1} Mbit/s",
                    if detail { "detailed" } else { "plain" },
                    done.encoder,
                    f64::from(frames) / start.elapsed().as_secs_f64(),
                    done.bytes as f64 * 8e-6 / done.seconds,
                );
            }
        }
    }
}

#[test]
#[ignore = "a measurement"]
fn speed_of_gif() {
    for (w, h) in [(640, 360), (1280, 720)] {
        let film = film(w, h, false);
        let mut gif = GifWriter::new(Vec::new(), w, h, Fps::F25).unwrap();
        let start = Instant::now();
        for frame in film.iter().cycle().take(90) {
            gif.push(frame).unwrap();
        }
        let bytes = gif.finish().unwrap().0.len();
        eprintln!(
            "GIF {w}x{h}: {:.0} frames/s, {} kB a frame",
            90.0 / start.elapsed().as_secs_f64(),
            bytes / 90_000
        );
    }
}
