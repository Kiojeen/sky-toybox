//! Making the figure in the background: the solid first, then the slow checks on it. Changes
//! that keep the body are quick and follow the hand; the others wait until it lets go.

use super::gpu::{Marks, PieceMesh};
use crate::core::Cx;
use crate::core::jobs::{Job, take};
use sky_data::game::Progress;
use sky_exchange::scene::ExportSceneData;
use sky_print::{CheckSettings, Figure, PrintSettings, Printer, Report, check};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A change must rest this long before the slow part starts.
const REST: Duration = Duration::from_millis(220);

/// What a figure was made from.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    subject: u64,
    settings: PrintSettings,
}

struct Done {
    figure: Figure,
    report: Report,
    pieces: Vec<PieceMesh>,
}

/// The figure on the plate.
pub struct Made {
    pub figure: Arc<Figure>,
    pub pieces: Vec<PieceMesh>,
    /// Without walls and islands until the full check is done.
    pub report: Report,
    /// The walls and islands are in.
    pub checked: bool,
    /// Raised whenever the meshes or their marks change.
    pub version: u64,
    /// What it was made with.
    pub settings: PrintSettings,
}

#[derive(Default)]
pub struct Press {
    /// Keeps the solid body between runs. Only one job has it at a time.
    printer: Arc<Mutex<Printer>>,
    job: Option<(Ask, CheckSettings, Job<Done>)>,
    checking: Option<(CheckSettings, Job<(Report, Vec<Marks>)>)>,
    /// What `made` shows, and what was asked for last.
    built: Option<(Ask, CheckSettings)>,
    asked: Option<(Ask, Instant)>,
    failed: Option<Ask>,
    versions: u64,
    pub made: Option<Made>,
    pub error: Option<String>,
}

impl Press {
    /// Progress of the work under way: what it is and how far.
    pub fn busy(&self) -> Option<(String, Arc<Progress>)> {
        self.job.as_ref().map(|(.., j)| {
            let stage = j.progress.stage();
            (if stage.is_empty() { j.label.clone() } else { stage }, j.progress.clone())
        })
    }

    pub fn is_checking(&self) -> bool {
        self.checking.is_some()
    }

    /// The figure shown is the one the settings describe.
    pub fn is_current(&self) -> bool {
        self.job.is_none() && self.made.is_some() && self.asked.as_ref().map(|a| &a.0) == self.built.as_ref().map(|b| &b.0)
    }

    pub fn clear(&mut self) {
        *self = Self { versions: self.versions, ..Self::default() };
    }

    /// Starts again after a failure.
    pub fn retry(&mut self) {
        (self.failed, self.error) = (None, None);
    }

    pub fn follow(&mut self, cx: &mut Cx, scene: &Arc<ExportSceneData>, subject: u64, settings: &PrintSettings, limits: &CheckSettings) {
        self.collect(cx);
        let ask = Ask { subject, settings: settings.clone() };
        if self.asked.as_ref().is_none_or(|a| a.0 != ask) {
            self.asked = Some((ask.clone(), Instant::now()));
        }
        let built = self.built.as_ref().map(|b| &b.0);
        if let Some((running, _, job)) = &self.job {
            // Its result would be thrown away.
            if *running != ask {
                job.cancel();
            }
            return;
        }
        if built == Some(&ask) {
            self.follow_checks(cx, limits);
            return;
        }
        if self.failed.as_ref() == Some(&ask) {
            return;
        }
        let quick = built.is_some_and(|b| b.subject == subject && b.settings.same_body(settings));
        if !quick && built.is_some() {
            let since = self.asked.as_ref().map_or(REST, |a| a.1.elapsed());
            if cx.ctx.input(|i| i.pointer.any_down()) || since < REST {
                cx.ctx.request_repaint_after(REST.saturating_sub(since).max(Duration::from_millis(16)));
                return;
            }
        }
        self.checking = None;
        let (printer, scene, gpu) = (self.printer.clone(), scene.clone(), cx.gpu.clone());
        let (settings, quick_limits) = (settings.clone(), CheckSettings { quick: true, ..limits.clone() });
        let min_wall = limits.min_wall;
        let job = Job::start(cx.jobs, cx.ctx, "Making the figure", move |p| {
            let mut printer = printer.lock().unwrap_or_else(|e| e.into_inner());
            let figure = printer.build(&scene, &settings, p)?;
            let report = check(&figure, &quick_limits, p)?;
            let pieces = figure.pieces.iter().zip(&report.pieces).map(|(x, r)| PieceMesh::new(&gpu, &x.mesh, Marks::new(&gpu, &x.mesh, r, min_wall))).collect();
            Ok(Done { figure, report, pieces })
        });
        self.job = Some((ask, limits.clone(), job));
    }

    fn collect(&mut self, cx: &mut Cx) {
        if let Some((.., job)) = &self.job
            && let Some(done) = job.poll()
        {
            let cancelled = job.progress.is_cancelled();
            let Some((ask, _, _)) = self.job.take() else { return };
            match done {
                Ok(d) => {
                    self.versions += 1;
                    self.made = Some(Made {
                        figure: Arc::new(d.figure),
                        pieces: d.pieces,
                        report: d.report,
                        checked: false,
                        version: self.versions,
                        settings: ask.settings.clone(),
                    });
                    // The quick check stands in until the full one is asked for.
                    self.built = Some((ask, CheckSettings { quick: true, ..CheckSettings::default() }));
                    self.error = None;
                }
                Err(_) if cancelled => {}
                Err(e) => {
                    self.error = Some(format!("{e:#}"));
                    self.failed = Some(ask);
                }
            }
            cx.ctx.request_repaint();
        }
        let mut checking = None;
        std::mem::swap(&mut checking, &mut self.checking);
        if let Some((limits, job)) = checking {
            let mut slot = Some(job);
            match take(&mut slot) {
                Some(Ok((report, marks))) => {
                    if let (Some(m), Some(b)) = (&mut self.made, &mut self.built) {
                        self.versions += 1;
                        m.pieces.iter_mut().zip(marks).for_each(|(p, k)| p.mark(k));
                        (m.report, m.checked, m.version, b.1) = (report, true, self.versions, limits);
                    }
                }
                Some(Err(e)) => cx.notes.error(format!("The checks failed: {e:#}")),
                None => self.checking = slot.map(|j| (limits, j)),
            }
        }
    }

    /// Checks walls and islands once the figure rests, and again when a limit changes.
    fn follow_checks(&mut self, cx: &mut Cx, limits: &CheckSettings) {
        let Some((_, done)) = &self.built else { return };
        let Some(made) = &self.made else { return };
        if done == limits || self.checking.as_ref().is_some_and(|c| c.0 == *limits) || cx.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let (figure, gpu, l) = (made.figure.clone(), cx.gpu.clone(), limits.clone());
        let job = Job::start(cx.jobs, cx.ctx, "Checking the figure", move |p| {
            let report = check(&figure, &l, p)?;
            let marks = figure.pieces.iter().zip(&report.pieces).map(|(x, r)| Marks::new(&gpu, &x.mesh, r, l.min_wall)).collect();
            Ok((report, marks))
        });
        self.checking = Some((limits.clone(), job));
    }
}
