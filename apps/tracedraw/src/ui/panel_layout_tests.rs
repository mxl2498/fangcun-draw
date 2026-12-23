//! Tests of the panel and bar layouts offered as options, each off by
//! default (#3497 #4531 #4983 #4750).

use crate::app::{App, DockerTab};
use crate::i18n::tr;
use crate::ui::effects_docker::{effects_matching, every_effect, AnyEffect};
use crate::ui::field::{bar_fraction, bar_range, set_value_bars, NumField, SPIN_W};
use tracedraw_core::ShapeKind;

/// Every text drawn by `draw` in a panel `width` wide, with where it
/// starts.
fn texts(app: &mut App, width: f32, draw: impl Fn(&mut App, &mut egui::Ui)) -> Vec<(String, egui::Pos2)> {
    let ctx = crate::theme::ui_context();
    let mut found = Vec::new();
    // The first frame lays out, the second draws in place.
    for _ in 0..2 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 2000.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| draw(app, ui));
        out.textures_delta.clear();
        fn walk(s: &egui::Shape, texts: &mut Vec<(String, egui::Pos2)>) {
            match s {
                egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.pos)),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                _ => {}
            }
        }
        found.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut found));
    }
    found
}

fn at(texts: &[(String, egui::Pos2)], s: &str) -> egui::Pos2 {
    texts
        .iter()
        .find(|(t, _)| t == s)
        .map(|(_, p)| *p)
        .unwrap_or_else(|| panic!("{s:?} not drawn in {texts:?}"))
}

fn rect_app() -> (App, tracedraw_core::ShapeId) {
    let mut app = App::headless();
    let id = app
        .new_shape(ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
            radius: 0.0,
            corners: None,
        })
        .expect("rect");
    app.select(vec![id]);
    (app, id)
}

#[test]
fn the_layout_options_are_off_by_default() {
    let s = crate::settings::Settings::default();
    assert!(!s.symbols_four_lines);
    assert!(!s.print_preview_tabs);
    assert!(!s.effects_one_list);
    assert!(!s.properties_text_everyday);
    assert!(!s.properties_compact);
    assert!(!s.propbar_names_above);
    assert!(!s.value_bars);
}

/// Symbols in four lines (#3497): the buttons go under the name, two to
/// a line; off, they stay on the name's line.
#[test]
fn symbols_in_four_lines_put_the_buttons_under_the_name() {
    let (mut app, _) = rect_app();
    app.create_symbol_from_selection();
    assert_eq!(app.doc().symbols.len(), 1);
    let name = app.doc().symbols[0].name.clone();
    let draw = |app: &mut App, ui: &mut egui::Ui| {
        crate::ui::dockers2::show(app, ui, DockerTab::Symbols);
    };
    let insert = tr("docker.insert");
    let before = texts(&mut app, 600.0, draw);
    assert!((at(&before, &insert).y - at(&before, &name).y).abs() < 6.0, "{before:?}");
    app.settings.symbols_four_lines = true;
    let after = texts(&mut app, 400.0, draw);
    let (n, i) = (at(&after, &name), at(&after, &insert));
    let (e, d) = (at(&after, &tr("docker.edit_symbol")), at(&after, &tr("docker.duplicate_symbol")));
    let r = at(&after, &tr("docker.replace_symbol"));
    assert!(i.y > n.y + 20.0, "{after:?}");
    assert!((e.y - i.y).abs() < 2.0 && e.x > i.x, "Edit beside Insert");
    assert!(d.y > i.y + 10.0 && (r.y - d.y).abs() < 2.0 && r.x > d.x, "{after:?}");
    // Nothing runs past the panel's edge.
    assert!(after.iter().all(|(_, p)| p.x < 360.0), "{after:?}");
}

/// Every effect in one list (#4983): the four families in one list,
/// sorted by name whatever the family, found by name or family.
#[test]
fn every_effect_is_in_one_list() {
    let all = every_effect();
    assert!(all.iter().any(|e| matches!(e, AnyEffect::Tool(..))));
    assert!(all.iter().any(|e| matches!(e, AnyEffect::Panel(..))));
    assert!(all.iter().any(|e| matches!(e, AnyEffect::Look(_))));
    assert!(all.iter().any(|e| matches!(e, AnyEffect::Bitmap(_))));
    let rows = effects_matching(&all, "", tr);
    assert_eq!(rows.len(), all.len());
    let names: Vec<String> = rows.iter().map(|(_, n)| n.to_lowercase()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    // A search finds a look and a bitmap effect by the same word.
    let blur = effects_matching(&all, "blur", tr);
    assert!(blur.iter().any(|(e, _)| matches!(e, AnyEffect::Look(_))), "{blur:?}");
    assert!(blur.iter().any(|(e, _)| matches!(e, AnyEffect::Bitmap(_))), "{blur:?}");
    // And a family by its name.
    let looks = effects_matching(&all, &tr("effects.family_look"), tr);
    assert!(looks.len() >= crate::ui::layer_effects::Kind::ALL.len());
}

/// An effect picked from the list goes on the selection (a look), or
/// takes up its tool; the list shows in the Effects panel only with the
/// option on.
#[test]
fn an_effect_from_the_list_goes_on_the_selection() {
    let (mut app, id) = rect_app();
    let kind = crate::ui::layer_effects::Kind::GaussianBlur;
    app.add_any_effect(AnyEffect::Look(kind));
    let shape = app.doc().shape_on_page(id).expect("shape");
    assert!(shape.effect_stack().iter().any(|(e, _)| kind.matches(e)));
    app.add_any_effect(AnyEffect::Tool(crate::tools::Tool::Contour, "effect.contour"));
    assert_eq!(app.tool, crate::tools::Tool::Contour);
    let draw = |app: &mut App, ui: &mut egui::Ui| {
        crate::ui::dockers2::show(app, ui, DockerTab::Effects);
    };
    let title = tr("effects.all_title");
    assert!(!texts(&mut app, 400.0, draw).iter().any(|(t, _)| *t == title));
    app.settings.effects_one_list = true;
    assert!(texts(&mut app, 400.0, draw).iter().any(|(t, _)| *t == title));
}

#[test]
fn value_bars_take_ranges_from_zero_up() {
    assert!(bar_range(0.0, 100.0));
    assert!(bar_range(1.0, 25.0));
    assert!(!bar_range(-360.0, 360.0));
    assert!(!bar_range(0.0, f64::INFINITY));
    assert!(!bar_range(5.0, 5.0));
    assert_eq!(bar_fraction(25.0, 0.0, 100.0), 0.25);
    assert_eq!(bar_fraction(500.0, 0.0, 100.0), 1.0);
    assert_eq!(bar_fraction(-5.0, 0.0, 100.0), 0.0);
}

/// Number boxes as value bars (#4750): the arrows at the two ends step
/// the value down and up, and a drag along the box slides it; a box
/// running both ways keeps its spin arrows.
#[test]
fn a_value_bar_steps_with_its_end_arrows_and_slides_when_dragged() {
    let ctx = crate::theme::ui_context();
    let mut v = 50.0f64;
    let mut angle = 0.0f64;
    let origin = egui::pos2(100.0, 100.0);
    set_value_bars(true);
    let mut run = |v: &mut f64, angle: &mut f64, events: Vec<egui::Event>| -> (egui::Rect, egui::Rect) {
        let mut rects = (egui::Rect::NOTHING, egui::Rect::NOTHING);
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Area::new(egui::Id::new("bars"))
                    .fixed_pos(origin)
                    .show(ui.ctx(), |ui| {
                        ui.horizontal(|ui| {
                            let a = ui.add(NumField::new(v).range(0.0..=100.0).width(100.0));
                            let b = ui.add(NumField::new(angle).range(-360.0..=360.0).width(100.0));
                            rects = (a.rect, b.rect);
                        });
                    });
            },
        );
        out.textures_delta.clear();
        rects
    };
    run(&mut v, &mut angle, Vec::new());
    let (a, b) = run(&mut v, &mut angle, Vec::new());
    let press = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut click = |v: &mut f64, angle: &mut f64, p: egui::Pos2| {
        run(v, angle, vec![egui::Event::PointerMoved(p)]);
        run(v, angle, vec![press(p, true)]);
        run(v, angle, vec![press(p, false)]);
        // Past the double-click time, so the next click is a new one.
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let left = egui::pos2(a.left() + SPIN_W / 2.0, a.center().y);
    let right = egui::pos2(a.right() - SPIN_W / 2.0, a.center().y);
    click(&mut v, &mut angle, left);
    assert_eq!(v, 49.0);
    click(&mut v, &mut angle, right);
    click(&mut v, &mut angle, right);
    assert_eq!(v, 51.0);
    // The angle box keeps its own arrows: its left end types, it steps
    // nothing.
    click(&mut v, &mut angle, egui::pos2(b.left() + SPIN_W / 2.0, b.center().y));
    assert_eq!(angle, 0.0);
    // A drag along the bar: a step every few pixels.
    let start = a.center();
    run(&mut v, &mut angle, vec![egui::Event::PointerMoved(start)]);
    run(&mut v, &mut angle, vec![press(start, true)]);
    for k in 1..=5 {
        run(
            &mut v,
            &mut angle,
            vec![egui::Event::PointerMoved(start + egui::vec2(8.0 * k as f32, 0.0))],
        );
    }
    run(&mut v, &mut angle, vec![press(start + egui::vec2(40.0, 0.0), false)]);
    set_value_bars(false);
    assert!(v > 55.0 && v <= 61.0, "{v}");
}

/// Print Preview in tabs (#4531): one section at a time, the layout
/// presets on the first.
#[test]
fn print_preview_shows_one_section_per_tab() {
    let mut app = App::headless();
    app.print_preview = Some(crate::ui::print_preview::PrintPreview::new(Default::default()));
    let draw = |app: &mut App, ui: &mut egui::Ui| {
        crate::ui::print_preview::show(app, ui);
    };
    let (prepress, preset, imposition) =
        (tr("dialog.prepress"), tr("print.layout_preset"), tr("print.imposition"));
    let has = |t: &[(String, egui::Pos2)], s: &str| t.iter().any(|(x, _)| x == s);
    let all = texts(&mut app, 1400.0, draw);
    assert!(has(&all, &prepress) && has(&all, &imposition), "{all:?}");
    app.settings.print_preview_tabs = true;
    let first = texts(&mut app, 1400.0, draw);
    assert!(has(&first, &preset) && !has(&first, &imposition), "{first:?}");
    assert!(!has(&first, &tr("dialog.separations")), "{first:?}");
    app.print_preview.as_mut().expect("preview").tab = 2;
    let third = texts(&mut app, 1400.0, draw);
    assert!(has(&third, &imposition), "{third:?}");
    assert!(!has(&third, &tr("dialog.separations")), "{third:?}");
}

/// Names above the property bar's fields (#4750): the name goes over
/// its field in the bar's height, and beside it with the option off or
/// where two fields share the height.
#[test]
fn a_bar_field_name_goes_above_its_field() {
    use crate::ui::propbar::{named, set_names_above, BAR_H};
    let ctx = crate::theme::ui_context();
    let lay = |above: bool, height: f32| -> (egui::Pos2, egui::Rect) {
        set_names_above(above);
        let mut field = egui::Rect::NOTHING;
        let mut found = Vec::new();
        for _ in 0..2 {
            let mut v = 5.0f64;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 200.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(600.0, height),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            field = named(ui, "Sides:", |ui| {
                                ui.add_sized([56.0, 23.0], NumField::new(&mut v).range(3.0..=500.0))
                            })
                            .rect;
                        },
                    );
                },
            );
            out.textures_delta.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<(String, egui::Pos2)>) {
                match s {
                    egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.pos)),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            found.clear();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut found));
        }
        set_names_above(false);
        let name = found
            .iter()
            .find(|(t, _)| t.starts_with("Sides"))
            .map(|(_, p)| *p)
            .expect("name drawn");
        (name, field)
    };
    let (name, field) = lay(false, BAR_H);
    assert!(name.x < field.left() && name.y > field.top() - 2.0, "{name:?} {field:?}");
    let (name, field) = lay(true, BAR_H);
    assert!(name.y < field.top() && name.x <= field.left() + 1.0, "{name:?} {field:?}");
    assert!(field.bottom() <= BAR_H + 0.5, "{field:?}");
    // Half the bar's height (two fields stacked): beside.
    let (name, field) = lay(true, BAR_H / 2.0);
    assert!(name.x < field.left(), "{name:?} {field:?}");
}
