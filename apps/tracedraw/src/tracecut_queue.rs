//! TraceCut > Cut Queue (#5236): jobs lined up for the cutting plotter,
//! each the selection as it was when it was added, with the material it
//! goes on and how many copies; sent one at a time (a pause to load the
//! next material between them) or all together, in the order of the list.
//!
//! The jobs are cut with the Plotter Output's settings (its current
//! preset: knife offset, overcut, passes, where the job goes) and three of
//! the queue's own, which shape how the knife moves: Smooth curves
//! (curves cut in finer steps so the motors run on evenly), the turn from
//! which a corner gets a compensation arc so the blade turns on the spot,
//! and a slower speed for those corners. See docs/behavior/tracecut.md.

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::tracecut_cut::PlotterSettings;
use crate::tracecut_nest::Report;
use serde::{Deserialize, Serialize};
use tracedraw_core::geometry::{Affine, BezPath, Shape, Vec2};
use tracedraw_tracecut::cut::hpgl::{self, Plot, Profile};

/// The most copies of one job.
pub const MAX_COPIES: u32 = 100;

/// The Cut Queue's own settings (kept as its presets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueSettings {
    /// Curves cut in finer steps, for an even motion.
    pub smooth_curves: bool,
    /// Turns sharper than this get a compensation arc (degrees).
    pub corner_limit: f64,
    /// The speed for those corners (the plotter's units, as the speed of
    /// Plotter Output); 0: the same speed.
    pub corner_velocity: f64,
    /// Send one job at a time, so the next material can be loaded.
    pub pause_between: bool,
    /// The copies of the jobs a send carries are laid out side by side
    /// in rows across the media, as one job (#5419); off, each copy is
    /// cut where the job lies, one after the other.
    pub nest: bool,
    /// The width of the media the rows fill (mm).
    pub media_width: f64,
    /// The space between the copies (mm).
    pub nest_gap: f64,
}

impl Default for QueueSettings {
    fn default() -> Self {
        QueueSettings {
            smooth_curves: true,
            corner_limit: 15.0,
            corner_velocity: 0.0,
            pause_between: true,
            nest: false,
            media_width: 600.0,
            nest_gap: 5.0,
        }
    }
}

impl QueueSettings {
    /// `base` with the queue's way of moving the knife.
    pub fn profile(&self, base: &Profile) -> Profile {
        let limit = if self.corner_limit.is_finite() {
            self.corner_limit.clamp(0.0, 180.0)
        } else {
            base.corner_limit
        };
        let corner = if self.corner_velocity.is_finite() {
            self.corner_velocity.max(0.0)
        } else {
            0.0
        };
        Profile {
            smooth_curves: self.smooth_curves,
            corner_limit: limit,
            corner_velocity: corner,
            ..base.clone()
        }
    }
}

/// A job in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueJob {
    pub name: String,
    /// What it is cut on (a note for the pause before it).
    pub material: String,
    pub copies: u32,
    pub plot: Plot,
    /// The cuts of the job in the order they are cut, and how the knife
    /// cuts them: what a nested send lays out again (#5419).
    pub cuts: Vec<BezPath>,
    pub profile: Profile,
    /// Sent to the plotter (or saved) already.
    pub sent: bool,
}

/// Where each copy goes when copies are nested (#5419): `sizes` holds
/// each job's size across the media, along it and its copies; the copies
/// fill rows across `across`, `gap` apart, in the order of the jobs, a new
/// row starting where the next copy would pass the media's edge (a copy
/// wider than the media takes a row of its own). Each place is (job,
/// offset across, offset along).
pub fn nest_rows(sizes: &[(f64, f64, u32)], across: f64, gap: f64) -> Vec<(usize, f64, f64)> {
    let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
    let across = if across.is_finite() && across > 0.0 {
        across
    } else {
        f64::INFINITY
    };
    let mut out = Vec::new();
    let (mut x, mut y, mut row) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (job, &(w, h, copies)) in sizes.iter().enumerate() {
        let (w, h) = (w.max(0.0), h.max(0.0));
        for _ in 0..copies.clamp(1, MAX_COPIES) {
            if x > 0.0 && x + w > across {
                y += row + gap;
                x = 0.0;
                row = 0.0;
            }
            out.push((job, x, y));
            x += w + gap;
            row = row.max(h);
        }
    }
    out
}

impl QueueJob {
    /// The commands of the job, its copies one after the other.
    pub fn text(&self) -> String {
        self.plot.text.repeat(self.copies.clamp(1, MAX_COPIES) as usize)
    }
}

impl App {
    /// Add the selection as a job cut with `plotter` and the queue's
    /// settings `q`; false (the status line says why) when it has nothing
    /// to cut.
    pub fn tracecut_queue_add(&mut self, plotter: &PlotterSettings, q: &QueueSettings) -> bool {
        let mut s = plotter.clone();
        s.profile = q.profile(&plotter.profile);
        let job = self.tracecut_job(&s);
        if job.plot.outlines == 0 {
            self.status = tr("tracecut.queue_nothing");
            return false;
        }
        let named = self
            .selection
            .first()
            .and_then(|id| self.doc().find_shape(*id))
            .and_then(|s| s.name.clone())
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());
        let name = named.unwrap_or_else(|| {
            trf(
                "tracecut.queue_job_n",
                &[("n", &(self.cut_queue.len() + 1).to_string())],
            )
        });
        self.cut_queue.push(QueueJob {
            name,
            material: String::new(),
            copies: 1,
            plot: job.plot,
            cuts: job.cuts,
            profile: s.profile.clone(),
            sent: false,
        });
        true
    }

    /// The jobs not sent yet, in the order of the list.
    pub fn tracecut_queue_pending(&self) -> Vec<usize> {
        (0..self.cut_queue.len())
            .filter(|i| !self.cut_queue[*i].sent)
            .collect()
    }

    /// The commands the next send carries: the next job alone with
    /// `pause_between`, else every job not sent yet; with the jobs it
    /// covers.
    pub fn tracecut_queue_next(&self, q: &QueueSettings) -> (String, Vec<usize>) {
        let mut take = self.tracecut_queue_pending();
        if q.pause_between {
            take.truncate(1);
        }
        let text = if q.nest {
            self.tracecut_queue_nested(&take, q).text
        } else {
            take.iter().map(|i| self.cut_queue[*i].text()).collect()
        };
        (text, take)
    }

    /// The jobs `take`, every copy, laid out in rows across the media
    /// ([`nest_rows`]) and cut as one job with the first one's knife
    /// settings (#5419). The media's width runs along the plotter's
    /// first axis, which a rotated job turns: its rows then run down
    /// the drawing.
    pub fn tracecut_queue_nested(&self, take: &[usize], q: &QueueSettings) -> Plot {
        let jobs: Vec<&QueueJob> = take.iter().filter_map(|i| self.cut_queue.get(*i)).collect();
        let Some(first) = jobs.first() else {
            return Plot::default();
        };
        let profile = first.profile.clone();
        let turned = profile.rotate;
        let boxes: Vec<Option<tracedraw_core::geometry::Rect>> = jobs
            .iter()
            .map(|j| {
                j.cuts
                    .iter()
                    .map(|c| c.bounding_box())
                    .reduce(|a, b| a.union(b))
            })
            .collect();
        let sizes: Vec<(f64, f64, u32)> = jobs
            .iter()
            .zip(&boxes)
            .map(|(j, b)| {
                let (w, h) = b.map_or((0.0, 0.0), |b| (b.width(), b.height()));
                let (across, along) = if turned { (h, w) } else { (w, h) };
                (across, along, j.copies)
            })
            .collect();
        let mut cuts = Vec::new();
        for (job, a, b) in nest_rows(&sizes, q.media_width, q.nest_gap) {
            let Some(bx) = boxes[job] else {
                continue;
            };
            let (dx, dy) = if turned { (b, a) } else { (a, b) };
            let to = Affine::translate(Vec2::new(dx - bx.x0, dy - bx.y0));
            cuts.extend(jobs[job].cuts.iter().map(|c| to * c.clone()));
        }
        hpgl::plot(&cuts, &profile)
    }

    /// Send (or save) the next part of the queue to where `plotter` sends
    /// its jobs, and mark it sent. The number of jobs sent.
    pub fn tracecut_queue_send(
        &mut self,
        plotter: &PlotterSettings,
        q: &QueueSettings,
        ctx: Option<egui::Context>,
    ) -> usize {
        let (text, take) = self.tracecut_queue_next(q);
        if take.is_empty() {
            self.status = tr("tracecut.queue_empty");
            return 0;
        }
        let plot = Plot {
            text,
            ..Default::default()
        };
        self.tracecut_output(plotter, &plot, ctx);
        for i in &take {
            if let Some(j) = self.cut_queue.get_mut(*i) {
                j.sent = true;
            }
        }
        take.len()
    }

    /// Move job `i` up (`up`) or down the list.
    pub fn tracecut_queue_move(&mut self, i: usize, up: bool) {
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        if let Some(j) = j.filter(|j| *j < self.cut_queue.len() && i < self.cut_queue.len()) {
            self.cut_queue.swap(i, j);
        }
    }

    /// What the queue holds, for the window: a line for all of it, then
    /// a line for the job the next send starts with and its material.
    pub fn tracecut_queue_report(&self) -> Report {
        let pending = self.tracecut_queue_pending();
        let metres: f64 = pending
            .iter()
            .map(|i| {
                let j = &self.cut_queue[*i];
                j.plot.cut_length * f64::from(j.copies.clamp(1, MAX_COPIES)) / 1000.0
            })
            .sum();
        let mut lines = vec![trf(
            "tracecut.queue_summary",
            &[
                ("n", &self.cut_queue.len().to_string()),
                ("left", &pending.len().to_string()),
                ("m", &format!("{metres:.2}")),
            ],
        )];
        if let Some(j) = pending.first().and_then(|i| self.cut_queue.get(*i)) {
            let material = if j.material.trim().is_empty() {
                tr("tracecut.queue_any_material")
            } else {
                j.material.trim().to_string()
            };
            lines.push(trf(
                "tracecut.queue_next_job",
                &[("name", &j.name), ("material", &material)],
            ));
        }
        Report { lines }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::ShapeKind;

    fn square(app: &mut App, x: f64) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(x, 10.0, x + 20.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("rect")
    }

    /// #5236: jobs join the queue from the selection, keep their place
    /// and copies, and go one at a time with a pause between them (or all
    /// together), each marked sent; the knife moves as the queue says.
    #[test]
    fn jobs_wait_in_the_queue_and_go_in_order() {
        let mut app = App::headless();
        let a = square(&mut app, 10.0);
        let b = square(&mut app, 60.0);
        let plotter = PlotterSettings {
            profile: Profile {
                velocity: 40.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let q = QueueSettings {
            corner_velocity: 10.0,
            ..Default::default()
        };
        app.select(Vec::new());
        assert!(!app.tracecut_queue_add(&plotter, &q), "nothing selected");
        app.select(vec![a]);
        assert!(app.tracecut_queue_add(&plotter, &q));
        app.select(vec![b]);
        assert!(app.tracecut_queue_add(&plotter, &q));
        assert_eq!(app.cut_queue.len(), 2);
        assert_eq!(app.cut_queue[1].name, trf("tracecut.queue_job_n", &[("n", "2")]));
        // The corners of the squares are cut slower.
        assert!(app.cut_queue[0].plot.text.contains("VS10;"));
        app.cut_queue[1].copies = 3;
        app.cut_queue[1].material = "Vinyl".into();
        app.tracecut_queue_move(1, true);
        assert_eq!(app.cut_queue[0].copies, 3);
        // One job at a time: the first of the list, three copies.
        let (text, take) = app.tracecut_queue_next(&q);
        assert_eq!(take, vec![0]);
        assert_eq!(text.matches("IN;").count(), 3);
        let report = app.tracecut_queue_report();
        assert!(report.lines[1].contains("Vinyl"), "{:?}", report.lines);
        // Sent: to a file here, so it is marked and the next one is up.
        app.cut_queue[0].sent = true;
        let (_, take) = app.tracecut_queue_next(&q);
        assert_eq!(take, vec![1]);
        // Without the pause every job not sent goes at once.
        app.cut_queue[0].sent = false;
        let all = QueueSettings {
            pause_between: false,
            ..q
        };
        let (text, take) = app.tracecut_queue_next(&all);
        assert_eq!(take, vec![0, 1]);
        assert_eq!(text.matches("IN;").count(), 4);
    }

    /// #5419: copies fill rows across the media in the order of the
    /// jobs, a new row where the next would pass the edge.
    #[test]
    fn nested_copies_fill_rows_across_the_media() {
        let places = nest_rows(&[(20.0, 10.0, 3), (30.0, 25.0, 1)], 75.0, 5.0);
        assert_eq!(
            places,
            vec![(0, 0.0, 0.0), (0, 25.0, 0.0), (0, 50.0, 0.0), (1, 0.0, 15.0)]
        );
        // A copy wider than the media takes a row of its own.
        let wide = nest_rows(&[(100.0, 10.0, 2)], 50.0, 0.0);
        assert_eq!(wide, vec![(0, 0.0, 0.0), (0, 0.0, 10.0)]);
    }

    /// #5419: a nested send cuts every copy of the jobs once, side by
    /// side within the media's width, as one job.
    #[test]
    fn a_nested_send_lays_the_copies_side_by_side_as_one_job() {
        let mut app = App::headless();
        let a = square(&mut app, 10.0);
        let b = square(&mut app, 60.0);
        let plotter = PlotterSettings::default();
        let q = QueueSettings {
            pause_between: false,
            nest: true,
            media_width: 70.0,
            nest_gap: 5.0,
            ..Default::default()
        };
        app.select(vec![a]);
        assert!(app.tracecut_queue_add(&plotter, &q));
        app.select(vec![b]);
        assert!(app.tracecut_queue_add(&plotter, &q));
        app.cut_queue[0].copies = 3;
        let (text, take) = app.tracecut_queue_next(&q);
        assert_eq!(take, vec![0, 1]);
        assert_eq!(text.matches("IN;").count(), 1, "one job");
        let plot = app.tracecut_queue_nested(&take, &q);
        assert_eq!(plot.outlines, 4, "every copy cut once");
        // Three squares of 20 mm with 5 mm between them fill a row of
        // 70 mm; the fourth starts the next row.
        assert!((plot.width - 70.0).abs() < 0.5, "{}", plot.width);
        assert!((plot.height - 45.0).abs() < 0.5, "{}", plot.height);
    }

    #[test]
    fn the_queue_settings_shape_the_profile() {
        let base = Profile::default();
        let p = QueueSettings {
            smooth_curves: true,
            corner_limit: f64::NAN,
            corner_velocity: -3.0,
            pause_between: true,
            ..Default::default()
        }
        .profile(&base);
        assert!(p.smooth_curves);
        assert_eq!(p.corner_limit, base.corner_limit);
        assert_eq!(p.corner_velocity, 0.0);
        assert_eq!(p.knife_offset, base.knife_offset);
    }
}
