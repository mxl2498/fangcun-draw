//! Special thanks: the contributors of the original TraceDraw project and
//! the people developing and helping Fangcun Draw today, each with their
//! GitHub avatar and nickname. They show in a card on the Welcome Screen's
//! Get Started page once (the first start that has it, until the card is
//! closed or the program quits) and stay in Help > About for good. See
//! docs/behavior/about-and-startup.md.

use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use egui::{Color32, RichText, Ui};

/// One person thanked: a GitHub login and the circular avatar shipped
/// with the program (64 px PNG, transparent corners).
#[derive(Debug, Clone, Copy)]
pub struct Person {
    pub login: &'static str,
    pub avatar: &'static [u8],
}

/// The contributors of the original TraceDraw project, in the order they
/// are shown.
pub const ORIGINAL: [Person; 10] = [
    Person {
        login: "archit995sipah-ai",
        avatar: include_bytes!("../../assets/thanks/up-01-archit995sipah-ai.png"),
    },
    Person {
        login: "ratmanz0000",
        avatar: include_bytes!("../../assets/thanks/up-02-ratmanz0000.png"),
    },
    Person {
        login: "muhammadawais052400",
        avatar: include_bytes!("../../assets/thanks/up-03-muhammadawais052400.png"),
    },
    Person {
        login: "HywelHarris",
        avatar: include_bytes!("../../assets/thanks/up-04-hywelharris.png"),
    },
    Person {
        login: "2CLC",
        avatar: include_bytes!("../../assets/thanks/up-05-2clc.png"),
    },
    Person {
        login: "miraimelodyrecords",
        avatar: include_bytes!("../../assets/thanks/up-06-miraimelodyrecords.png"),
    },
    Person {
        login: "tommywestbrook49",
        avatar: include_bytes!("../../assets/thanks/up-07-tommywestbrook49.png"),
    },
    Person {
        login: "johnreactor",
        avatar: include_bytes!("../../assets/thanks/up-08-johnreactor.png"),
    },
    Person {
        login: "CorelnaVeia",
        avatar: include_bytes!("../../assets/thanks/up-09-corelnaveia.png"),
    },
    Person {
        login: "corelsnake",
        avatar: include_bytes!("../../assets/thanks/up-10-corelsnake.png"),
    },
];

/// The people developing and helping Fangcun Draw today, in the order
/// they are shown.
pub const TEAM: [Person; 5] = [
    Person {
        login: "mxl2498",
        avatar: include_bytes!("../../assets/thanks/team-01-mxl2498.png"),
    },
    Person {
        login: "liaoyouyue",
        avatar: include_bytes!("../../assets/thanks/team-02-liaoyouyue.png"),
    },
    Person {
        login: "Yangguo688",
        avatar: include_bytes!("../../assets/thanks/team-03-yangguo688.png"),
    },
    Person {
        login: "huazi8023007-ui",
        avatar: include_bytes!("../../assets/thanks/team-04-huazi8023007-ui.png"),
    },
    Person {
        login: "arjunbattula17",
        avatar: include_bytes!("../../assets/thanks/team-05-arjunbattula17.png"),
    },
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
const MIN_ROOM: f32 = 120.0;

/// The card's outer width: the Get Started buttons' width.
const CARD_WIDTH: f32 = 240.0;

/// Close the card for this session (it does not come back later either).
pub fn close_card(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(open_id(), false));
}

/// The avatar texture of `person`, decoded once per session.
fn avatar(ctx: &egui::Context, person: &Person) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("thanks_avatar", person.login));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let img = image::load_from_memory(person.avatar).ok()?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let color = egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw());
    let tex = ctx.load_texture(
        format!("thanks_avatar_{}", person.login),
        color,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// One group of people as avatar + @nickname links, wrapped to the
/// width; returns the GitHub page clicked.
fn people_links(ui: &mut Ui, people: &[Person], size: f32) -> Option<String> {
    let mut clicked = None;
    let side = size + 6.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        for person in people {
            let url = profile_url(person.login);
            // A fixed-size chip so the wrapped row measures it before
            // placing it and breaks between people, never in one.
            let text_w = (person.login.chars().count() as f32 + 1.0) * size * 0.62;
            let chip = egui::vec2((side + 4.0 + text_w).ceil(), side);
            let response = ui.allocate_ui_with_layout(
                chip,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if let Some(tex) = avatar(ui.ctx(), person) {
                        ui.add(egui::Image::new((tex.id(), egui::vec2(side, side))));
                    }
                    ui.link(RichText::new(format!("@{}", person.login)).size(size))
                        .on_hover_text(&url)
                        .clicked()
                },
            );
            if response.inner {
                clicked = Some(url);
            }
        }
    });
    clicked
}

/// One group heading and its people; returns the page clicked.
fn group(ui: &mut Ui, heading_key: &str, people: &[Person], size: f32) -> Option<String> {
    ui.label(
        RichText::new(tr(heading_key))
            .size(10.5)
            .color(Tokens::text_dim()),
    );
    ui.add_space(1.0);
    people_links(ui, people, size)
}

/// The Special thanks card under the Get Started buttons, while it is
/// open: a star, the title, a short thank-you, the original project's
/// contributors, our developers and helpers, and a cross that closes it.
/// Nothing moves and nothing waits for it.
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
                    url = group(ui, "welcome.thanks_upstream", &ORIGINAL, 11.5);
                    ui.add_space(5.0);
                    if let Some(clicked) = group(ui, "welcome.thanks_team", &TEAM, 11.5) {
                        url = Some(clicked);
                    }
                });
        });
    if close {
        close_card(ui.ctx());
    }
    if let Some(url) = url {
        app.open_url(&url);
    }
}

/// Both groups in Help > About: original project contributors, then our
/// developers and helpers, each with avatar and nickname; returns the
/// page clicked.
pub fn about_names(ui: &mut Ui) -> Option<String> {
    ui.vertical(|ui| {
        ui.set_max_width(320.0);
        let first = group(ui, "welcome.thanks_upstream", &ORIGINAL, 12.5);
        ui.add_space(5.0);
        let second = group(ui, "welcome.thanks_team", &TEAM, 12.5);
        second.or(first)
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
        let mut names: Vec<&str> = ORIGINAL.iter().map(|person| person.login).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 10);
        assert!(names.contains(&"CorelnaVeia"));
        assert!(names.contains(&"corelsnake"));
    }

    #[test]
    fn fifteen_distinct_people_with_avatars() {
        let mut names: Vec<&str> = ORIGINAL
            .iter()
            .chain(TEAM.iter())
            .map(|person| person.login)
            .collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 15);
        assert!(names.contains(&"CorelnaVeia"));
        assert!(names.contains(&"corelsnake"));
        for name in [
            "mxl2498",
            "liaoyouyue",
            "Yangguo688",
            "huazi8023007-ui",
            "arjunbattula17",
        ] {
            assert!(names.contains(&name), "{name}");
        }
        for person in ORIGINAL.iter().chain(TEAM.iter()) {
            let img = image::load_from_memory(person.avatar).expect(person.login);
            assert_eq!(img.width(), 64, "{}", person.login);
            assert_eq!(img.height(), 64, "{}", person.login);
        }
    }

    #[test]
    fn the_card_shows_once_with_every_name() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.thanks_card_seen = false;
        let texts = frame(&mut app, &ctx, Vec::new());
        assert!(texts.contains(&tr("welcome.thanks_title")));
        assert!(texts.contains(&tr("welcome.thanks_body")));
        assert!(texts.contains(&tr("welcome.thanks_upstream")));
        assert!(texts.contains(&tr("welcome.thanks_team")));
        for person in ORIGINAL.iter().chain(TEAM.iter()) {
            assert!(
                texts.contains(&format!("@{}", person.login)),
                "{}",
                person.login
            );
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
        assert_eq!(profile_url("mxl2498"), "https://github.com/mxl2498");
    }
}
