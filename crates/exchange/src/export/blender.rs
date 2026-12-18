//! The .blend: a .glb and a script that Blender turns into one file.

use super::Exported;
use super::gltf::write_glb_opts;
use super::material::scene_lights;
use super::textures::{encode_rgb_png, encode_rgba_png};
use crate::realm::realm_json;
use crate::scene::{BlendStyles, ExportSceneData};
use crate::space::{export_point, y_up_to_blender};
use anyhow::{Context, Result};
use data::game::Progress;
use data::look::{BackgroundMode, RenderStyle};
use std::fs;
use std::path::{Path, PathBuf};

/// The script in Blender's own language, in parts that share one namespace.
const SCRIPT: [&str; 7] = [
    include_str!("blender/nodes.py"),
    include_str!("blender/surfaces.py"),
    include_str!("blender/strokes.py"),
    include_str!("blender/realm.py"),
    include_str!("blender/world.py"),
    include_str!("blender/picture.py"),
    include_str!("blender/file.py"),
];

/// Longest a Blender bundle build may run before it is stopped.
pub(super) const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Writes `<stem>.blend` into `dir`, or the script and the model it needs when there is no Blender.
pub(super) fn write_blend(
    scene: &ExportSceneData,
    dir: &Path,
    stem: &str,
    textures: bool,
    find_blender: impl FnOnce() -> Option<PathBuf>,
    timeout: std::time::Duration,
    progress: &Progress,
) -> Result<Exported> {
    let blend_path = dir.join(format!("{stem}.blend"));
    // The model Blender imports has a name of its own, so a .glb exported under the
    // same name is never replaced. The script adds the lights itself (no doubles).
    let glb_path = dir.join(format!("{stem}_for_blender.glb"));
    let py_path = dir.join(format!("{stem}_blender.py"));
    write_glb_opts(scene, &glb_path, textures, false)?;
    write_blender_script(&glb_path, &py_path, scene)?;
    let file_name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(blender) = find_blender() else {
        return Ok(Exported {
            path: py_path.clone(),
            note: Some(format!(
                "Blender was not found, so no .blend was made. Saved {} and {} instead: \
                 open the script in Blender's Scripting tab and press Run Script, or install \
                 Blender (or set BLENDER to its path) and export again.",
                file_name(&py_path),
                file_name(&glb_path)
            )),
        });
    };
    // Blender writes a side file that replaces the .blend only when it succeeds.
    let partial = dir.join(format!(".{stem}.blend.partial"));
    let _ = fs::remove_file(&partial);
    progress.set_stage("Building the file in Blender", 0);
    let run = run_blender_script(&blender, &py_path, &partial, timeout, progress);
    match run {
        Ok(note) if partial.is_file() => {
            fs::rename(&partial, &blend_path)
                .or_else(|_| fs::copy(&partial, &blend_path).map(|_| ()))
                .with_context(|| format!("write {}", blend_path.display()))?;
            let _ = fs::remove_file(&partial);
            // Everything (textures included) is inside the .blend now.
            let _ = fs::remove_file(&glb_path);
            let _ = fs::remove_file(&py_path);
            Ok(Exported { path: blend_path, note })
        }
        Ok(_) => {
            anyhow::bail!(
                "Blender finished without saving {}. {} and {} were kept to run by hand.",
                file_name(&blend_path),
                file_name(&py_path),
                file_name(&glb_path)
            )
        }
        Err(e) if progress.is_cancelled() => {
            for f in [&partial, &glb_path, &py_path] {
                let _ = fs::remove_file(f);
            }
            Err(e)
        }
        Err(e) => {
            let _ = fs::remove_file(&partial);
            Err(e.context(format!(
                "Blender could not build {} ({} and {} were kept to run by hand)",
                file_name(&blend_path),
                file_name(&py_path),
                file_name(&glb_path)
            )))
        }
    }
}

/// Runs `script` in background Blender, writing the .blend to `blend_out`. Blender's output
/// is collected; on failure the error says what went wrong (the end of the Python traceback),
/// on success the note the script left for the user comes back, if there is one.
fn run_blender_script(
    blender: &Path,
    script: &Path,
    blend_out: &Path,
    timeout: std::time::Duration,
    progress: &Progress,
) -> Result<Option<String>> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut child = Command::new(blender)
        .args(["--background", "--factory-startup", "--python-exit-code", "1", "--python"])
        .arg(script)
        .arg("--")
        .arg(blend_out)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("start {}", blender.display()))?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut p) = pipe {
                let mut bytes = Vec::new();
                let _ = p.read_to_end(&mut bytes);
                text = String::from_utf8_lossy(&bytes).into_owned();
            }
            text
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if start.elapsed() > timeout || progress.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    progress.check_cancelled()?;
    let Some(status) = status else {
        // Not waiting for the output: a process Blender started could still hold the pipes.
        let secs = timeout.as_secs();
        let took = if secs >= 120 { format!("{} minutes", secs / 60) } else { format!("{secs} seconds") };
        anyhow::bail!("Blender ran longer than {took} and was stopped")
    };
    let log = out.join().unwrap_or_default() + &err.join().unwrap_or_default();
    if status.success() {
        Ok(log.lines().find_map(|l| l.trim().strip_prefix("TOYBOX_NOTE ")).map(str::to_string))
    } else {
        anyhow::bail!("Blender stopped with {status}: {}", blender_error_summary(&log))
    }
}

/// The lines of a Blender log that say what failed: the Python error, or the last lines.
pub(super) fn blender_error_summary(log: &str) -> String {
    let lines: Vec<&str> = log.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    if let Some(tb) = lines.iter().rposition(|l| l.starts_with("Traceback")) {
        let tail: Vec<&str> = lines[tb..].iter().rev().take(3).rev().copied().collect();
        return tail.join(" | ");
    }
    let tail: Vec<&str> = lines
        .iter()
        .filter(|l| l.contains("rror") || l.contains("failed"))
        .copied()
        .collect();
    let pick = if tail.is_empty() { &lines[lines.len().saturating_sub(3)..] } else { &tail[tail.len().saturating_sub(3)..] };
    if pick.is_empty() { "no output".to_string() } else { pick.join(" | ") }
}

/// The Blender program to run: `$BLENDER`, then `blender` on the PATH, then the usual
/// install places.
pub fn find_blender_executable() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("BLENDER").filter(|p| !p.is_empty()) {
        cands.push(PathBuf::from(p));
    }
    cands.extend(
        [
            "blender",
            "/usr/bin/blender",
            "/usr/local/bin/blender",
            "/snap/bin/blender",
            "/var/lib/flatpak/exports/bin/org.blender.Blender",
            "/Applications/Blender.app/Contents/MacOS/Blender",
        ]
        .map(PathBuf::from),
    );
    if let Some(home) = std::env::var_os("HOME") {
        cands.push(PathBuf::from(home).join(".local/share/flatpak/exports/bin/org.blender.Blender"));
    }
    // Windows: the newest "Blender Foundation\Blender x.y\blender.exe".
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let root = PathBuf::from(pf).join("Blender Foundation");
        if let Ok(rd) = fs::read_dir(&root) {
            let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("blender.exe")).collect();
            dirs.sort();
            cands.extend(dirs.into_iter().rev());
        }
    }
    cands.into_iter().find(|cand| {
        std::process::Command::new(cand)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output()
            .is_ok_and(|out| out.status.success())
    })
}

/// `s` as a Python string literal.
pub(super) fn py_str(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The script that turns the bundle's .glb into a .blend: camera, lights, sky and every render
/// style (or only the scene's, see [`BlendStyles`]) as node groups. It finds the .glb next to itself, so the pair can be moved; the .blend
/// goes to the path after `--`, or next to the script.
pub(super) fn write_blender_script(glb_path: &Path, py_path: &Path, scene: &ExportSceneData) -> Result<()> {
    let glb_abs = fs::canonicalize(glb_path).unwrap_or_else(|_| glb_path.to_path_buf());
    let glb_name = glb_path.file_name().and_then(|n| n.to_str()).unwrap_or("scene.glb");
    let stem = glb_path.file_stem().and_then(|s| s.to_str()).unwrap_or("scene");
    let look = &scene.look;
    let (background, top, bottom) = match look.background {
        BackgroundMode::Environment => ("environment", [0.0; 3], [0.0; 3]),
        BackgroundMode::Solid { color } => ("solid", color, color),
        BackgroundMode::Gradient { top, bottom } => ("gradient", top, bottom),
        BackgroundMode::Transparent => ("transparent", [0.0; 3], [0.0; 3]),
    };
    let suns: Vec<serde_json::Value> = scene_lights(scene)
        .into_iter()
        .map(|(name, dir, color, strength)| serde_json::json!([name, y_up_to_blender(dir.to_array()), color, strength]))
        .collect();
    let single = single_style(scene);
    let mut styles: Vec<RenderStyle> = RenderStyle::ALL.to_vec();
    styles.sort_by_key(|s| s.id());
    if single {
        styles.retain(|s| s.id() == scene.render_style_id);
    }
    let styles: Vec<serde_json::Value> =
        styles.iter().map(|s| serde_json::json!([s.id(), s.name(), s.label(), s.description()])).collect();
    let (brush, marks) = match look.brush.as_deref() {
        Some((w, h, marks, rgba)) => (Some(base64(&encode_rgb_png(*w, *h, rgba)?)), *marks),
        None => (None, 1),
    };
    let realm = match look.realm.as_deref() {
        Some(r) => Some(realm_json(r, |w, h, px| Ok(base64(&encode_rgba_png(w, h, px)?)))?),
        None => None,
    };
    let sky = serde_json::json!({
        "realm": realm,
        "glb_name": glb_name,
        "glb_path": glb_abs.display().to_string(),
        "blend_name": format!("{}.blend", stem.trim_end_matches("_for_blender")),
        "style": scene.render_style_id,
        "styles": styles,
        "single_style": single,
        "eye": y_up_to_blender(scene.camera_eye),
        "target": y_up_to_blender(scene.camera_target),
        "fov": scene.fov_deg.clamp(15.0, 120.0).to_radians(),
        "suns": suns,
        "look": {
            "sun": look.sun, "sky_top": look.sky_top, "sky_horizon": look.sky_horizon, "ground": look.ground,
            "rim": look.rim, "exposure": look.exposure, "fill": look.fill,
        },
        "background": background,
        "backdrop_top": top,
        "backdrop_bottom": bottom,
        "level": look.level,
        "pedestal": look.pedestal.map(|(at, yaw, scale)| serde_json::json!([y_up_to_blender(export_point(at)), yaw, scale])),
        "brush": brush,
        "brush_marks": marks,
    });
    let header = format!("import json\nSKY = json.loads({})\n", py_str(&sky.to_string()));
    fs::write(py_path, header + &SCRIPT.join("\n\n"))?;
    Ok(())
}

/// Whether the file is to hold only the scene's style. An id the app does not know has no style
/// to keep, so the file gets them all.
fn single_style(scene: &ExportSceneData) -> bool {
    scene.blend_styles == BlendStyles::Chosen && RenderStyle::from_id(scene.render_style_id).is_some()
}

pub(super) fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}
