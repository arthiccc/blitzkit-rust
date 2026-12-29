//! How fast a tank picks up speed.
//!
//! Power, weight, top speed and terrain resistance come from the game files. How much
//! a tank is held back by rolling isn't in them: 7% of its weight, times the terrain
//! resistance, is what community tools count with.

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::data::Stats;

pub const GROUNDS: [&str; 3] = ["Hard", "Medium", "Soft"];
const ROLLING: f64 = 0.07;
/// seconds between two points of a run
const STEP: f64 = 0.1;
const LONGEST: f64 = 60.0;

/// From standing still, on one kind of ground.
pub struct Run {
    /// km/h, every `STEP` seconds
    speeds: Vec<f64>,
    /// the fastest it gets
    pub top: f64,
}

impl Run {
    pub fn of(s: &Stats, ground: usize) -> Run {
        Run::new(s.power, s.weight_t, s.terrain[ground], s.speed_forward)
    }

    fn new(horsepower: f64, tonnes: f64, resistance: f64, limit: f64) -> Run {
        let push = horsepower * 735.499 / (tonnes * 1000.0).max(1.0);
        let drag = ROLLING * 9.81 * resistance;
        let top = (push / drag.max(1e-6) * 3.6).min(limit);
        let (mut speeds, mut v) = (vec![0.0], 0.0f64);
        while (speeds.len() as f64) * STEP <= LONGEST {
            for _ in 0..100 {
                v = (v + (push / v.max(0.05) - drag) * STEP / 100.0).clamp(0.0, top / 3.6);
            }
            speeds.push(v * 3.6);
        }
        Run { speeds, top }
    }

    /// Seconds until it does `kmh`.
    pub fn time_to(&self, kmh: f64) -> Option<f64> {
        let n = self.speeds.iter().position(|v| *v >= kmh)?;
        let Some(before) = n.checked_sub(1).map(|b| self.speeds[b]) else { return Some(0.0) };
        Some((n as f64 - 1.0 + (kmh - before) / (self.speeds[n] - before).max(1e-9)) * STEP)
    }

    /// Seconds until it's as good as at its top. The last bit takes forever when the
    /// ground is what holds it back.
    pub fn time_to_top(&self) -> Option<f64> {
        self.time_to(self.top - 0.5)
    }

    fn at(&self, t: f64) -> f64 {
        self.speeds[((t / STEP).round() as usize).min(self.speeds.len() - 1)]
    }
}

fn seconds(t: Option<f64>) -> String {
    t.map_or("-".into(), |t| format!("{t:.1} s"))
}

/// The graph, with the speeds under the mouse.
pub fn graph(ui: &mut Ui, lines: &[(&str, Color32, &Run)], size: egui::Vec2) {
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 6.0, Color32::from_rgb(24, 28, 34));
    let plot = egui::Rect::from_min_max(rect.min + vec2(34.0, 12.0), rect.max - vec2(12.0, 22.0));
    let top = lines.iter().map(|l| l.2.top).fold(10.0, f64::max) * 1.08;
    let settled = lines.iter().filter_map(|l| l.2.time_to_top()).fold(5.0, f64::max);
    let end = (settled * 1.15).clamp(8.0, LONGEST);
    let at = |t: f64, v: f64| pos2(plot.left() + (t / end) as f32 * plot.width(), plot.bottom() - (v / top) as f32 * plot.height());
    let (faint, small) = (Stroke::new(1.0, Color32::from_white_alpha(16)), FontId::proportional(11.0));
    let weak = Color32::from_gray(140);
    for v in (0..=(top as usize)).step_by(if top > 45.0 { 20 } else { 10 }) {
        let y = at(0.0, v as f64).y;
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], faint);
        p.text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, v.to_string(), small.clone(), weak);
    }
    for t in (0..=(end as usize)).step_by(if end > 30.0 { 10 } else if end > 12.0 { 5 } else { 2 }) {
        p.text(pos2(at(t as f64, 0.0).x, plot.bottom() + 5.0), Align2::CENTER_TOP, format!("{t} s"), small.clone(), weak);
    }
    p.text(rect.min + vec2(38.0, 4.0), Align2::LEFT_TOP, "km/h", small.clone(), weak);
    for (_, color, run) in lines {
        let points = run.speeds.iter().enumerate().map(|(n, v)| at(n as f64 * STEP, *v)).take_while(|q| q.x <= plot.right() + 2.0).collect();
        p.add(egui::Shape::line(points, Stroke::new(2.0, *color)));
    }
    let Some(q) = r.hover_pos().filter(|q| plot.x_range().contains(q.x)) else { return };
    let t = ((q.x - plot.left()) / plot.width()) as f64 * end;
    p.line_segment([pos2(q.x, plot.top()), pos2(q.x, plot.bottom())], Stroke::new(1.0, Color32::from_white_alpha(70)));
    let mut job = egui::text::LayoutJob::default();
    let format = |c| egui::TextFormat::simple(FontId::proportional(12.0), c);
    job.append(&format!("after {t:.1} s"), 0.0, format(Color32::WHITE));
    for (name, color, run) in lines {
        p.circle_filled(at(t, run.at(t)), 3.5, *color);
        job.append(&format!("\n{name}  {:.0} km/h", run.at(t)), 0.0, format(*color));
    }
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let x = if q.x + g.size().x + 24.0 > rect.right() { q.x - g.size().x - 14.0 } else { q.x + 14.0 };
    let min = pos2(x, plot.bottom() - g.size().y - 12.0);
    p.rect_filled(egui::Rect::from_min_size(min, g.size()).expand(5.0), 4.0, Color32::from_black_alpha(215));
    p.galley(min, g, Color32::WHITE);
}

/// The speed the short times are given to: one this tank gets past.
pub fn mark(top: f64) -> f64 {
    if top > 32.0 { 30.0 } else if top > 21.0 { 20.0 } else { 10.0 }
}

/// Graph and times for one tank on all three grounds.
pub fn show(ui: &mut Ui, s: &Stats) {
    const COLORS: [Color32; 3] = [Color32::from_rgb(110, 180, 255), Color32::from_rgb(255, 190, 60), Color32::from_rgb(200, 140, 100)];
    ui.label(RichText::new("HOW FAST IT PICKS UP SPEED").size(12.0).strong().color(Color32::WHITE));
    let runs = [0, 1, 2].map(|g| Run::of(s, g));
    let wide = ui.available_width() >= 700.0;
    let width = if wide { 400.0 } else { ui.available_width().min(400.0) };
    let mark = mark(s.speed_forward);
    let both = |ui: &mut Ui| {
        let lines: Vec<_> = (0..3).map(|g| (GROUNDS[g], COLORS[g], &runs[g])).collect();
        graph(ui, &lines, vec2(width, 180.0));
        ui.add_space(12.0);
        ui.vertical(|ui| {
            egui::Grid::new("speeding up").spacing([20.0, 6.0]).show(ui, |ui| {
                for h in ["Ground".to_string(), format!("To {mark:.0} km/h"), "To its fastest".into(), "Fastest".into()] {
                    ui.label(RichText::new(h).weak());
                }
                ui.end_row();
                for (g, run) in runs.iter().enumerate() {
                    ui.colored_label(COLORS[g], GROUNDS[g]);
                    ui.label(seconds(run.time_to(mark)));
                    ui.label(seconds(run.time_to_top()));
                    ui.label(format!("{:.0} km/h", run.top));
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new("From standing still, on flat ground, driving straight.").weak().small());
            ui.label(RichText::new("An estimate: how much rolling slows a tank isn't in the game files.").weak().small());
        });
    };
    if wide { ui.horizontal_top(both) } else { ui.vertical(both) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_is7() {
        // other tools: 6.1 and 14.9 s on hard ground, 39 km/h at most on medium, 31 on soft
        let [hard, medium, soft] = [0.96, 1.29, 1.63].map(|r| Run::new(940.0, 71.99, r, 40.0));
        assert!((hard.time_to(30.0).unwrap() - 6.1).abs() < 0.1);
        assert!((hard.time_to(39.99).unwrap() - 14.9).abs() < 0.2);
        assert!((medium.time_to(30.0).unwrap() - 8.6).abs() < 0.15);
        assert_eq!([hard.top.round(), medium.top.round(), soft.top.round()], [40.0, 39.0, 31.0]);
        assert_eq!(soft.time_to(35.0), None);
        assert!(soft.time_to_top().is_some());
    }

    #[test]
    fn nothing_to_go_on() {
        let r = Run::new(0.0, 0.0, 0.0, 0.0);
        assert!(r.speeds.iter().all(|v| *v == 0.0));
    }
}
