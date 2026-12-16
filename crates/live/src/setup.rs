//! Putting the layer where the Vulkan loader finds it, and taking it away again.
//!
//! Three things are made, all of them the user's own: the library, the app's folder for the
//! channel, and the word to the loader (a small file on Linux, a registry value on Windows).
//! The loader then knows of the layer, but only loads it into a program that has
//! [`capture::SWITCH`] set. Nothing is written into the game's folder.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

const NAME: &str = "VK_LAYER_TOYBOX_live";
const MANIFEST: &str = "toybox_live.json";
/// Set to 1, it keeps the layer out of a program that has the switch.
const OFF: &str = "TOYBOX_LIVE_OFF";

/// The layer, built for this machine together with the app; empty where there is none.
static LIBRARY: &[u8] = include_bytes!(env!("TOYBOX_LAYER"));

/// Whether this build carries a layer. macOS has no Vulkan of its own: the game draws with Metal
/// there, and the system lets nobody look into a signed program.
pub fn supported() -> bool {
    !LIBRARY.is_empty()
}

/// What to put into the game's launch options in Steam.
pub fn launch_options() -> String {
    if cfg!(windows) {
        format!("cmd /c \"set {}=1&& %command%\"", capture::SWITCH)
    } else {
        format!("{}=1 %command%", capture::SWITCH)
    }
}

/// Why the layer cannot reach the game on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    System,
    /// Steam runs in a sandbox that shows programs a home folder of their own.
    Sandbox,
    /// The app itself runs in Flatpak's sandbox, and the loader does not look in there.
    OwnSandbox,
}

pub fn obstacle(install: &Path) -> Option<Obstacle> {
    if !supported() {
        return Some(Obstacle::System);
    }
    if data::paths::flatpak_id().is_some() {
        return Some(Obstacle::OwnSandbox);
    }
    let path = install.to_string_lossy();
    (path.contains("/.var/app/") || path.contains("/snap/")).then_some(Obstacle::Sandbox)
}

/// Where everything goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub library: PathBuf,
    /// The file that describes the layer to the loader.
    pub manifest: PathBuf,
    pub folder: PathBuf,
}

impl Places {
    pub fn here() -> Result<Self> {
        let data = data::paths::data_base().context("there is no folder for the app's data")?;
        let folder = capture::channel::folder().context("there is no home folder")?;
        Ok(Self::within(&data, folder))
    }

    /// Under another folder for data than the user's, and another one for the channel.
    pub fn within(data: &Path, folder: PathBuf) -> Self {
        let own = data.join("sky-toybox").join("live");
        let library = own.join(format!("{}toybox_live{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX));
        let manifest = if cfg!(windows) { own.join(MANIFEST) } else { data.join("vulkan").join("implicit_layer.d").join(MANIFEST) };
        Self { library, manifest, folder }
    }

    /// What the app is about to make, for the user to read first.
    pub fn list(&self) -> Vec<String> {
        let mut all = vec![self.library.display().to_string(), self.manifest.display().to_string()];
        if cfg!(windows) {
            all.push(format!(r"A value in HKEY_CURRENT_USER\{}", registry::KEY));
        }
        all
    }

    fn manifest_text(&self) -> String {
        let path = json_string(&self.library.display().to_string());
        format!(
            r#"{{
  "file_format_version": "1.2.0",
  "layer": {{
    "name": "{NAME}",
    "type": "GLOBAL",
    "library_path": {path},
    "api_version": "1.4.0",
    "implementation_version": "1",
    "description": "Sky Toybox: shows the app what the game draws",
    "enable_environment": {{ "{}": "1" }},
    "disable_environment": {{ "{OFF}": "1" }}
  }}
}}
"#,
            capture::SWITCH
        )
    }
}

/// A JSON string of a path.
fn json_string(s: &str) -> String {
    let escaped: String = s
        .chars()
        .map(|c| match c {
            '"' | '\\' => format!("\\{c}"),
            c if (c as u32) < 32 => format!("\\u{:04x}", c as u32),
            c => c.to_string(),
        })
        .collect();
    format!("\"{escaped}\"")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Absent,
    /// Of another version of the app, or half of it.
    Old,
    Ready,
}

pub fn state(p: &Places) -> State {
    let library = std::fs::read(&p.library).ok();
    let manifest = std::fs::read_to_string(&p.manifest).ok();
    let told = registry::holds(&p.manifest);
    match (&library, &manifest) {
        (None, None) => State::Absent,
        (Some(l), Some(m)) if l == LIBRARY && *m == p.manifest_text() && told => State::Ready,
        _ => State::Old,
    }
}

/// Writes beside and moves, so a running game keeps the library it has.
fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("a path without a folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    let new = path.with_extension("new");
    std::fs::write(&new, bytes).with_context(|| format!("writing {}", new.display()))?;
    std::fs::rename(&new, path).with_context(|| format!("writing {}", path.display())).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

pub fn install(p: &Places) -> Result<()> {
    if !supported() {
        bail!("there is no layer for this system");
    }
    std::fs::create_dir_all(&p.folder).with_context(|| format!("making {}", p.folder.display()))?;
    put(&p.library, LIBRARY)?;
    put(&p.manifest, p.manifest_text().as_bytes())?;
    registry::add(&p.manifest)
}

/// Takes away everything [`install`] made. What is not there is no fault.
pub fn remove(p: &Places) -> Result<()> {
    registry::remove(&p.manifest)?;
    for f in [&p.manifest, &p.library] {
        match std::fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("removing {}", f.display())),
            _ => {}
        }
    }
    if let Some(mark) = capture::channel::mark().filter(|m| m.parent() == Some(p.folder.as_path())) {
        let _ = std::fs::remove_file(mark);
    }
    // Only if they are empty.
    let _ = std::fs::remove_dir(&p.folder);
    let _ = p.library.parent().map(std::fs::remove_dir);
    Ok(())
}

#[cfg(not(windows))]
mod registry {
    use super::*;

    pub const KEY: &str = "";

    pub fn holds(_: &Path) -> bool {
        true
    }

    pub fn add(_: &Path) -> Result<()> {
        Ok(())
    }

    pub fn remove(_: &Path) -> Result<()> {
        Ok(())
    }
}

/// The loader's list of layers for this user.
#[cfg(windows)]
mod registry {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };

    pub const KEY: &str = r"Software\Khronos\Vulkan\ImplicitLayers";

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain([0]).collect()
    }

    fn key() -> Vec<u16> {
        wide(KEY.as_ref())
    }

    pub fn holds(manifest: &Path) -> bool {
        let (mut value, mut size) = (1u32, 4u32);
        // SAFETY: both names end in a zero, and the value is as large as it says.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key().as_ptr(),
                wide(manifest.as_os_str()).as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut value).cast(),
                &mut size,
            )
        };
        // Zero means switched on.
        r == ERROR_SUCCESS && value == 0
    }

    pub fn add(manifest: &Path) -> Result<()> {
        let value = 0u32;
        // SAFETY: as above.
        let r = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key().as_ptr(), wide(manifest.as_os_str()).as_ptr(), REG_DWORD, (&raw const value).cast(), 4)
        };
        if r != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(r as i32)).context("telling Vulkan about the layer");
        }
        Ok(())
    }

    pub fn remove(manifest: &Path) -> Result<()> {
        // SAFETY: as above.
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key().as_ptr(), wide(manifest.as_os_str()).as_ptr()) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(std::io::Error::from_raw_os_error(r as i32)).context("taking the layer off Vulkan's list");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_installed_can_be_removed() {
        if !supported() || cfg!(windows) {
            return;
        }
        let dir = std::env::temp_dir().join(format!("toybox-setup-{}", std::process::id()));
        let p = Places::within(&dir.join("da\"ta"), dir.join("channel"));
        assert_eq!(state(&p), State::Absent);
        remove(&p).unwrap();
        install(&p).unwrap();
        assert_eq!(state(&p), State::Ready);
        std::fs::write(&p.library, b"older").unwrap();
        assert_eq!(state(&p), State::Old);
        install(&p).unwrap();
        assert_eq!(state(&p), State::Ready);
        let text = std::fs::read_to_string(&p.manifest).unwrap();
        assert!(text.contains(r#"da\"ta"#) && text.contains(r#""enable_environment": { "TOYBOX_LIVE": "1" }"#));
        remove(&p).unwrap();
        assert_eq!(state(&p), State::Absent);
        assert!(!p.folder.exists() && !p.library.parent().unwrap().exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn steam_in_a_sandbox_is_noticed() {
        if supported() {
            assert_eq!(obstacle(Path::new("/home/someone/.local/share/Steam/steamapps/common/Sky")), None);
            assert_eq!(obstacle(Path::new("/home/someone/.var/app/com.valvesoftware.Steam/data/Steam")), Some(Obstacle::Sandbox));
        }
    }
}
