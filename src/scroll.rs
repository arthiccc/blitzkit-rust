//! Scrolling: a wheel that glides, and holding the middle button to scroll anything,
//! like the Scroll Anywhere add-on for Firefox.

use eframe::egui::{self, ScrollArea, Vec2, scroll_area::ScrollAreaOutput};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct How {
    /// the page sticks to the mouse and can be thrown, instead of moving like a scrollbar
    pub grab: bool,
    pub speed: f32,
}

impl Default for How {
    fn default() -> Self {
        How { grab: false, speed: 1.0 }
    }
}

impl How {
    pub fn load(saved: Option<String>) -> How {
        let read = || {
            let s = saved?;
            let (grab, speed) = s.split_once(' ')?;
            Some(How { grab: grab == "grab", speed: speed.parse::<f32>().ok().filter(|s| s.is_finite())?.clamp(0.25, 4.0) })
        };
        read().unwrap_or_default()
    }

    pub fn saved(&self) -> String {
        format!("{} {}", if self.grab { "grab" } else { "bar" }, self.speed)
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.label("Hold the middle mouse button and move:");
        ui.radio_value(&mut self.grab, false, "Like a scrollbar").on_hover_text("Move down to go down. From top to bottom is the whole list. Let go while moving and it slides on.");
        ui.radio_value(&mut self.grab, true, "Like a phone").on_hover_text("The page sticks to the mouse. Let go while moving and it slides on.");
        ui.separator();
        ui.add(egui::Slider::new(&mut self.speed, 0.25..=4.0).step_by(0.25).suffix("x").text("Speed"));
    }
}

/// Points one notch of the wheel scrolls.
const NOTCH: f32 = 80.0;

/// Spreads every notch of the wheel over the next pictures, so they run into each other.
#[derive(Default)]
pub struct Wheel {
    left: Vec2,
    /// points a second
    vel: Vec2,
    last: f64,
    modifiers: egui::Modifiers,
}

impl Wheel {
    /// Replaces the notches in the input. True while there is more to come.
    pub fn smooth(&mut self, raw: &mut egui::RawInput, speed: f32) -> bool {
        let now = raw.time.unwrap_or(self.last + raw.predicted_dt as f64);
        let dt = ((now - self.last) as f32).clamp(0.0, 0.05);
        self.last = now;
        raw.events.retain(|e| {
            let egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, phase: egui::TouchPhase::Move, modifiers, .. } = e else { return true };
            // zooming
            if modifiers.ctrl || modifiers.command {
                return true;
            }
            for d in 0..2 {
                // the other way: turn around at once
                if delta[d] * self.left[d] < 0.0 {
                    (self.left[d], self.vel[d]) = (0.0, 0.0);
                }
                self.left[d] += delta[d] * NOTCH * speed;
            }
            self.modifiers = *modifiers;
            false
        });
        if self.left == Vec2::ZERO {
            return false;
        }
        // a spring that never swings past its end
        const PULL: f32 = 20.0;
        let mut step = Vec2::ZERO;
        let fade = (-PULL * dt).exp();
        for d in 0..2 {
            let b = PULL * self.left[d] - self.vel[d];
            let at = self.left[d] + b * dt;
            let left = at * fade;
            self.vel[d] = (PULL * at - b) * fade;
            step[d] = self.left[d] - left;
            self.left[d] = left;
        }
        if self.left.length() < 0.5 {
            step += self.left;
            (self.left, self.vel) = (Vec2::ZERO, Vec2::ZERO);
        }
        // egui takes steps this small as they are, and smooths bigger ones itself
        let parts = (step.length() / 7.0).ceil() as usize;
        for _ in 0..parts {
            raw.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: step / parts as f32,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: self.modifiers,
            });
        }
        self.left != Vec2::ZERO
    }
}

/// What the middle button holds.
#[derive(Clone, Copy, Default)]
struct Hold {
    /// the area that moves sideways and the one that moves up and down
    names: [Option<&'static str>; 2],
    /// where those should be in the next picture
    to: [Option<f32>; 2],
    pass: u64,
    held: bool,
    /// points the page moves for one of the mouse
    gain: Vec2,
    /// the fastest a slide gets: a good flick crosses the whole list, but you see it go
    top: Vec2,
    /// how fast it slides on after letting go, in points a second
    vel: Vec2,
}

/// How quickly a slide slows down. Lower goes further.
const DRAG: f32 = 1.5;

fn key() -> egui::Id {
    egui::Id::unique("middle button scrolling")
}

/// The middle button, while it is over something it can scroll.
#[derive(Clone, Copy, Default)]
struct Button {
    /// the pass that last had the mouse over such an area
    over: u64,
    pressed: bool,
    down: bool,
}

fn button() -> egui::Id {
    egui::Id::unique("middle button")
}

/// Takes the middle button out of the input over anything it scrolls. Sliders and such
/// react to every button, and would change on the way.
pub fn middle(ctx: &egui::Context, raw: &mut egui::RawInput) {
    let mut b: Button = ctx.data(|d| d.get_temp(button())).unwrap_or_default();
    b.pressed = false;
    let over = b.over + 1 >= ctx.cumulative_pass_nr() && b.over > 0;
    raw.events.retain(|e| {
        let egui::Event::PointerButton { button: egui::PointerButton::Middle, pressed, .. } = e else { return true };
        if *pressed && over {
            (b.pressed, b.down) = (true, true);
            return false;
        }
        let ours = b.down;
        b.down = false;
        !ours
    });
    b.down &= raw.focused;
    ctx.data_mut(|d| d.insert_temp(button(), b));
}

/// Call this once a frame, before anything scrolls.
pub fn begin(ctx: &egui::Context, how: How) {
    let mut h: Hold = ctx.data(|d| d.get_temp(key())).unwrap_or_default();
    let b: Button = ctx.data(|d| d.get_temp(button())).unwrap_or_default();
    ctx.input(|i| {
        if h.held && !b.down {
            h.held = false;
            let v = i.pointer.velocity();
            // letting go of a mouse that stands still isn't a throw
            h.vel = if v.length() < 40.0 { Vec2::ZERO } else { (v * h.gain).clamp(-h.top, h.top) };
        }
        if !h.held {
            if b.pressed || i.pointer.any_pressed() || i.smooth_scroll_delta() != Vec2::ZERO {
                h.vel = Vec2::ZERO;
            }
            h.vel *= (-DRAG * i.stable_dt.min(0.05)).exp();
            if h.vel.length() < 15.0 {
                h.vel = Vec2::ZERO;
            }
        }
    });
    if h.held {
        ctx.set_cursor_icon(if how.grab { egui::CursorIcon::Grabbing } else { egui::CursorIcon::AllScroll });
    } else if h.vel != Vec2::ZERO {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| {
        d.insert_temp(key(), h);
        d.insert_temp(key(), how);
    });
}

/// Shows a scroll area the middle button can scroll too. Every one needs its own name.
pub fn show<R>(ui: &mut egui::Ui, name: &'static str, area: ScrollArea, add: impl FnOnce(&mut egui::Ui) -> R) -> ScrollAreaOutput<R> {
    let out = place(ui, name, area).show(ui, add);
    drive(ui, name, &out);
    out
}

/// The same for many rows of one height.
pub fn show_rows<R>(ui: &mut egui::Ui, name: &'static str, area: ScrollArea, height: f32, count: usize, add: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>) -> R) -> ScrollAreaOutput<R> {
    let out = place(ui, name, area).show_rows(ui, height, count, add);
    drive(ui, name, &out);
    out
}

fn place(ui: &egui::Ui, name: &'static str, mut area: ScrollArea) -> ScrollArea {
    let mut h: Hold = ui.ctx().data(|d| d.get_temp(key())).unwrap_or_default();
    let mut to = [None; 2];
    for d in 0..2 {
        if h.names[d] == Some(name) {
            to[d] = h.to[d].take();
        }
    }
    if let Some(x) = to[0] {
        area = area.horizontal_scroll_offset(x);
    }
    if let Some(y) = to[1] {
        area = area.vertical_scroll_offset(y);
    }
    if to != [None; 2] {
        ui.ctx().data_mut(|d| d.insert_temp(key(), h));
    }
    area
}

/// The innermost area under the mouse that can move gets the button.
fn drive<R>(ui: &egui::Ui, name: &'static str, out: &ScrollAreaOutput<R>) {
    let room = (out.content_size - out.inner_rect.size()).max(Vec2::ZERO);
    let ctx = ui.ctx();
    let (mut h, how): (Hold, How) = ctx.data(|d| (d.get_temp(key()).unwrap_or_default(), d.get_temp(key()).unwrap_or_default()));
    let mut b: Button = ctx.data(|d| d.get_temp(button())).unwrap_or_default();
    let (at, delta, dt) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.delta(), i.stable_dt.min(0.05)));
    let pass = ctx.cumulative_pass_nr();
    let over = room.max_elem() >= 1.0 && at.is_some_and(|p| out.inner_rect.contains(p) && ctx.layer_id_at(p) == Some(ui.layer_id()));
    if over && b.over != pass {
        b.over = pass;
        ctx.data_mut(|d| d.insert_temp(button(), b));
    }
    if b.pressed && over {
        if h.pass != pass {
            h = Hold { pass, held: true, ..Default::default() };
        }
        for d in 0..2 {
            if room[d] >= 1.0 && h.names[d].is_none() {
                h.names[d] = Some(name);
            }
        }
        ctx.data_mut(|d| d.insert_temp(key(), h));
        return;
    }
    let offset = out.state.clamped_offset();
    for d in 0..2 {
        if h.names[d] != Some(name) {
            continue;
        }
        h.gain[d] = how.speed * if how.grab { -1.0 } else { out.content_size[d] / out.inner_rect.size()[d].max(1.0) };
        h.top[d] = (room[d] * DRAG * 1.2).max(2000.0);
        let step = if h.held { delta[d] * h.gain[d] } else { h.vel[d] * dt };
        if step != 0.0 {
            h.to[d] = Some((offset[d] + step).clamp(0.0, room[d]));
        }
    }
    if h.names.contains(&Some(name)) {
        ctx.data_mut(|d| d.insert_temp(key(), h));
        if h.to != [None; 2] {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notch(y: f32) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Default::default(),
        }
    }

    fn moved(raw: &egui::RawInput) -> f32 {
        raw.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum()
    }

    #[test]
    fn a_notch_glides_all_the_way() {
        let mut w = Wheel::default();
        let mut steps = vec![];
        for n in 0..60 {
            let mut raw = egui::RawInput { time: Some(1.0 + n as f64 / 60.0), events: if n == 1 { vec![notch(-1.0)] } else { vec![] }, ..Default::default() };
            let more = w.smooth(&mut raw, 1.0);
            steps.push(-moved(&raw));
            assert_eq!(more, w.left != Vec2::ZERO);
        }
        assert!((steps.iter().sum::<f32>() - NOTCH).abs() < 0.01);
        // starts and ends softly, and is over in under half a second
        let top = steps.iter().copied().fold(0.0, f32::max);
        assert!(top < NOTCH * 0.2 && steps[1] < top && steps[30..].iter().all(|s| *s == 0.0), "{steps:?}");
    }

    #[test]
    fn the_other_way_turns_around() {
        let mut w = Wheel::default();
        for (n, y) in [(1, -3.0), (2, 1.0)] {
            let mut raw = egui::RawInput { time: Some(n as f64 / 60.0), events: vec![notch(y)], ..Default::default() };
            w.smooth(&mut raw, 1.0);
        }
        assert!(w.left.y > 0.0);
    }

    /// Holds the middle button at the middle of a 200 points high list of 2000, moves
    /// 20 points down in 4 pictures, lets go, and waits. Gives the offset when let go and at the end.
    fn dragged(how: How) -> (f32, f32) {
        let ctx = egui::Context::default();
        let mut offsets = vec![];
        for n in 0..240 {
            let y = 100.0 + 5.0 * (n as f32 - 3.0).clamp(0.0, 4.0);
            let pos = egui::pos2(50.0, y);
            let mut events = vec![];
            if n <= 7 {
                events.push(egui::Event::PointerMoved(pos));
            }
            if n == 3 || n == 8 {
                events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Middle, pressed: n == 3, modifiers: Default::default() });
            }
            let mut raw = egui::RawInput {
                time: Some(n as f64 / 60.0),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0))),
                events,
                focused: true,
                ..Default::default()
            };
            middle(&ctx, &mut raw);
            assert!(raw.events.iter().all(|e| !matches!(e, egui::Event::PointerButton { .. })));
            let _ = ctx.run_ui(raw, |ui| {
                begin(ui.ctx(), how);
                let area = ScrollArea::vertical().auto_shrink(false);
                // start in the middle, so there is room both ways
                let area = if n == 0 { area.vertical_scroll_offset(900.0) } else { area };
                let out = show(ui, "test", area, |ui| ui.allocate_space(egui::vec2(50.0, 2000.0)));
                offsets.push(out.state.clamped_offset().y);
            });
        }
        (offsets[9], offsets[239])
    }

    #[test]
    fn middle_button() {
        let (bar, after) = dragged(How { grab: false, speed: 1.0 });
        // a tenth of the height is a tenth of the list, then it slides on to the bottom
        assert!((1095.0..1200.0).contains(&bar) && after == 1800.0, "{bar} {after}");
        let (grab, after) = dragged(How { grab: true, speed: 1.0 });
        // sticks to the mouse, then flies on the same way
        assert!((870.0..=880.0).contains(&grab) && after < grab - 20.0 && after > 0.0, "{grab} {after}");
    }

    #[test]
    fn remembers() {
        let how = How { grab: true, speed: 1.75 };
        assert_eq!(How::load(Some(how.saved())), how);
        assert_eq!(How::load(Some("grab NaN".into())), How::default());
        assert_eq!(How::load(None), How::default());
    }
}
