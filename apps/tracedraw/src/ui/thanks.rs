//! Special thanks: the ten people who helped TraceDraw the most with
//! their reports, tests, code and videos. Their GitHub names show in a
//! card on the Welcome Screen's Get Started page once (the first start
//! that has it, until the card is closed or the program quits) and stay
//! in Help > About for good. See docs/behavior/about-and-startup.md.

use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use egui::{Color32, RichText, Ui};

/// The GitHub names thanked, in the order they are shown.
pub const NAMES: [&str; 10] = [
    "archit995sipah-ai",
    "ratmanz0000",
    "muhammadawais052400",
    "HywelHarris",
    "2CLC",
    "miraimelodyrecords",
    "tommywestbrook49",
    "johnreactor",
    "CorelnaVeia",
    "corelsnake",
];

/// The GitHub page of `name`.
pub fn profile_url(name: &str) -> String {
    format!("https://github.com/{name}")
}

/// The id under which this session remembers whether the card shows.
fn open_id() -> egui::Id {
    egui::Id::new("welcome_thanks_card_open")
}

/// Whether the card shows in this session: on a start where it was
/// never shown, until it is closed.
pub fn card_open(app: &App, ctx: &egui::Context) -> bool {
    if let Some(open) = ctx.data(|d| d.get_temp::<bool>(open_id())) {
        return open;
    }
    let open = !app.settings.thanks_card_seen;
    ctx.data_mut(|d| d.insert_temp(open_id(), open));
    open
}

/// The least height the card needs below the buttons to be shown; on a
/// shorter window it waits for a start with room, and About has the names.
const MIN_ROOM: f32 = 90.0;

/// The card's outer width: the Get Started buttons' width.
const CARD_WIDTH: f32 = 240.0;

/// Close the card for this session (it does not come back later either).
pub fn close_card(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(open_id(), false));
}

/// The names as links to their GitHub pages, wrapped to the width;
/// returns the page clicked.
fn name_links(ui: &mut Ui, size: f32) -> Option<String> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for name in NAMES {
            let url = profile_url(name);
            if ui
                .link(RichText::new(format!("@{name}")).size(size))
                .on_hover_text(&url)
                .clicked()
            {
                clicked = Some(url);
            }
        }
    });
    clicked
}

/// The Special thanks card under the Get Started buttons, while it is
/// open: a star, the title, a short thank-you, the names and a cross
/// that closes it. Nothing moves and nothing waits for it.
pub fn welcome_card(app: &mut App, ui: &mut Ui) {
    if !card_open(app, ui.ctx()) || ui.available_height() < 18.0 + MIN_ROOM {
        return;
    }
    // Seen once it is drawn: later starts do not bring it back.
    app.settings.thanks_card_seen = true;
    ui.add_space(18.0);
    let mut close = false;
    let mut url = None;
    // Never past the window's bottom: in a short window the card scrolls.
    egui::ScrollArea::vertical()
        .id_salt("welcome_thanks_card")
        .max_height(ui.available_height())
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(Tokens::panel())
                .stroke(egui::Stroke::new(1.0, Tokens::border()))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    // As wide as the buttons above it.
                    ui.set_width(CARD_WIDTH - 2.0 * 12.0 - 2.0);
                    ui.horizontal(|ui| {
                        let (star, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        let mut mesh = egui::epaint::Mesh::default();
                        crate::ui::stars_show::star(
                            &mut mesh,
                            star.center(),
                            7.0,
                            0.0,
                            Color32::from_rgb(0xE3, 0xB3, 0x41),
                        );
                        ui.painter().add(mesh);
                        ui.label(
                            RichText::new(tr("welcome.thanks_title"))
                                .strong()
                                .size(14.0),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("\u{00D7}").size(16.0))
                                        .frame(false),
                                )
                                .on_hover_text(tr("dialog.close"))
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr("welcome.thanks_body"))
                                .size(11.5)
                                .color(Tokens::text_dim()),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                    url = name_links(ui, 12.0);
                });
        });
    if close {
        close_card(ui.ctx());
    }
    if let Some(url) = url {
        app.open_url(&url);
    }
}

/// The names in Help > About, as links; returns the page clicked.
pub fn about_names(ui: &mut Ui) -> Option<String> {
    ui.vertical(|ui| {
        ui.set_max_width(320.0);
        name_links(ui, 13.0)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<String> {
        shown(app, ctx, events)
            .into_iter()
            .map(|(t, _)| t)
            .collect()
    }

    fn shown(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| welcome_card(app, ui));
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in out.shapes {
            if let egui::epaint::Shape::Text(t) = shape.shape {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                texts.push((t.galley.text().to_string(), rect));
            }
        }
        texts
    }

    #[test]
    fn ten_distinct_names() {
        let mut names = NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 10);
        assert!(NAMES.contains(&"CorelnaVeia"));
        assert!(NAMES.contains(&"corelsnake"));
    }

    #[test]
    fn the_card_shows_once_with_every_name() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.thanks_card_seen = false;
        let texts = frame(&mut app, &ctx, Vec::new());
        assert!(texts.contains(&tr("welcome.thanks_title")));
        for name in NAMES {
            assert!(texts.contains(&format!("@{name}")), "{name}");
        }
        assert!(app.settings.thanks_card_seen);
        // It stays for the rest of the session.
        assert!(frame(&mut app, &ctx, Vec::new()).contains(&tr("welcome.thanks_title")));
        // The next start does not show it again.
        let later = crate::theme::ui_context();
        assert!(!frame(&mut app, &later, Vec::new()).contains(&tr("welcome.thanks_title")));
    }

    #[test]
    fn closing_the_card_hides_it() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.thanks_card_seen = false;
        let cross = shown(&mut app, &ctx, Vec::new())
            .into_iter()
            .find(|(t, _)| t == "\u{00D7}")
            .map(|(_, r)| r.center())
            .expect("the card's cross");
        let button = |pressed| egui::Event::PointerButton {
            pos: cross,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, &ctx, vec![egui::Event::PointerMoved(cross)]);
        frame(&mut app, &ctx, vec![button(true)]);
        frame(&mut app, &ctx, vec![button(false)]);
        assert!(!frame(&mut app, &ctx, Vec::new()).contains(&tr("welcome.thanks_title")));
    }

    #[test]
    fn the_names_link_to_their_github_pages() {
        assert_eq!(profile_url("2CLC"), "https://github.com/2CLC");
    }
}
