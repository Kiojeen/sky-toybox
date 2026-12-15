//! Whole exports, decoded again with ffmpeg.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::super::colour::{Converter, Layout};
use super::super::ffmpeg::Pipe;
use super::*;

/// Tests that start large encodes or look for leftover processes take turns.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Decodes a film and checks its frames' order and likeness, its timing and its sound.
/// Returns the mean PSNR of the brightness.
fn check_film(ffmpeg: &Backend, path: &Path, s: &VideoSettings, frames: usize) -> f64 {
    let seconds = s.fps.seconds(frames as u64);
    let video = probe(
        ffmpeg,
        path,
        "v:0",
        "width,height,r_frame_rate,nb_read_frames,start_time,duration,\
         color_range,color_space,color_transfer,color_primaries",
    );
    let (w, h) = s.coded_size();
    assert_eq!(video["width"], w.to_string());
    assert_eq!(video["height"], h.to_string());
    assert_eq!(video["nb_read_frames"], frames.to_string());
    // WebM stores times in whole milliseconds and no duration per track.
    if s.format != VideoFormat::WebmVp9 {
        assert_eq!(video["r_frame_rate"], format!("{}/{}", s.fps.num, s.fps.den));
        assert!((video["duration"].parse::<f64>().unwrap() - seconds).abs() < 0.001, "{video:?}");
    }
    assert!(video["start_time"].parse::<f64>().unwrap().abs() < 0.001, "{video:?}");
    assert_eq!(video["color_range"], "tv");
    for key in ["color_space", "color_transfer", "color_primaries"] {
        assert_eq!(video[key], "bt709", "{key}");
    }

    let planes = ["-map", "0:v:0", "-fps_mode", "passthrough", "-pix_fmt", "yuv420p", "-f", "rawvideo"];
    let raw = decode(ffmpeg, path, &planes);
    let converter = Converter::new(s, Layout::Yuv420);
    let mut wanted = Vec::new();
    let mut total = 0.0;
    assert_eq!(raw.len(), converter.out_bytes() * frames);
    for (n, got) in raw.chunks_exact(converter.out_bytes()).enumerate() {
        assert_eq!(number_in(got, w as usize), n, "frames are out of order");
        converter.convert(&picture(s.width as usize, s.height as usize, n), &mut wanted);
        total += psnr(&wanted[..(w * h) as usize], &got[..(w * h) as usize]);
    }

    if s.audio.is_some() {
        let sound = probe(ffmpeg, path, "a:0", "start_time,sample_rate,channels");
        assert_eq!((sound["sample_rate"].as_str(), sound["channels"].as_str()), ("48000", "2"));
        assert!(sound["start_time"].parse::<f64>().unwrap().abs() < 0.001, "{sound:?}");
        let bytes = decode(ffmpeg, path, &["-map", "0:a:0", "-f", "f32le"]);
        let got: Vec<f32> = bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let behind = lag(&music(seconds), &got);
        assert!(behind.abs() <= 48, "the sound is {behind} samples late");
        let length = got.len() as f64 / 96_000.0;
        // AAC and Opus round up to whole packets, about 20 ms.
        assert!((length - seconds).abs() < 0.025, "{length} s of sound for {seconds} s of film");
    }
    total / frames as f64
}

fn small(format: VideoFormat) -> VideoSettings {
    VideoSettings { width: 480, height: 272, format, ..Default::default() }
}

#[test]
fn built_in_mp4_plays_back_right() {
    let _turn = turn();
    let Some(ffmpeg) = ffmpeg("built_in_mp4_plays_back_right") else { return };
    let dir = Scratch::new("builtin");
    for fps in [Fps::F30, Fps::F23_976, Fps::F60] {
        let path = dir.file("film.mp4");
        let settings = VideoSettings { fps, ..small(VideoFormat::Mp4H264) };
        let done = export(&path, &settings, Backend::BuiltIn, 75);
        let psnr = check_film(&ffmpeg, &path, &settings, 75);
        eprintln!("built-in at {}: {psnr:.1} dB, {} kB", fps.label(), done.bytes / 1000);
        assert!(psnr > 38.0, "{psnr}");
    }
}

#[test]
fn strips_at_large_sizes_play_back_right() {
    let _turn = turn();
    let Some(ffmpeg) = ffmpeg("strips_at_large_sizes_play_back_right") else { return };
    let dir = Scratch::new("strips");
    let path = dir.file("film.mp4");
    let settings = VideoSettings { width: 2560, height: 1600, audio: None, ..Default::default() };
    export(&path, &settings, Backend::BuiltIn, 5);
    let psnr = check_film(&ffmpeg, &path, &settings, 5);
    assert!(psnr > 38.0, "{psnr}");
}

#[test]
fn every_ffmpeg_format_plays_back_right() {
    let _turn = turn();
    let Some(ffmpeg) = ffmpeg("every_ffmpeg_format_plays_back_right") else { return };
    let dir = Scratch::new("formats");
    for format in ffmpeg.formats() {
        if matches!(format, VideoFormat::Gif | VideoFormat::PngSequence) {
            continue;
        }
        let path = dir.file(&format!("film.{}", format.extension()));
        let settings = small(format);
        let done = export(&path, &settings, ffmpeg.clone(), 75);
        let psnr = check_film(&ffmpeg, &path, &settings, 75);
        eprintln!("{} by {}: {psnr:.1} dB, {} kB", format.label(), done.encoder, done.bytes / 1000);
        assert!(psnr > 38.0, "{}: {psnr}", format.label());
    }
}

/// Flat patches of strong colours, 64 pixels each.
fn patches() -> (usize, usize, Vec<[u8; 3]>, Vec<u8>) {
    let steps = [0u8, 64, 128, 255];
    let colours: Vec<[u8; 3]> =
        (0..64).map(|i| [steps[i & 3], steps[i >> 2 & 3], steps[i >> 4 & 3]]).collect();
    let (w, h) = (8 * 64, 8 * 64);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            rgba.extend(colours[y / 64 * 8 + x / 64]);
            rgba.push(255);
        }
    }
    (w, h, colours, rgba)
}

#[test]
fn colours_survive_the_round_trip() {
    let _turn = turn();
    let Some(ffmpeg) = ffmpeg("colours_survive_the_round_trip") else { return };
    let dir = Scratch::new("colour");
    let (w, h, colours, rgba) = patches();
    let mut runs = vec![(VideoFormat::Mp4H264, Backend::BuiltIn)];
    runs.extend(
        ffmpeg
            .formats()
            .into_iter()
            .filter(|f| !matches!(f, VideoFormat::Gif | VideoFormat::PngSequence))
            .map(|f| (f, ffmpeg.clone())),
    );
    for (format, backend) in runs {
        let path = dir.file(&format!("colour.{}", format.extension()));
        let settings =
            VideoSettings { width: w as u32, height: h as u32, format, audio: None, ..Default::default() };
        let mut encoder = Encoder::open(&path, &settings, None, backend.clone()).unwrap();
        for _ in 0..5 {
            encoder.push_frame(&rgba).unwrap();
        }
        encoder.finish().unwrap();
        // Back to RGB by the file's own tags.
        let filter = "scale=flags=accurate_rnd+full_chroma_int+full_chroma_inp,format=rgb24";
        let rgb = decode(&ffmpeg, &path, &["-vf", filter, "-f", "rawvideo"]);
        let mut worst = 0;
        for (i, want) in colours.iter().enumerate() {
            let at = ((i / 8 * 64 + 32) * w + i % 8 * 64 + 32) * 3 + w * h * 3 * 4;
            for k in 0..3 {
                worst = worst.max(want[k].abs_diff(rgb[at + k]));
            }
        }
        eprintln!("{} ({}): colours off by at most {worst}", format.label(), backend.description());
        assert!(worst <= 2, "{}: off by {worst}", format.label());
    }
}

#[test]
fn prores_4444_keeps_alpha() {
    let _turn = turn();
    let Some(ffmpeg) = ffmpeg("prores_4444_keeps_alpha") else { return };
    if !ffmpeg.can_make(VideoFormat::MovProRes4444) {
        return;
    }
    let dir = Scratch::new("alpha");
    let path = dir.file("film.mov");
    let settings = VideoSettings { width: 256, height: 64, audio: None, ..small(VideoFormat::MovProRes4444) };
    let rgba: Vec<u8> = (0..256 * 64).flat_map(|i| [200, 100, 50, (i % 256) as u8]).collect();
    let mut encoder = Encoder::open(&path, &settings, None, ffmpeg.clone()).unwrap();
    encoder.push_frame(&rgba).unwrap();
    encoder.finish().unwrap();
    let filter = "format=yuva444p10le,alphaextract,format=gray10le";
    let back = decode(&ffmpeg, &path, &["-vf", filter, "-f", "rawvideo"]);
    for (x, b) in back.as_chunks().0.iter().take(256).enumerate() {
        let alpha = f32::from(u16::from_le_bytes(*b)) * 255.0 / 1023.0;
        assert!((alpha - x as f32).abs() <= 2.0, "{alpha} at {x}");
    }
}

#[test]
fn odd_sizes_are_padded_or_cropped() {
    let _turn = turn();
    let dir = Scratch::new("odd");
    for (odd_size, size) in [(OddSize::Pad, (322, 182)), (OddSize::Crop, (320, 180))] {
        let path = dir.file("film.mp4");
        let settings = VideoSettings { width: 321, height: 181, odd_size, audio: None, ..Default::default() };
        assert_eq!(settings.coded_size(), size);
        let mut backends = vec![Backend::BuiltIn];
        backends.extend(ffmpeg("odd_sizes_are_padded_or_cropped"));
        for backend in backends.clone() {
            export(&path, &settings, backend, 8);
            if let Some(ffmpeg) = backends.get(1) {
                check_film(ffmpeg, &path, &settings, 8);
            }
        }
    }
}

#[test]
fn bit_rate_is_kept() {
    let _turn = turn();
    let dir = Scratch::new("rate");
    let mut backends = vec![Backend::BuiltIn];
    backends.extend(ffmpeg("bit_rate_is_kept"));
    for backend in backends {
        let settings =
            VideoSettings { quality: Quality::Bitrate { kbps: 400 }, ..small(VideoFormat::Mp4H264) };
        let settings = VideoSettings { audio: None, ..settings };
        let done = export(&dir.file("film.mp4"), &settings, backend, 90);
        let kbps = done.bytes as f64 * 8.0 / 1000.0 / done.seconds;
        eprintln!("{}: {kbps:.0} kbit/s", done.encoder);
        // x264 starts low and needs more than three seconds to find its rate.
        let least = if done.encoder == "Built-in encoder" { 360.0 } else { 150.0 };
        assert!((least..440.0).contains(&kbps), "{}: {kbps}", done.encoder);
    }
}

#[test]
fn the_same_film_gives_the_same_file() {
    let _turn = turn();
    let dir = Scratch::new("same");
    let mut backends = vec![Backend::BuiltIn];
    backends.extend(ffmpeg("the_same_film_gives_the_same_file"));
    for backend in backends {
        // The second size is cut into strips, the first into groups.
        for (width, frames) in [(320, 70), (2560, 5)] {
            let settings = VideoSettings { width, height: width * 5 / 8, ..Default::default() };
            let files = ["a.mp4", "b.mp4"].map(|name| {
                export(&dir.file(name), &settings, backend.clone(), frames);
                std::fs::read(dir.file(name)).unwrap()
            });
            assert!(files[0] == files[1], "{} at {width}", backend.description());
        }
    }
}

#[cfg(target_os = "linux")]
fn runs(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[test]
fn abort_leaves_nothing_behind() {
    let _turn = turn();
    let dir = Scratch::new("abort");
    let mut runs_to_stop = vec![
        (VideoFormat::Mp4H264, Backend::BuiltIn),
        (VideoFormat::Gif, Backend::BuiltIn),
        (VideoFormat::PngSequence, Backend::BuiltIn),
    ];
    if let Some(ffmpeg) = ffmpeg("abort_leaves_nothing_behind") {
        runs_to_stop.extend([(VideoFormat::Mp4H264, ffmpeg.clone()), (VideoFormat::MovProRes4444, ffmpeg)]);
    }
    for (format, backend) in runs_to_stop {
        for by_drop in [false, true] {
            // A file already there must survive an export that is stopped.
            let path = dir.file("film");
            if !format.is_folder() {
                std::fs::write(&path, "older film").unwrap();
            }
            let settings = small(format);
            let mut encoder = Encoder::open(&path, &settings, None, backend.clone()).unwrap();
            encoder.push_audio(&music(1.0)).unwrap();
            for n in 0..40 {
                encoder.push_frame(&picture(480, 272, n)).unwrap();
            }
            let child = encoder.canceller().child_id();
            assert_eq!(child.is_some(), backend.ffmpeg_for(format).is_some());
            if by_drop { drop(encoder) } else { encoder.abort() }
            if format.is_folder() {
                assert!(dir.list().is_empty(), "{format:?}: {:?}", dir.list());
            } else {
                assert_eq!(dir.list(), ["film"], "{format:?}");
                assert_eq!(std::fs::read(&path).unwrap(), b"older film");
                std::fs::remove_file(&path).unwrap();
            }
            #[cfg(target_os = "linux")]
            assert!(!child.is_some_and(runs), "ffmpeg still runs");
        }
    }
}

#[test]
fn cancelling_from_another_thread_frees_a_waiting_push() {
    let _turn = turn();
    let dir = Scratch::new("cancel");
    let mut backends = vec![Backend::BuiltIn];
    backends.extend(ffmpeg("cancelling_from_another_thread_frees_a_waiting_push"));
    for backend in backends {
        let settings = VideoSettings { quality: Quality::Best, ..Default::default() };
        let mut encoder = Encoder::open(&dir.file("film.mp4"), &settings, None, backend).unwrap();
        let canceller = encoder.canceller();
        let frame = picture(1920, 1080, 1);
        let timer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            canceller.cancel();
            Instant::now()
        });
        let error = loop {
            if let Err(e) = encoder.push_frame(&frame) {
                break e;
            }
        };
        let cancelled = timer.join().unwrap();
        assert_eq!(error.to_string(), "The export was cancelled.");
        assert!(cancelled.elapsed() < Duration::from_secs(2));
        assert!(encoder.finish().is_err());
        assert!(dir.list().is_empty(), "{:?}", dir.list());
    }
}

#[test]
fn a_dying_ffmpeg_is_reported_with_its_own_words() {
    let _turn = turn();
    let found = ffmpeg("a_dying_ffmpeg_is_reported_with_its_own_words");
    let Some(Backend::Ffmpeg(found)) = found else { return };
    let dir = Scratch::new("words");
    // A folder where the file should go makes ffmpeg give up at once.
    let blocked = dir.file("blocked");
    std::fs::create_dir(&blocked).unwrap();
    let settings = VideoSettings { audio: None, ..small(VideoFormat::Mp4H264) };
    let mut sink = Pipe::new(found, &blocked, &settings, None, Canceller::default()).unwrap();
    let frame = picture(480, 272, 0);
    let error = loop {
        if let Err(e) = Sink::frame(&mut sink, &frame) {
            break e.to_string();
        }
    };
    assert!(error.contains("blocked"), "{error}");
}

#[test]
fn wrong_use_is_refused() {
    let dir = Scratch::new("refuse");
    let good = small(VideoFormat::Mp4H264);
    let open = |s: &VideoSettings| Encoder::open(&dir.file("film.mp4"), s, Some(1), Backend::BuiltIn);
    assert!(open(&VideoSettings { width: 0, ..good.clone() }).is_err());
    assert!(open(&VideoSettings { fps: Fps { num: 30, den: 0 }, ..good.clone() }).is_err());
    assert!(open(&VideoSettings { width: 7680, height: 4320, ..good.clone() }).is_err());
    assert!(open(&small(VideoFormat::WebmVp9)).is_err(), "VP9 needs ffmpeg");
    assert!(Encoder::open(&dir.0, &good, None, Backend::BuiltIn).is_err(), "a folder is in the way");
    let mut encoder = open(&good).unwrap();
    assert!(encoder.push_frame(&[0; 16]).is_err());
    assert!(encoder.push_audio(&[0.0; 3]).is_err());
    encoder.push_frame(&picture(480, 272, 0)).unwrap();
    assert!(encoder.push_audio(&[0.0; 2]).is_err(), "sound after the first frame");
    assert!(encoder.push_frame(&picture(480, 272, 1)).is_err(), "more frames than announced");
    drop(encoder);
    assert!(open(&good).unwrap().finish().is_err(), "no frames");
    assert!(dir.list().is_empty());
}

#[test]
fn settings_survive_json() {
    let settings = VideoSettings {
        fps: Fps::F23_976,
        quality: Quality::Bitrate { kbps: 9000 },
        format: VideoFormat::MovProRes422,
        ..Default::default()
    };
    let text = serde_json::to_string(&settings).unwrap();
    assert_eq!(serde_json::from_str::<VideoSettings>(&text).unwrap(), settings);
    // Settings from an older version, with fields missing, still load.
    assert_eq!(serde_json::from_str::<VideoSettings>("{}").unwrap(), VideoSettings::default());
}
