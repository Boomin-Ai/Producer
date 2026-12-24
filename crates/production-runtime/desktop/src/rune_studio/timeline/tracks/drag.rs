//! One horizontal drag clock for clips, trim handles, show blocks and notes.
//! Rune keeps data on the captured pointer across layout and repeat events.
//! Keep the original viewport there, never accumulate rounded deltas.
use super::*;

pub(super) fn begin(d: &mut rune::Drag, view: View, tx: &mut Tx) {
    if d.phase == Phase::Down {
        d.data = view.first as f32;
        tx.focus("sequence", false);
    }
}
pub(super) fn edge(p: f32, size: f32) -> f32 {
    let band = (size * 0.2).min(22.);
    (p - p.clamp(band, size - band)).clamp(-14., 14.)
}
pub(super) fn travel(
    ui: &mut Ui,
    view: View,
    d: &rune::Drag,
    tx: &mut Tx,
    anchor: f64,
    grab: bool,
) -> f64 {
    let first = f64::from(d.data);
    if d.cancelled() {
        ui.first = first;
        return 0.;
    }
    if d.phase == Phase::Down {
        ui.first = view.first;
        return 0.;
    }
    if d.phase != Phase::Up && d.dx.abs() >= 3. {
        let origin = ((anchor - first) / view.span) as f32 * view.width;
        let px = if grab {
            origin.max(0.) + d.start_x
        } else {
            origin
        };
        let next = (ui.first + view.delta(edge(px + d.dx, view.width)))
            .clamp(0., pan_limit(view.end, view.span));
        if next != ui.first {
            ui.first = next;
            tx.drag_repeat_after(Duration::from_millis(30));
        }
    }
    view.delta(d.dx) + ui.first - first
}
pub(super) fn snap(s: &Studio, view: View, frame: u64) -> u64 {
    if s.nle.ui.free {
        frame
    } else {
        nearest_except(
            &s.nle.edit,
            frame,
            s.nle.position,
            view.delta(5.).round() as u64,
            |_| false,
        )
    }
}
