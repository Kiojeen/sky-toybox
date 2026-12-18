//! Colour conversion, GIF and PNG sequences.

use super::super::colour::{Converter, Layout};
use super::super::gif::GifWriter;
use super::*;

/// BT.709 limited range by the book, in floating point.
fn reference(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|v| v / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [16.0 + 219.0 * y, 128.0 + 224.0 * (b - y) / 1.8556, 128.0 + 224.0 * (r - y) / 1.5748]
}

/// Pixels with no pattern to them, the same every time.
fn noise(n: usize) -> Vec<u8> {
    let mut s = 0x9E37_79B9u32;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s >> 11) as u8
        })
        .collect()
}

#[test]
fn conversion_matches_the_standard() {
    // Large enough to be split between threads, and a width that is no multiple of a SIMD
    // register.
    let (w, h) = (2054, 1030);
    let rgba = noise(w * h * 4);
    let mean = |pixels: &[(usize, usize)]| {
        let mut sum = [0.0; 3];
        for &(x, y) in pixels {
            for (k, sum) in sum.iter_mut().enumerate() {
                *sum += f64::from(rgba[(y * w + x) * 4 + k]) / pixels.len() as f64;
            }
        }
        reference(sum)
    };
    for (format, layout) in [
        (VideoFormat::Mp4H264, Layout::Yuv420),
        (VideoFormat::MovProRes422, Layout::Yuv422P10),
        (VideoFormat::MovProRes4444, Layout::Yuva444P10),
    ] {
        let settings = VideoSettings { width: w as u32, height: h as u32, format, ..Default::default() };
        assert_eq!(Layout::of(format), Some(layout));
        let mut out = Vec::new();
        Converter::new(&settings, layout).convert(&rgba, &mut out);
        // All planes as numbers on the 8-bit scale, and how far a rounded value may be off.
        let (values, slack): (Vec<f64>, f64) = match layout {
            Layout::Yuv420 => (out.iter().map(|&v| f64::from(v)).collect(), 0.52),
            _ => {
                let wide = out.as_chunks().0.iter().map(|b| f64::from(u16::from_le_bytes(*b)) / 4.0);
                (wide.collect(), 0.14)
            }
        };
        let (sx, sy) = (format.chroma_step().0 as usize, format.chroma_step().1 as usize);
        let (cw, ch) = (w / sx, h / sy);
        for y in (0..h).step_by(7) {
            for x in 0..w {
                assert!((values[y * w + x] - mean(&[(x, y)])[0]).abs() < slack);
            }
        }
        for y in (0..ch).step_by(7) {
            for x in 0..cw {
                let block: Vec<_> = (0..sx * sy).map(|i| (x * sx + i % sx, y * sy + i / sx)).collect();
                let want = mean(&block);
                for (plane, want) in [(0, want[1]), (1, want[2])] {
                    let got = values[w * h + plane * cw * ch + y * cw + x];
                    assert!((got - want).abs() < slack, "{layout:?} {got} {want}");
                }
            }
        }
    }
}

#[test]
fn black_white_and_grey_are_exact() {
    let settings = VideoSettings { width: 16, height: 16, ..Default::default() };
    let convert = |v: u8| {
        let mut out = Vec::new();
        Converter::new(&settings, Layout::Yuv420).convert(&vec![v; 16 * 16 * 4], &mut out);
        (out[0], out[256], out[320])
    };
    assert_eq!(convert(0), (16, 128, 128));
    assert_eq!(convert(255), (235, 128, 128));
    for v in 0..=255 {
        assert_eq!((convert(v).1, convert(v).2), (128, 128));
    }
}

/// Frames of a GIF as a viewer would show them: pixels (with alpha) and hundredths of a second.
fn view(gif: &[u8]) -> Vec<(Vec<[u8; 4]>, u16)> {
    let u16_at = |at: usize| u16::from_le_bytes([gif[at], gif[at + 1]]);
    assert_eq!(&gif[..6], b"GIF89a");
    let (w, h) = (usize::from(u16_at(6)), usize::from(u16_at(8)));
    let mut canvas = vec![[0u8; 4]; w * h];
    let mut frames = Vec::new();
    let mut at = 13 + 19;
    while gif[at] != 0x3B {
        assert_eq!(&gif[at..at + 3], [0x21, 0xF9, 4]);
        let (flags, delay, clear) = (gif[at + 3], u16_at(at + 4), gif[at + 6]);
        at += 8;
        assert_eq!(gif[at], 0x2C);
        let [x0, y0, fw, fh] = [1, 3, 5, 7].map(|i| usize::from(u16_at(at + i)));
        assert!(x0 + fw <= w && y0 + fh <= h && fw * fh > 0);
        let palette = at + 10;
        at = palette + 768 + 1;
        let mut packed = Vec::new();
        while gif[at] != 0 {
            let n = usize::from(gif[at]);
            packed.extend_from_slice(&gif[at + 1..at + 1 + n]);
            at += 1 + n;
        }
        at += 1;
        let pixels = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, 8).decode(&packed).unwrap();
        assert_eq!(pixels.len(), fw * fh);
        for (i, &p) in pixels.iter().enumerate().filter(|(_, p)| **p != clear) {
            let c = &gif[palette + usize::from(p) * 3..];
            canvas[(y0 + i / fw) * w + x0 + i % fw] = [c[0], c[1], c[2], 255];
        }
        frames.push((canvas.clone(), delay));
        if flags >> 2 & 7 == 2 {
            assert_eq!((fw, fh), (w, h), "wiping has to cover everything");
            canvas.fill([0; 4]);
        }
    }
    assert_eq!(at + 1, gif.len());
    frames
}

fn gif(w: usize, h: usize, fps: Fps, frames: &[Vec<u8>]) -> (Vec<u8>, u64) {
    let mut writer = GifWriter::new(Vec::new(), w as u32, h as u32, fps).unwrap();
    for f in frames {
        writer.push(f).unwrap();
    }
    writer.finish().unwrap()
}

#[test]
fn gif_shows_the_film() {
    let (w, h) = (240, 136);
    let film: Vec<_> = (0..24).map(|n| draw(w, h, n)).collect();
    let (bytes, skipped) = gif(w, h, Fps::F24, &film);
    assert_eq!(skipped, 0);
    let shown = view(&bytes);
    assert_eq!(shown.len(), 24);
    // 24 fps does not divide into hundredths; the delays vary so the length stays right.
    assert_eq!(shown.iter().map(|f| u32::from(f.1)).sum::<u32>(), 100);
    for (want, (got, _)) in film.iter().zip(&shown) {
        // Averaged over 4×4 pixels, the pattern has to blend back to the real colours.
        let mut sum = 0.0;
        for by in 0..h / 4 {
            for bx in 0..w / 4 {
                for k in 0..3 {
                    let (mut a, mut b) = (0.0, 0.0);
                    for i in 0..16 {
                        let at = (by * 4 + i / 4) * w + bx * 4 + i % 4;
                        a += f64::from(want[at * 4 + k]) / 16.0;
                        b += f64::from(got[at][k]) / 16.0;
                    }
                    sum += (a - b).powi(2);
                }
            }
        }
        let blended = 10.0 * (255.0f64.powi(2) / (sum / (w * h / 16 * 3) as f64)).log10();
        assert!(blended > 36.0, "{blended}");
    }
}

#[test]
fn gif_leaves_still_parts_alone() {
    let (w, h) = (160, 90);
    let still = draw(w, h, 3);
    let (one, _) = gif(w, h, Fps::F25, std::slice::from_ref(&still));
    let (many, _) = gif(w, h, Fps::F25, &vec![still; 50]);
    assert_eq!(one.len(), many.len(), "a still film is one long frame");
    assert_eq!(view(&many)[0].1, 200);
}

#[test]
fn gif_handles_see_through_frames() {
    let (w, h) = (32, 32);
    let dot = |x0: usize| -> Vec<u8> {
        let colour = |x: usize| if (x0..x0 + 8).contains(&x) { [250, 40, 40, 255] } else { [0; 4] };
        (0..w * h).flat_map(|i| colour(i % w)).collect()
    };
    let film: Vec<_> = (0..4).map(|n| dot(n * 6)).collect();
    let shown = view(&gif(w, h, Fps::F25, &film).0);
    assert_eq!(shown.len(), 4);
    for (want, (got, _)) in film.iter().zip(&shown) {
        for (a, b) in want.as_chunks::<4>().0.iter().zip(got) {
            assert_eq!(a[3], b[3], "nothing of the last frame may stay");
        }
    }
    // An empty film is still a valid file.
    assert_eq!(view(&gif(w, h, Fps::F25, &[vec![0; w * h * 4]]).0).len(), 1);
}

#[test]
fn gif_drops_frames_it_cannot_time() {
    let film: Vec<_> = (0..60).map(|n| draw(160, 64, n)).collect();
    let (bytes, skipped) = gif(160, 64, Fps::F60, &film);
    let shown = view(&bytes);
    assert_eq!(shown.len() as u64 + skipped, 60);
    assert!(shown.iter().all(|f| f.1 >= 2));
    assert_eq!(shown.iter().map(|f| u32::from(f.1)).sum::<u32>(), 100);
}

#[test]
fn gif_export_decodes() {
    let Some(ffmpeg) = ffmpeg("gif_export_decodes") else { return };
    let dir = Scratch::new("gif");
    let path = dir.file("film.gif");
    let settings =
        VideoSettings { width: 320, height: 180, fps: Fps::F25, ..Default::default() };
    let settings = VideoSettings { format: VideoFormat::Gif, ..settings };
    let done = export(&path, &settings, Backend::BuiltIn, 50);
    assert!(done.notes.is_empty());
    let video = probe(&ffmpeg, &path, "v:0", "width,height,nb_read_frames,duration");
    assert_eq!((video["width"].as_str(), video["nb_read_frames"].as_str()), ("320", "50"));
    assert_eq!(video["duration"].parse::<f64>().unwrap(), 2.0);
}

#[test]
fn png_sequence_is_exact() {
    let dir = Scratch::new("png");
    let path = dir.file("film");
    let settings =
        VideoSettings { width: 161, height: 91, format: VideoFormat::PngSequence, ..Default::default() };
    let mut encoder = Encoder::open(&path, &settings, None, Backend::BuiltIn).unwrap();
    encoder.push_audio(&music(0.5)).unwrap();
    let mut film: Vec<_> = (0..12).map(|n| draw(161, 91, n)).collect();
    film[4] = noise(161 * 91 * 4);
    for frame in &film {
        encoder.push_frame(frame).unwrap();
    }
    let done = encoder.finish().unwrap();
    assert_eq!(dir.list(), ["film"]);
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 13);
    let sound = std::fs::metadata(path.join("sound.wav")).unwrap().len();
    assert_eq!(sound, 44 + 24_000 * 6);
    assert!(done.bytes > sound);
    for (n, want) in film.iter().enumerate() {
        let file = std::fs::File::open(path.join(format!("frame_{:05}.png", n + 1))).unwrap();
        let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().unwrap();
        let mut got = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut got).unwrap();
        got.truncate(info.buffer_size());
        if info.color_type == png::ColorType::Rgb {
            got = got.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        }
        assert!(got == *want, "frame {n}");
    }
    assert!(Encoder::open(&path, &settings, None, Backend::BuiltIn).is_err(), "would overwrite a folder");
}

/// What a player shows for limited-range BT.709 values, as the file's tags tell it to.
fn shown(y: f64, cb: f64, cr: f64) -> [f64; 3] {
    let (y, b, r) = ((y - 16.0) / 219.0, (cb - 128.0) / 224.0, (cr - 128.0) / 224.0);
    let red = y + 1.5748 * r;
    let blue = y + 1.8556 * b;
    let green = (y - 0.2126 * red - 0.0722 * blue) / 0.7152;
    [red, green, blue].map(|v| (v * 255.0).clamp(0.0, 255.0))
}

#[test]
fn a_player_shows_the_colours_the_film_was_drawn_with() {
    // Flat 2×2 blocks, so sharing colour between pixels changes nothing: every byte value of
    // each channel against the others' extremes, and greys.
    let mut colours = Vec::new();
    for v in (0..=255u8).step_by(5) {
        colours.extend([[v, 0, 0], [0, v, 0], [0, 0, v], [v, v, v], [255, v, 0], [0, 255 - v, v]]);
    }
    let (w, h) = (colours.len() * 2, 2);
    let rgba: Vec<u8> = (0..h).flat_map(|_| colours.iter().flat_map(|c| [c[0], c[1], c[2], 255, c[0], c[1], c[2], 255])).collect();
    let settings = VideoSettings { width: w as u32, height: h as u32, format: VideoFormat::Mp4H264, ..Default::default() };
    let mut out = Vec::new();
    Converter::new(&settings, Layout::Yuv420).convert(&rgba, &mut out);
    let (cw, ch) = (w / 2, h / 2);
    let mut worst = 0.0f64;
    for (i, c) in colours.iter().enumerate() {
        let y = f64::from(out[2 * i]);
        let (cb, cr) = (f64::from(out[w * h + i]), f64::from(out[w * h + cw * ch + i]));
        for (got, want) in shown(y, cb, cr).into_iter().zip(c) {
            worst = worst.max((got - f64::from(*want)).abs());
        }
    }
    // Eight bits of brightness over 219 steps and colour over 224 lose a little; never more than
    // a few levels, and no shift in grey or brightness.
    assert!(worst <= 3.0, "off by {worst}");
}
