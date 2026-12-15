//! The thread that talks to the app. The program's own threads never wait for it.

use ash::vk;
use capture::channel::{self, Link};
use capture::{Ask, Content, Done, Hello, Message, Which};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::copy::Landing;
use crate::device::Device;
use crate::frame::{self, FAILED, ON_ITS_WAY, Phase, Taking};
use crate::maps::held;
use crate::pass;
use crate::record::Filter;

const OK: vk::Result = vk::Result::SUCCESS;

/// How often to look whether the app is there.
const LOOK: Duration = Duration::from_secs(1);
const STEP: Duration = Duration::from_millis(100);
/// Without a new frame for this long the program counts as idle.
const PATIENCE: Duration = Duration::from_millis(1500);
/// The landing memory is given back when nothing was asked for this long.
const REST: Duration = Duration::from_secs(5);
/// Room for what every answer holds, beside what is asked for.
const ROOM: u64 = 32 << 20;
/// No more than this is copied for one answer, whatever the app asks for.
const MOST: u64 = 64 << 20;

/// Starts the thread with the first frame: programs make devices only to look at them, too.
pub fn start(d: &'static Device) {
    if d.started.load(Ordering::Relaxed) || d.started.swap(true, Ordering::AcqRel) {
        return;
    }
    let thread = std::thread::Builder::new().name("toybox live".into()).stack_size(512 << 10);
    *held(&d.worker) = thread.spawn(move || d.aside(|_| run(d)).unwrap_or(())).ok();
}

fn run(d: &Device) {
    let program = program();
    if let Some(mark) = channel::mark().filter(|m| m.parent().is_some_and(|p| p.is_dir())) {
        // Only where the app has made its folder.
        let _ = std::fs::write(mark, &program);
    }
    while !d.closing() {
        if let Ok(link) = Link::connect() {
            let mut talk = Talk { d, landing: None, filter: Arc::default() };
            // Whatever ends the talk, the app can come back.
            let _ = talk.run(link, &program);
            talk.rest();
        }
        let start = Instant::now();
        while start.elapsed() < LOOK && !d.closing() {
            std::thread::sleep(STEP);
        }
    }
}

/// The program's file name. Under Wine the process is Wine's, but its first thread has the name.
fn program() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(name) = std::fs::read_to_string("/proc/self/comm") {
        return name.trim().to_owned();
    }
    let exe = std::env::current_exe().ok();
    exe.and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default()
}

struct Talk<'a> {
    d: &'a Device,
    landing: Option<Landing>,
    filter: Arc<Filter>,
}

impl Talk<'_> {
    fn run(&mut self, mut link: Link, program: &str) -> io::Result<()> {
        let d = self.d;
        link.send(&Message::Hello(Hello { program: program.into(), device: d.name.clone(), api: d.api }))?;
        loop {
            let since = Instant::now();
            let this = RefCell::new(&mut *self);
            let rested = Cell::new(false);
            let go_on = || {
                if since.elapsed() > REST && !rested.replace(true) {
                    this.borrow_mut().rest();
                }
                !d.closing()
            };
            let Some(m) = link.receive(&go_on)? else { return Ok(()) };
            if let Message::Ask(ask) = m {
                self.answer(&mut link, ask)?;
            }
        }
    }

    fn rest(&mut self) {
        if let Some(l) = self.landing.take() {
            l.free(self.d);
        }
    }

    fn answer(&mut self, link: &mut Link, ask: Ask) -> io::Result<()> {
        let d = self.d;
        match &ask.draws {
            Which::Same => {}
            Which::All => self.filter = Arc::new(Filter::All),
            Which::Only(list) => {
                let mut list = list.clone();
                list.sort_unstable();
                self.filter = Arc::new(Filter::Only(list));
            }
        }
        for hash in &ask.shaders {
            let code = held(&d.tables.code).get(hash).cloned();
            if let Some(code) = code {
                link.send(&Message::Content(Content::Shader { hash: *hash, code: code.to_vec() }))?;
            }
        }
        let idle = Done { ask: ask.id, idle: true, ..Default::default() };
        if *self.filter == Filter::Nothing {
            return link.send(&Message::Done(idle));
        }
        let Some(taken) = self.take(&ask) else { return link.send(&Message::Done(idle)) };
        link.send(&Message::Scene(Box::new(taken.0)))?;
        for c in taken.1 {
            link.send(&Message::Content(c))?;
        }
        link.send(&Message::Done(taken.2))
    }

    /// One frame; `None` when none came.
    fn take(&mut self, ask: &Ask) -> Option<(capture::Scene, Vec<Content>, Done)> {
        let d = self.d;
        let size = ROOM + ask.budget.min(MOST - ROOM);
        if self.landing.as_ref().is_some_and(|l| l.size < size) {
            self.rest();
        }
        let landing = self.landing.take().or_else(|| Landing::new(d, size))?;
        let pools = pools(d);
        let screen = [0, 1].map(|i| d.screen[i].load(Ordering::Relaxed));
        let taking = Taking::new(ask, landing, pools, d.frames.load(Ordering::Relaxed), screen);
        frame::arm(d, self.filter.clone(), Box::new(taking));

        let (mut taking, whole) = wait_for_frame(d)?;
        let mut arrived = true;
        for s in std::mem::take(&mut taking.sent) {
            arrived &= wait_for_copy(d, &s);
        }
        if !arrived {
            // The card is lost, or never ran the batch. Memory it may still write to is not freed.
            d.broken.store(true, Ordering::Relaxed);
            return None;
        }
        taking.landing.arrived(d);
        let (landing, pools, out) = if whole {
            let (scene, contents, done, landing, pools) = taking.answer();
            (landing, pools, Some((scene, contents, done)))
        } else {
            let (landing, pools) = taking.failed();
            (landing, pools, None)
        };
        self.landing = Some(landing);
        for p in pools.into_values() {
            let () = pass!(d, destroy_command_pool, d.handle, p, std::ptr::null());
        }
        out
    }
}

/// A pool for each kind of queue the program uses.
fn pools(d: &Device) -> HashMap<u32, vk::CommandPool> {
    let mut families: Vec<u32> = held(&d.families).values().copied().collect();
    families.sort_unstable();
    families.dedup();
    let make = |family: u32| {
        let info = vk::CommandPoolCreateInfo::default().flags(vk::CommandPoolCreateFlags::TRANSIENT).queue_family_index(family);
        let mut pool = vk::CommandPool::null();
        let r: vk::Result = pass!(d, create_command_pool, d.handle, &info, std::ptr::null(), &mut pool);
        (r == OK).then_some((family, pool))
    };
    families.into_iter().filter_map(make).collect()
}

/// The frame, and whether it is a whole one. Gives up when the program stops showing frames.
fn wait_for_frame(d: &Device) -> Option<(Box<Taking>, bool)> {
    let mut phase = held(&d.phase);
    let mut last = (d.frames.load(Ordering::Relaxed), Instant::now());
    loop {
        if matches!(*phase, Phase::Finished(_)) {
            break;
        }
        let frames = d.frames.load(Ordering::Relaxed);
        if frames != last.0 {
            last = (frames, Instant::now());
        }
        if d.closing() || last.1.elapsed() > PATIENCE {
            frame::finished(d);
            break;
        }
        phase = d.bell.wait_timeout(phase, STEP).unwrap_or_else(std::sync::PoisonError::into_inner).0;
    }
    match std::mem::replace(&mut *phase, Phase::Idle) {
        Phase::Finished(t) => Some((t, true)),
        Phase::Armed { taking, .. } | Phase::Taking(taking) => Some((taking, false)),
        Phase::Idle => None,
    }
}

/// Waits until the card has made a copy. False if it never will.
fn wait_for_copy(d: &Device, s: &frame::Sent) -> bool {
    let start = Instant::now();
    let mut done = false;
    while start.elapsed() < Duration::from_secs(10) {
        match s.state.load(Ordering::Acquire) {
            ON_ITS_WAY => std::thread::sleep(Duration::from_millis(1)),
            FAILED => {
                done = true;
                break;
            }
            _ => {
                let r: vk::Result = pass!(d, wait_for_fences, d.handle, 1, &s.fence, vk::TRUE, 100_000_000);
                if r == OK {
                    done = true;
                    break;
                }
                if r != vk::Result::TIMEOUT {
                    break;
                }
            }
        }
    }
    if done {
        let () = pass!(d, destroy_fence, d.handle, s.fence, std::ptr::null());
    }
    done
}
