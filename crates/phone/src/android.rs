//! Calls to `ToyActivity` and its answers.
//!
//! The names of the functions below are how Java finds them: the package, the class, the method.

use super::{EDGES, Edges, From, Installed, LEFT, TYPED, Typed, changed, held};
use jni::errors::LogErrorAndDefault;
use jni::objects::{Global, JClass, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jint, jlong};
use jni::{Env, EnvUnowned, JavaVM, jni_sig, jni_str};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};

static ACTIVITY: OnceLock<(JavaVM, Global<JClass<'static>>)> = OnceLock::new();
static OWN: OnceLock<PathBuf> = OnceLock::new();

enum Answer {
    Files(Vec<PathBuf>),
    Step(u64, u64),
    /// An empty text if it went well.
    Done(String),
}

static WAITING: Mutex<Option<HashMap<i32, Sender<Answer>>>> = Mutex::new(None);
static NEXT: AtomicI32 = AtomicI32::new(1);

/// Someone waits for answers to a question with this number.
fn ask() -> (i32, Receiver<Answer>) {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = channel();
    held(&WAITING).get_or_insert_default().insert(id, tx);
    (id, rx)
}

fn answer(id: i32, a: Answer, last: bool) {
    let mut waiting = held(&WAITING);
    let Some(all) = waiting.as_mut() else { return };
    if let Some(tx) = all.get(&id) {
        let _ = tx.send(a);
    }
    if last {
        all.remove(&id);
    }
}

fn call(f: impl FnOnce(&mut Env, &JClass) -> jni::errors::Result<()>) {
    let Some((vm, class)) = ACTIVITY.get() else { return };
    let done = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let r = f(env, class);
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        r
    });
    if let Err(e) = done {
        eprintln!("a call to the system failed: {e}");
    }
}

fn with_text(name: &jni::strings::JNIStr, text: &str) {
    call(|env, class| {
        let text = env.new_string(text)?;
        env.call_static_method(class, name, jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&text)])?;
        Ok(())
    });
}

pub fn keyboard(show: bool) {
    call(|env, class| {
        env.call_static_method(class, jni_str!("keyboard"), jni_sig!("(Z)V"), &[JValue::Bool(show)])?;
        Ok(())
    });
}

pub fn stay_awake(on: bool) {
    call(|env, class| {
        env.call_static_method(class, jni_str!("stayAwake"), jni_sig!("(Z)V"), &[JValue::Bool(on)])?;
        Ok(())
    });
}

pub fn pick_files(many: bool) -> Vec<PathBuf> {
    let (id, rx) = ask();
    call(|env, class| {
        env.call_static_method(class, jni_str!("pickFiles"), jni_sig!("(IZ)V"), &[JValue::Int(id), JValue::Bool(many)])?;
        Ok(())
    });
    match rx.recv() {
        Ok(Answer::Files(f)) => f,
        _ => Vec::new(),
    }
}

pub fn fetch_folder(from: From, to: &Path, step: &mut dyn FnMut(u64, u64) -> bool) -> Result<bool, String> {
    let (id, rx) = ask();
    call(|env, class| {
        let to = env.new_string(to.to_string_lossy())?;
        let args = [JValue::Int(id), JValue::Bool(from == From::Zip), JValue::Object(&to)];
        env.call_static_method(class, jni_str!("fetchFolder"), jni_sig!("(IZLjava/lang/String;)V"), &args)?;
        Ok(())
    });
    let mut stopped = false;
    loop {
        // Asked now and then even while nothing is copied, so that stopping never waits.
        match rx.recv_timeout(std::time::Duration::from_millis(250)) {
            Ok(Answer::Step(done, all)) => stopped |= !step(done, all),
            Ok(Answer::Done(e)) if e.is_empty() => return Ok(!stopped),
            Ok(Answer::Done(e)) => return Err(e),
            // Nothing was chosen.
            Ok(Answer::Files(_)) => return Ok(false),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return Err("The copying ended early".into()),
        }
        if stopped {
            call(|env, class| {
                env.call_static_method(class, jni_str!("stopFetching"), jni_sig!("()V"), &[])?;
                Ok(())
            });
        }
    }
}

fn texts(env: &mut Env, list: &JObjectArray<JString>) -> jni::errors::Result<Vec<String>> {
    (0..list.len(env)?).map(|i| list.get_element(env, i)?.try_to_string(env)).collect()
}

pub fn installed_sky() -> Option<Installed> {
    let mut all = Vec::new();
    call(|env, class| {
        let list = env.call_static_method(class, jni_str!("installedSky"), jni_sig!("()[Ljava/lang/String;"), &[])?.l()?;
        let list = env.cast_local::<JObjectArray<JString>>(list)?;
        all = texts(env, &list)?;
        Ok(())
    });
    let mut all = all.into_iter();
    let version = all.next()?;
    Some(Installed { version, packages: all.map(PathBuf::from).collect() })
}

pub fn room(folder: &Path) -> Option<u64> {
    let mut free = None;
    call(|env, class| {
        let path = env.new_string(folder.to_string_lossy())?;
        let n = env.call_static_method(class, jni_str!("room"), jni_sig!("(Ljava/lang/String;)J"), &[JValue::Object(&path)])?.j()?;
        free = u64::try_from(n).ok();
        Ok(())
    });
    free
}

pub fn own_folder() -> Option<PathBuf> {
    OWN.get().cloned()
}

pub fn share(file: &Path) {
    with_text(jni_str!("share"), &file.to_string_lossy());
}

pub fn announce(file: &Path) {
    with_text(jni_str!("announce"), &file.to_string_lossy());
}

pub fn copy_text(text: &str) {
    with_text(jni_str!("copyText"), text);
}

pub fn browse(address: &str) {
    with_text(jni_str!("browse"), address);
}

pub fn step_back() {
    call(|env, class| {
        env.call_static_method(class, jni_str!("stepBack"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

/// Called before the app's own code runs. `inside` is a folder only the app sees, `own` the one a
/// computer reaches too, `shared` the top of the storage everything shares.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kiojeen_skytoybox_ToyActivity_ready<'l>(
    mut env: EnvUnowned<'l>,
    class: JClass<'l>,
    inside: JString<'l>,
    own: JString<'l>,
    shared: JString<'l>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        if ACTIVITY.get().is_some() {
            // The window was made again; the program is the same.
            return Ok(());
        }
        let [inside, own, shared] = [inside.try_to_string(env)?, own.try_to_string(env)?, shared.try_to_string(env)?].map(PathBuf::from);
        // SAFETY: the app's thread has not started, and Java does not read the environment.
        unsafe {
            std::env::set_var("HOME", &inside);
            std::env::set_var("XDG_CONFIG_HOME", inside.join("config"));
            std::env::set_var("XDG_DATA_HOME", inside.join("data"));
            std::env::set_var("XDG_CACHE_HOME", inside.join("cache"));
            std::env::set_var("XDG_PICTURES_DIR", shared.join("Pictures"));
            std::env::set_var("XDG_DOCUMENTS_DIR", shared.join("Documents"));
            std::env::set_var("TMPDIR", inside.join("cache"));
        }
        let _ = std::fs::create_dir_all(inside.join("cache"));
        let _ = OWN.set(own);
        let class = env.new_global_ref(class)?;
        let _ = ACTIVITY.set((env.get_java_vm()?, class));
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kiojeen_skytoybox_ToyActivity_edges(_: EnvUnowned, _: JClass, left: jint, top: jint, right: jint, bottom: jint, keyboard: jint) {
    let [left, top, right, bottom, keyboard] = [left, top, right, bottom, keyboard].map(|v| v as f32);
    *held(&EDGES) = Edges { left, top, right, bottom, keyboard };
    changed();
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kiojeen_skytoybox_ToyActivity_typed<'l>(mut env: EnvUnowned<'l>, _: JClass<'l>, what: jint, n: jint, text: JString<'l>) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let t = match what {
            0 => Typed::Text(text.try_to_string(env)?),
            1 => Typed::Draft(text.try_to_string(env)?),
            2 => Typed::Erase(n.max(0) as usize),
            3 => Typed::Enter,
            _ => Typed::Back,
        };
        held(&TYPED).push(t);
        changed();
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kiojeen_skytoybox_ToyActivity_paused(_: EnvUnowned, _: JClass) {
    LEFT.store(true, Ordering::Relaxed);
    changed();
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kiojeen_skytoybox_ToyActivity_picked<'l>(mut env: EnvUnowned<'l>, _: JClass<'l>, id: jint, files: JObjectArray<'l, JString<'l>>) {
    let mut out = Vec::new();
    env.with_env(|env| -> jni::errors::Result<()> {
        out = texts(env, &files)?.into_iter().map(PathBuf::from).collect();
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
    answer(id, Answer::Files(out), true);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kiojeen_skytoybox_ToyActivity_fetching(_: EnvUnowned, _: JClass, id: jint, done: jlong, all: jlong) {
    answer(id, Answer::Step(done.max(0) as u64, all.max(0) as u64), false);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kiojeen_skytoybox_ToyActivity_fetched<'l>(mut env: EnvUnowned<'l>, _: JClass<'l>, id: jint, error: JString<'l>, _chosen: jboolean) {
    let e = env.with_env(|env| error.try_to_string(env)).resolve::<LogErrorAndDefault>();
    answer(id, Answer::Done(e), true);
}
