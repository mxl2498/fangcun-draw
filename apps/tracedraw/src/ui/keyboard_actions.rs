use egui::{Response, Ui, Widget};

pub(super) fn mark(ui: &Ui, response: &Response) {
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.shrink(1.0),
            3.0,
            egui::Stroke::new(2.0, ui.visuals().selection.stroke.color),
            egui::StrokeKind::Inside,
        );
    }
}

// Keep creation order (and thus Tab order) independent of the line breaks.
pub(super) fn row<const N: usize>(ui: &mut Ui, buttons: [impl Widget; N]) -> [Response; N] {
    ui.horizontal_wrapped(|ui| {
        buttons.map(|button| {
            let response = ui.add(button);
            mark(ui, &response);
            response
        })
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{vec2, Button, Context, Event, Key, Modifiers, Pos2, RawInput, Rect};

    #[test]
    fn narrow_rows_keep_keyboard_order_and_activate_once() {
        for scale in [1.0, 1.5, 2.0] {
            let ctx = Context::default();
            let frame = |key: Option<Key>, shift: bool| {
                let modifiers = Modifiers {
                    shift,
                    ..Default::default()
                };
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(360., 480.) / scale)),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                if let Some(key) = key {
                    for pressed in [true, false] {
                        input.events.push(Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers,
                        });
                    }
                }
                let mut state = ([false; 4], [false; 4]);
                let mut out = ctx.run_ui(input, |ui| {
                    let bounds = ui.max_rect();
                    let buttons = ["Brief", "Table", "Open", "Resume"]
                        .map(|text| Button::new(text).min_size(vec2(116., 34.)));
                    let responses = row(ui, buttons);
                    assert!(responses.iter().all(|r| bounds.contains_rect(r.rect)));
                    assert!(responses[3].rect.top() > responses[0].rect.top());
                    state = (
                        responses.each_ref().map(Response::has_focus),
                        responses.each_ref().map(Response::clicked),
                    );
                });
                out.textures_delta.clear();
                assert_eq!(out.pixels_per_point, scale);
                state
            };
            frame(None, false);
            for index in 0..4 {
                let state = frame(Some(Key::Tab), false);
                assert_eq!(state.0, std::array::from_fn(|i| i == index));
                assert_eq!(state.1, [false; 4]);
            }
            frame(Some(Key::Tab), true);
            assert_eq!(frame(None, false).0, [false, false, true, false]);
            assert_eq!(
                frame(Some(Key::Enter), false).1,
                [false, false, true, false]
            );
            assert_eq!(frame(None, false).1, [false; 4]);
            assert_eq!(frame(Some(Key::Escape), false).1, [false; 4]);
        }
    }
}
