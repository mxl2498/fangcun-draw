//! The dialog of a bitmap effect: a window the user sizes with the
//! shared Before and After preview (`before_after.rs`) at the left and
//! the settings (sliders, direction dials, lists, check boxes, colours)
//! at the right. OK adds the effect to the selected bitmaps, or changes
//! the one being edited from the Properties docker's FX section. The
//! Tone Curve filter shows its curves instead of sliders.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::fx::{new_effect, ParamKind, ParamSpec};
use crate::i18n::tr;
use crate::ui::before_after::{self, View, BOTTOM_H, RIGHT_W};
use crate::ui::bitmap_preview::{settings_key, Source};
use crate::ui::tips::RichTip;
use egui::{Color32, Context, Rect, Sense, Stroke, Ui, Vec2};
use std::collections::BTreeMap;
use tracedraw_core::{BitmapEffect, ShapeId};

/// The dialog's state: the effect being set up and, when editing, the
/// bitmap and its place in the list; the Tone Curve's shown channel.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectState {
    pub effect: BitmapEffect,
    pub edit: Option<(ShapeId, usize)>,
    pub channel: usize,
    /// The Image Adjustments's view, history and snapshots.
    pub lab: crate::ui::lab_dialog::LabState,
    /// The colour setting an eyedropper is picking from the preview.
    pub pick: Option<String>,
    /// The Preview box: the effect shows on the drawing while the dialog
    /// is open (see `fx::preview`).
    pub preview: bool,
    /// The All pages box: OK also gives the effect to every picture on
    /// the drawing's pages (#1551).
    pub all_pages: bool,
    /// Show Original is held: the drawing shows the objects without the
    /// effect for a moment (#1129).
    pub show_original: bool,
    /// The name typed for a new preset of the effect's settings.
    pub preset_name: String,
}

/// An effect's settings saved under a name (#1129), offered again in
/// the dialog of the same effect in any drawing.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FxPreset {
    pub name: String,
    pub effect: BitmapEffect,
}

/// At most this many effect presets are kept.
pub const MAX_FX_PRESETS: usize = 300;

/// The presets of effect `id`, with their places in `all`.
pub fn presets_of<'a>(all: &'a [FxPreset], id: &str) -> Vec<(usize, &'a FxPreset)> {
    all.iter()
        .enumerate()
        .filter(|(_, p)| p.effect.id == id)
        .collect()
}

/// Save `effect`'s settings as a preset named `name` (a free "`base` n"
/// when blank); a preset of the same effect and name is replaced. False
/// when the list is full.
pub fn save_fx_preset(
    all: &mut Vec<FxPreset>,
    effect: &BitmapEffect,
    name: &str,
    base: &str,
) -> bool {
    let mut name = name.trim().to_string();
    if name.is_empty() {
        name = (1..)
            .map(|n| format!("{base} {n}"))
            .find(|n| {
                presets_of(all, &effect.id)
                    .iter()
                    .all(|(_, p)| p.name != *n)
            })
            .unwrap_or_else(|| base.to_string());
    }
    let mut kept = effect.clone();
    kept.visible = true;
    if let Some(p) = all
        .iter_mut()
        .find(|p| p.effect.id == effect.id && p.name == name)
    {
        p.effect = kept;
        return true;
    }
    if all.len() >= MAX_FX_PRESETS {
        return false;
    }
    all.push(FxPreset { name, effect: kept });
    true
}

impl EffectState {
    pub fn new(id: &str) -> Self {
        let mut lab = crate::ui::lab_dialog::LabState::default();
        // Image Adjustments shows the result alone at first; the other
        // dialogs the picture over the result.
        if id != "image_adjustments" {
            lab.view = Default::default();
        }
        EffectState {
            effect: new_effect(id),
            edit: None,
            channel: 0,
            lab,
            pick: None,
            preview: PREVIEW_AT_START,
            all_pages: false,
            show_original: false,
            preset_name: String::new(),
        }
    }
}

/// The Preview box as an effect dialog opens: ticked on the desktop; in
/// the browser the preview is made on the interface thread, so it starts
/// cleared there and opening an effect never stalls the page.
pub const PREVIEW_AT_START: bool = !crate::files::WEB;

/// A direction dial: click or drag around it to point it.
fn dial(ui: &mut Ui, deg: &mut f64) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click_and_drag());
    let c = rect.center();
    let r = rect.width() / 2.0 - 2.0;
    ui.painter().circle_filled(c, r, Color32::WHITE);
    ui.painter()
        .circle_stroke(c, r, Stroke::new(1.0, crate::theme::Tokens::border()));
    let a = (*deg as f32).to_radians();
    let tip = c + Vec2::new(a.cos(), -a.sin()) * (r - 2.0);
    ui.painter()
        .line_segment([c, tip], Stroke::new(2.0, crate::theme::Tokens::SELECTION));
    ui.painter()
        .circle_filled(c, 2.0, crate::theme::Tokens::SELECTION);
    let mut changed = false;
    if resp.clicked() || resp.dragged() {
        if let Some(p) = resp.interact_pointer_pos() {
            let d = p - c;
            if d.length() > 2.0 {
                *deg = (-(d.y) as f64)
                    .atan2(d.x as f64)
                    .to_degrees()
                    .rem_euclid(360.0)
                    .round();
                changed = true;
            }
        }
    }
    changed
}

/// Colour settings that are colours of the image: they get an
/// eyedropper that picks them from the preview.
pub const PICK_PARAMS: [&str; 4] = ["low_sample", "mid_sample", "high_sample", "old_color"];

/// One setting's control; true when it changed. `pick` is the colour
/// setting whose eyedropper is on, if the dialog has eyedroppers.
/// The control of `spec` in the settings panel's column: a slider with
/// its label above it, stretched to the column; a list, a colour or a
/// dial with its label at the left; a check box alone.
pub fn param_stacked(
    ui: &mut Ui,
    spec: &ParamSpec,
    values: &mut BTreeMap<String, f64>,
    pick: Option<&mut Option<String>>,
) -> bool {
    let key = format!("fxp.{}", spec.name);
    // The setting's own description, or what every setting of its kind does.
    let tip = || {
        let own = format!("{key}_desc");
        let desc = if crate::i18n::has_english(&own) {
            tr(&own)
        } else {
            tr(match spec.kind {
                ParamKind::Range { .. } => "fx.param_range_desc",
                ParamKind::Angle { .. } => "fx.param_angle_desc",
                ParamKind::Choice { .. } => "fx.param_choice_desc",
                ParamKind::Check { .. } => "fx.param_check_desc",
                ParamKind::Color { .. } => "fx.param_color_desc",
            })
        };
        format!("{}\n{desc}", tr(&key))
    };
    let mut changed = false;
    match spec.kind {
        ParamKind::Range {
            min,
            max,
            default,
            step,
        } => {
            ui.label(format!("{}:", tr(&key)));
            let mut v = values.get(spec.name).copied().unwrap_or(default);
            let mut s = crate::ui::Slider::new(&mut v, min..=max);
            if step >= 1.0 {
                s = s.integer();
            } else {
                s = s.step_by(step).max_decimals(2);
            }
            // Wide ranges (a blur radius of 0.1 to 250 pixels) would leave
            // the small values in the first few pixels of the track.
            if min > 0.0 && max / min >= 100.0 {
                s = s.logarithmic(true);
            }
            let resp = crate::ui::tips::tip_over(ui, tip(), |ui| ui.add(s));
            if resp.changed() {
                values.insert(spec.name.to_string(), v);
                changed = true;
            }
        }
        ParamKind::Angle { default } => {
            let mut v = values.get(spec.name).copied().unwrap_or(default);
            let draw = |ui: &mut Ui| {
                ui.label(tr(&key));
                crate::ui::tips::tip_over(ui, tip(), |ui| {
                    ui.horizontal(|ui| {
                        changed |= dial(ui, &mut v);
                        changed |= ui
                            .add(
                                crate::ui::field::NumField::new(&mut v)
                                    .range(-360.0..=360.0)
                                    .suffix(" \u{b0}"),
                            )
                            .changed();
                    })
                });
            };
            ui.horizontal(draw);
            if changed {
                values.insert(spec.name.to_string(), v);
            }
        }
        ParamKind::Choice { options, default } => {
            let cur = values
                .get(spec.name)
                .map(|v| v.max(0.0) as usize)
                .unwrap_or(default)
                .min(options.len().saturating_sub(1));
            let draw = |ui: &mut Ui| {
                ui.label(tr(&key));
                crate::ui::keynav::ComboBox::from_id_salt(("fx_choice", spec.name))
                    .selected_text(tr(&format!("fxo.{}", options[cur])))
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        for (i, o) in options.iter().enumerate() {
                            if ui
                                .selectable_label(i == cur, tr(&format!("fxo.{o}")))
                                .clicked()
                            {
                                values.insert(spec.name.to_string(), i as f64);
                                changed = true;
                            }
                        }
                    })
                    .response
                    .rich_tip_with(tip);
            };
            ui.horizontal(draw);
        }
        ParamKind::Check { default } => {
            let mut on = values.get(spec.name).map(|v| *v != 0.0).unwrap_or(default);
            if ui.checkbox(&mut on, tr(&key)).rich_tip_with(tip).changed() {
                values.insert(spec.name.to_string(), if on { 1.0 } else { 0.0 });
                changed = true;
            }
        }
        ParamKind::Color { default } => {
            let c = values
                .get(spec.name)
                .copied()
                .unwrap_or(default as f64)
                .max(0.0) as u32;
            let mut rgb = crate::fx::util::rgb(c);
            let draw = |ui: &mut Ui| {
                ui.label(tr(&key));
                ui.horizontal(|ui| {
                    if ui
                        .color_edit_button_srgb(&mut rgb)
                        .rich_tip_with(tip)
                        .changed()
                    {
                        let v = ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32;
                        values.insert(spec.name.to_string(), v as f64);
                        changed = true;
                    }
                    if let Some(pick) = pick {
                        if PICK_PARAMS.contains(&spec.name) {
                            let on = pick.as_deref() == Some(spec.name);
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                            crate::ui::propbar::frame(ui, rect, resp.hovered(), on);
                            crate::ui::icons::draw(
                                ui.painter(),
                                Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
                                crate::tools::Tool::ColorEyedropper,
                                crate::theme::Tokens::icon(),
                            );
                            if resp.rich_tip(tr("dialog.pick_from_image")).clicked() {
                                *pick = if on {
                                    None
                                } else {
                                    Some(spec.name.to_string())
                                };
                            }
                        }
                    }
                });
            };
            ui.horizontal(draw);
        }
    }
    changed
}

/// The Tone Curve eyedropper's name in [`EffectState::pick`]: a click on
/// the preview adds a node at that pixel's level.
const NODE_PICK: &str = "tone_curve_node";

/// Where a picked Tone Curve preset file arrives.
const PRESET_PICK: &str = "tone_curve_preset";

/// The settings in a Tone Curve preset file: its numbers by name (other
/// values are left out).
pub fn read_preset(text: &str) -> Option<BTreeMap<String, f64>> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = v.as_object()?;
    Some(
        obj.iter()
            .filter_map(|(k, v)| v.as_f64().filter(|x| x.is_finite()).map(|x| (k.clone(), x)))
            .collect(),
    )
}

const CURVE_CHANNELS: [(&str, &str); 4] = [
    ("rgb", "fxo.master"),
    ("r", "fxo.red"),
    ("g", "fxo.green"),
    ("b", "fxo.blue"),
];

fn channel_color(ch: &str) -> Color32 {
    match ch {
        "r" => Color32::from_rgb(220, 40, 40),
        "g" => Color32::from_rgb(30, 160, 60),
        "b" => Color32::from_rgb(40, 80, 220),
        _ => Color32::from_gray(40),
    }
}

/// The Tone Curve's curve where there is no dialog round it (the image
/// editor's Effects panel and a Tone Curve adjustment layer, #4451): the
/// channel list, the curve with its nodes (click to add, drag to move,
/// drag off to remove) over `hist`, and Reset Active Channel. True when
/// the curve changed.
pub(crate) fn tone_curve_compact(
    ui: &mut Ui,
    salt: &str,
    params: &mut std::collections::BTreeMap<String, f64>,
    hist: Option<&[u32; 256]>,
) -> bool {
    use crate::fx::adjust::{curve_from, curve_into, curve_style, set_curve_style};
    let ch_id = egui::Id::new(("tone_curve_compact_channel", salt));
    let mut idx = ui.data(|d| d.get_temp::<usize>(ch_id)).unwrap_or(0).min(3);
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(tr("fxp.channel"));
        crate::ui::keynav::ComboBox::from_id_salt(("tone_curve_compact", salt))
            .selected_text(tr(CURVE_CHANNELS[idx].1))
            .width(110.0)
            .show_ui(ui, |ui| {
                for (i, (_, key)) in CURVE_CHANNELS.iter().enumerate() {
                    ui.selectable_value(&mut idx, i, tr(key));
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "fxp.channel",
                "dialog.curve_channel_desc",
            ));
    });
    ui.data_mut(|d| d.insert_temp(ch_id, idx));
    let (ch, _) = CURVE_CHANNELS[idx];
    // Freehand and gamma curves are edited in the full dialog; here the
    // curve's nodes (a smooth curve, or straight lines kept as they are).
    let style = curve_style(params, ch).min(1);
    let others: Vec<(crate::bitmap_modes::ToneCurve, Color32)> = CURVE_CHANNELS
        .iter()
        .filter(|(c, _)| *c != ch)
        .map(|(c, _)| (curve_from(params, c), channel_color(c).gamma_multiply(0.4)))
        .collect();
    let others_ref: Vec<(&crate::bitmap_modes::ToneCurve, Color32)> =
        others.iter().map(|(c, col)| (c, *col)).collect();
    let mut c = curve_from(params, ch);
    let size = ui.available_width().clamp(120.0, 220.0);
    if crate::ui::curve_edit::curve_editor(
        ui,
        egui::Id::new(("tone_curve_compact_curve", salt, ch)),
        &mut c,
        size,
        channel_color(ch),
        &others_ref,
        hist,
    ) {
        curve_into(params, ch, &c);
        set_curve_style(params, ch, style);
        changed = true;
    }
    if ui
        .ibutton("dialog.reset_active_channel")
        .rich_tip(crate::ui::tips::keyed("dialog.reset_active_channel"))
        .clicked()
    {
        params.retain(|k, _| !(k.starts_with(ch) && channel_key_of(k, ch)));
        changed = true;
    }
    changed
}

/// The Tone Curve dialog's controls: channel and style lists, the curve
/// (drawn as its style edits), the eyedropper that adds nodes, Smooth,
/// Invert, Reset Active Channel, Reset, Auto Balance Tone and Display
/// all channels. `picked` is the preview pixel the eyedropper took.
fn tone_curve_part(
    ui: &mut Ui,
    st: &mut EffectState,
    hist: Option<&[u32; 256]>,
    image: Option<&image::RgbaImage>,
    picked: Option<image::Rgba<u8>>,
    app: &mut App,
) {
    use crate::bitmap_modes::ToneCurve;
    use crate::fx::adjust::{
        balance_curves, curve_from, curve_gamma, curve_into, curve_style, freehand_points,
        set_curve_style, smoothed, CURVE_STYLES,
    };
    let params = &mut st.effect.params;
    let idx = st.channel.min(3);
    let (ch, _) = CURVE_CHANNELS[idx];
    let mut style = curve_style(params, ch);
    ui.horizontal(|ui| {
        ui.label(tr("fxp.channel"));
        crate::ui::keynav::ComboBox::from_id_salt("tone_curve_channel")
            .selected_text(tr(CURVE_CHANNELS[idx].1))
            .width(110.0)
            .show_ui(ui, |ui| {
                for (i, (_, key)) in CURVE_CHANNELS.iter().enumerate() {
                    ui.selectable_value(&mut st.channel, i, tr(key));
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "fxp.channel",
                "dialog.curve_channel_desc",
            ));
        ui.add_space(10.0);
        ui.label(tr("dialog.curve_style"));
        crate::ui::keynav::ComboBox::from_id_salt("tone_curve_style")
            .selected_text(tr(&format!("dialog.curve_style_{}", CURVE_STYLES[style])))
            .width(110.0)
            .show_ui(ui, |ui| {
                for (i, name) in CURVE_STYLES.iter().enumerate() {
                    if ui
                        .selectable_label(i == style, tr(&format!("dialog.curve_style_{name}")))
                        .clicked()
                    {
                        // Freehand and gamma start from what the curve is now.
                        if i == 2 && style != 2 {
                            let c = curve_from(params, ch);
                            let lut: [f32; 256] = std::array::from_fn(|x| c.eval(x as f32));
                            curve_into(
                                params,
                                ch,
                                &ToneCurve {
                                    points: freehand_points(&lut),
                                    smooth: false,
                                },
                            );
                        }
                        set_curve_style(params, ch, i);
                        style = i;
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("dialog.curve_style"));
    });
    // The pixel the eyedropper took becomes a node (curve and straight).
    if let Some(px) = picked {
        if style < 2 {
            let level = if ch == "rgb" {
                crate::fx::util::luma(&px)
            } else {
                px[["r", "g", "b"].iter().position(|c| *c == ch).unwrap_or(0)] as f32
            };
            let mut c = curve_from(params, ch);
            let y = c.eval(level);
            c.points.push((level, y));
            curve_into(params, ch, &c);
            set_curve_style(params, ch, style);
        }
    }
    let show_all = ui
        .data(|d| d.get_temp::<bool>(egui::Id::new("tone_curve_all")))
        .unwrap_or(false);
    let others: Vec<(ToneCurve, Color32)> = if show_all {
        CURVE_CHANNELS
            .iter()
            .filter(|(c, _)| *c != ch)
            .map(|(c, _)| (curve_from(params, c), channel_color(c).gamma_multiply(0.6)))
            .collect()
    } else {
        Vec::new()
    };
    let others_ref: Vec<(&ToneCurve, Color32)> = others.iter().map(|(c, col)| (c, *col)).collect();
    let color = channel_color(ch);
    ui.horizontal_top(|ui| {
        let id = egui::Id::new(("tone_curve", ch));
        match style {
            3 => {
                let mut g = curve_gamma(params, ch);
                if crate::ui::curve_edit::gamma_editor(ui, &mut g, 220.0, color, &others_ref, hist)
                {
                    params.insert(format!("{ch}gamma"), g);
                }
            }
            2 => {
                let mut c = curve_from(params, ch);
                if crate::ui::curve_edit::freehand_editor(
                    ui,
                    id,
                    &mut c,
                    220.0,
                    color,
                    &others_ref,
                    hist,
                ) {
                    curve_into(params, ch, &c);
                    set_curve_style(params, ch, 2);
                }
            }
            _ => {
                let mut c = curve_from(params, ch);
                if crate::ui::curve_edit::curve_editor(
                    ui,
                    id,
                    &mut c,
                    220.0,
                    color,
                    &others_ref,
                    hist,
                ) {
                    curve_into(params, ch, &c);
                    set_curve_style(params, ch, style);
                }
            }
        }
        ui.vertical(|ui| {
            let on = st.pick.as_deref() == Some(NODE_PICK);
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            crate::ui::propbar::frame(ui, rect, resp.hovered(), on);
            crate::ui::icons::draw(
                ui.painter(),
                Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
                crate::tools::Tool::ColorEyedropper,
                if style < 2 {
                    crate::theme::Tokens::icon()
                } else {
                    crate::theme::Tokens::border()
                },
            );
            if resp.rich_tip(tr("dialog.curve_eyedropper")).clicked() && style < 2 {
                st.pick = if on {
                    None
                } else {
                    Some(NODE_PICK.to_string())
                };
            }
            if ui
                .add_enabled(style == 2, crate::ui::btn_icons::Ib::new("dialog.smooth"))
                .rich_tip(crate::ui::tips::keyed("dialog.smooth"))
                .rich_disabled_tip(crate::ui::tips::keyed("dialog.smooth"))
                .clicked()
            {
                let lut = smoothed(&curve_from(params, ch));
                curve_into(
                    params,
                    ch,
                    &ToneCurve {
                        points: freehand_points(&lut),
                        smooth: false,
                    },
                );
                set_curve_style(params, ch, 2);
            }
            if ui
                .add_enabled(style != 3, crate::ui::btn_icons::Ib::new("dialog.invert"))
                .rich_tip(crate::ui::tips::keyed("dialog.invert"))
                .rich_disabled_tip(crate::ui::tips::keyed("dialog.invert"))
                .clicked()
            {
                let c = curve_from(params, ch);
                let inverted = ToneCurve {
                    points: c
                        .normalized()
                        .iter()
                        .map(|(x, y)| (*x, 255.0 - *y))
                        .collect(),
                    smooth: c.smooth,
                };
                curve_into(params, ch, &inverted);
                set_curve_style(params, ch, style);
            }
            if ui
                .ibutton("dialog.reset_active_channel")
                .rich_tip(crate::ui::tips::keyed("dialog.reset_active_channel"))
                .clicked()
            {
                params.retain(|k, _| !(k.starts_with(ch) && channel_key_of(k, ch)));
            }
            if ui
                .ibutton("dialog.reset")
                .rich_tip(crate::ui::tips::keyed("dialog.reset"))
                .clicked()
            {
                params.clear();
            }
            if ui
                .add_enabled(
                    image.is_some(),
                    crate::ui::btn_icons::Ib::new("dialog.auto_balance_tone"),
                )
                .rich_tip(tr("dialog.auto_balance_tone_tip"))
                .clicked()
            {
                if let Some(img) = image {
                    let curves = balance_curves(img, 0.005);
                    for (c, curve) in ["r", "g", "b"].iter().zip(curves.iter()) {
                        curve_into(params, c, curve);
                        set_curve_style(params, c, 1);
                    }
                }
            }
            let mut all = show_all;
            if ui
                .checkbox(&mut all, tr("dialog.display_all_channels"))
                .rich_tip(crate::ui::tips::keyed("dialog.display_all_channels"))
                .changed()
            {
                ui.data_mut(|d| d.insert_temp(egui::Id::new("tone_curve_all"), all));
            }
            // Presets: the curves of every channel in a JSON file.
            ui.horizontal(|ui| {
                if ui
                    .ibutton("dialog.load")
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.load",
                        "dialog.curve_load_desc",
                    ))
                    .clicked()
                {
                    crate::files::Dialog::new()
                        .add_filter(tr("dialog.tone_curve_preset"), &["json"])
                        .pick_into(PRESET_PICK);
                }
                if ui
                    .ibutton("dialog.save")
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.save",
                        "dialog.curve_save_desc",
                    ))
                    .clicked()
                {
                    // The save dialog, a download, or the system's save
                    // picker on Android (#1402).
                    if let Ok(json) = serde_json::to_string_pretty(&*params) {
                        crate::files::Dialog::new()
                            .add_filter(tr("dialog.tone_curve_preset"), &["json"])
                            .set_file_name("tone curve.json")
                            .save_bytes(app, json);
                    }
                }
            });
        });
    });
}

/// Contrast Enhancement's eyedroppers: they set the input clipping
/// levels from a pixel's brightness.
const LEVEL_PICKS: [&str; 2] = ["input_low", "input_high"];

/// A triangle marker under a bar at `x`, filled with `fill`.
fn marker(painter: &egui::Painter, x: f32, top: f32, fill: Color32) {
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(x, top),
            egui::pos2(x + 5.0, top + 8.0),
            egui::pos2(x - 5.0, top + 8.0),
        ],
        fill,
        Stroke::new(1.0, Color32::from_gray(0x40)),
    ));
}

/// Drag the nearer of two level markers along a bar of `r`; returns the
/// changed (low, high) in 0..255, keeping low below high.
fn drag_levels(
    ui: &mut Ui,
    id: egui::Id,
    r: Rect,
    lo: f64,
    hi: f64,
    ordered: bool,
) -> Option<(f64, f64)> {
    let resp = ui.interact(r.expand2(Vec2::new(6.0, 0.0)), id, Sense::click_and_drag());
    let to_x = |v: f64| r.left() + (v / 255.0) as f32 * r.width();
    let to_v = |x: f32| {
        (((x - r.left()) / r.width()) * 255.0)
            .round()
            .clamp(0.0, 255.0) as f64
    };
    if resp.drag_started() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let which = (p.x - to_x(hi)).abs() < (p.x - to_x(lo)).abs();
            ui.data_mut(|d| d.insert_temp(id, which));
        }
    }
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let high = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
            let v = to_v(p.x);
            return Some(if high {
                (lo, if ordered { v.max(lo + 1.0) } else { v })
            } else {
                (if ordered { v.min(hi - 1.0) } else { v }, hi)
            });
        }
    }
    None
}

/// Contrast Enhancement: the image's histogram with the input clipping
/// markers, the output range bar with its markers, the eyedroppers that
/// pick the input levels from the preview, and Auto-adjust.
fn levels_part(
    ui: &mut Ui,
    st: &mut EffectState,
    hist: Option<&[u32; 256]>,
    image: Option<&image::RgbaImage>,
) {
    let params = &mut st.effect.params;
    let get = |p: &BTreeMap<String, f64>, k: &str, d: f64| p.get(k).copied().unwrap_or(d);
    let (il, ih) = (
        get(params, "input_low", 0.0),
        get(params, "input_high", 255.0),
    );
    let (ol, oh) = (
        get(params, "output_low", 0.0),
        get(params, "output_high", 255.0),
    );
    let width = 300.0;
    // The histogram and the input markers.
    let (r, _) = ui.allocate_exact_size(Vec2::new(width, 90.0), Sense::hover());
    let painter = ui.painter_at(r.expand2(Vec2::new(6.0, 12.0)));
    painter.rect_filled(r, 0.0, Color32::WHITE);
    if let Some(h) = hist {
        let max = h.iter().map(|v| (*v as f32).sqrt()).fold(1.0, f32::max);
        for (i, v) in h.iter().enumerate() {
            let x = r.left() + (i as f32 + 0.5) / 256.0 * r.width();
            let top = r.bottom() - (*v as f32).sqrt() / max * (r.height() - 2.0);
            painter.line_segment(
                [egui::pos2(x, r.bottom()), egui::pos2(x, top)],
                Stroke::new(r.width() / 256.0 + 0.2, Color32::from_gray(0x60)),
            );
        }
    }
    // Clipped areas shaded.
    let x_of = |v: f64| r.left() + (v / 255.0) as f32 * r.width();
    painter.rect_filled(
        Rect::from_min_max(r.min, egui::pos2(x_of(il), r.bottom())),
        0.0,
        Color32::from_black_alpha(40),
    );
    painter.rect_filled(
        Rect::from_min_max(egui::pos2(x_of(ih), r.top()), r.max),
        0.0,
        Color32::from_black_alpha(40),
    );
    painter.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, crate::theme::Tokens::border()),
        egui::StrokeKind::Inside,
    );
    let (mr, _) = ui.allocate_exact_size(Vec2::new(width, 10.0), Sense::hover());
    marker(
        &ui.painter_at(mr.expand(6.0)),
        x_of(il),
        mr.top(),
        Color32::BLACK,
    );
    marker(
        &ui.painter_at(mr.expand(6.0)),
        x_of(ih),
        mr.top(),
        Color32::WHITE,
    );
    if let Some((lo, hi)) = drag_levels(
        ui,
        egui::Id::new("levels_in"),
        Rect::from_min_max(r.min, mr.max),
        il,
        ih,
        true,
    ) {
        params.insert("input_low".into(), lo);
        params.insert("input_high".into(), hi);
    }
    ui.add_space(4.0);
    // The output range: a gradient bar and its markers.
    let (br, _) = ui.allocate_exact_size(Vec2::new(width, 12.0), Sense::hover());
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(br.left_top(), Color32::BLACK);
    mesh.colored_vertex(br.right_top(), Color32::WHITE);
    mesh.colored_vertex(br.right_bottom(), Color32::WHITE);
    mesh.colored_vertex(br.left_bottom(), Color32::BLACK);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
    ui.painter().rect_stroke(
        br,
        0.0,
        Stroke::new(1.0, crate::theme::Tokens::border()),
        egui::StrokeKind::Inside,
    );
    let (or, _) = ui.allocate_exact_size(Vec2::new(width, 10.0), Sense::hover());
    let ox = |v: f64| br.left() + (v / 255.0) as f32 * br.width();
    marker(
        &ui.painter_at(or.expand(6.0)),
        ox(ol),
        or.top(),
        Color32::BLACK,
    );
    marker(
        &ui.painter_at(or.expand(6.0)),
        ox(oh),
        or.top(),
        Color32::WHITE,
    );
    if let Some((lo, hi)) = drag_levels(
        ui,
        egui::Id::new("levels_out"),
        Rect::from_min_max(br.min, or.max),
        ol,
        oh,
        false,
    ) {
        params.insert("output_low".into(), lo);
        params.insert("output_high".into(), hi);
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for (name, white) in [("input_low", false), ("input_high", true)] {
            let on = st.pick.as_deref() == Some(name);
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            crate::ui::propbar::frame(ui, rect, resp.hovered(), on);
            let ir = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            crate::ui::icons::draw(
                ui.painter(),
                ir,
                crate::tools::Tool::ColorEyedropper,
                crate::theme::Tokens::icon(),
            );
            let sw = Rect::from_min_size(ir.left_bottom() - Vec2::new(0.0, 5.0), Vec2::splat(5.0));
            ui.painter().rect_filled(
                sw,
                0.0,
                if white {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
            );
            ui.painter().rect_stroke(
                sw,
                0.0,
                Stroke::new(1.0, Color32::from_gray(0x40)),
                egui::StrokeKind::Middle,
            );
            let tip = if white {
                "dialog.pick_input_high"
            } else {
                "dialog.pick_input_low"
            };
            if resp.rich_tip(tr(tip)).clicked() {
                st.pick = if on { None } else { Some(name.to_string()) };
            }
        }
        if ui
            .add_enabled(
                image.is_some(),
                crate::ui::btn_icons::Ib::new("dialog.lab_auto_adjust"),
            )
            .rich_tip(crate::ui::tips::pair(
                "dialog.lab_auto_adjust",
                "dialog.levels_auto_desc",
            ))
            .rich_disabled_tip(crate::ui::tips::pair(
                "dialog.lab_auto_adjust",
                "dialog.levels_auto_desc",
            ))
            .clicked()
        {
            if let Some(img) = image {
                let (bp, wp) = crate::ui::lab_dialog::auto_points(img);
                st.effect.params.insert("input_low".into(), bp);
                st.effect.params.insert("input_high".into(), wp);
            }
        }
    });
    ui.add_space(4.0);
}

/// Whether `key` is one of channel `ch`'s curve settings (and not, for
/// `r`, one of `rgb`'s).
fn channel_key_of(key: &str, ch: &str) -> bool {
    let rest = &key[ch.len()..];
    rest == "n"
        || rest == "linear"
        || rest == "style"
        || rest == "gamma"
        || (rest.ends_with(['x', 'y'])
            && rest[..rest.len() - 1].chars().all(|c| c.is_ascii_digit())
            && rest.len() > 1)
}

/// A histogram of one channel: 0 brightness, 1 to 3 red, green, blue.
fn channel_histogram(img: &image::RgbaImage, ch: usize) -> [u32; 256] {
    if ch == 0 {
        return histogram(img);
    }
    let mut h = [0u32; 256];
    for p in img.pixels().filter(|p| p[3] > 0) {
        h[p[(ch - 1).min(2)] as usize] += 1;
    }
    h
}

fn histogram(img: &image::RgbaImage) -> [u32; 256] {
    let mut h = [0u32; 256];
    for p in img.pixels().filter(|p| p[3] > 0) {
        let l = crate::fx::util::luma(p).round() as usize;
        h[l.min(255)] += 1;
    }
    h
}

pub fn effect_dialog(app: &mut App, ctx: &Context, st: &mut EffectState, close: &mut bool) {
    let Some(spec) = crate::fx::spec(&st.effect.id) else {
        *close = true;
        return;
    };
    if spec.id == "image_adjustments" {
        crate::ui::lab_dialog::lab_dialog(app, ctx, st, close);
        return;
    }
    // Settings in the Effects panel (#4253): the docker takes the effect
    // and the dialog closes, leaving the drawing in view.
    if crate::ui::fx_panel::take_over(app, st) {
        *close = true;
        return;
    }
    if spec.id == "tone_curve" {
        if let Some(path) = crate::files::take_picked(PRESET_PICK) {
            match crate::files::read_to_string(&path)
                .ok()
                .and_then(|t| read_preset(&t))
            {
                Some(p) => st.effect.params = p,
                None => app.status = tr("status.bad_preset"),
            }
        }
    }
    let title = tr(&format!("fx.{}", spec.id));
    let mut ok = false;
    // Gaussian Blur has one value: its settings alone in a compact
    // window, the blur seen on the drawing, with no large preview panes
    // covering it (#4091).
    // Its Values only box unticked brings the panes back (#4484).
    let compact = compact_effect(spec.id) && !app.settings.fx_blur_previews;
    if app.settings.fx_settings_only || compact {
        // The settings alone in a small window: the effect is seen on the
        // drawing (#2799), which the wheel zooms meanwhile.
        st.pick = None;
        let (size, min, body_min) = if compact {
            (COMPACT_SIZE, COMPACT_MIN, 120.0)
        } else {
            (SETTINGS_ONLY_SIZE, SETTINGS_ONLY_MIN, 200.0)
        };
        crate::ui::dialogs::window(ctx, title)
            .id_salt(if compact { "fx_compact" } else { "fx_settings_only" })
            .resizable(size, min)
            .show(ctx, |ui| {
                let total = ui.available_rect_before_wrap();
                let body_h = (total.height() - BOTTOM_H).max(body_min);
                let r = Rect::from_min_size(total.min, Vec2::new(total.width(), body_h));
                let mut col = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(r)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let panel = before_after::panel_spare_id("fx_params_scroll");
                ctx.data_mut(|d| d.remove::<f32>(panel));
                effect_settings(&mut col, app, st, spec, None);
                // The room under the settings: below them in the column,
                // and inside their panel, which takes the room it is given.
                let inside = ctx.data(|d| d.get_temp::<f32>(panel)).unwrap_or(0.0);
                let used = col.min_rect().height() - inside;
                ui.allocate_rect(r, Sense::hover());
                ok = super::dialogs::ok_cancel(ui, close);
                if !compact {
                    fit_settings_only(ctx, spec.id, r.height() - used);
                }
            });
        if ok || *close {
            ctx.data_mut(|d| d.remove::<String>(egui::Id::new(FITTED)));
        }
        finish(app, ctx, st, ok, *close);
        return;
    }
    before_after::window(ctx, title).show(ctx, |ui| {
        let effect = st.effect.clone();
        // Adding starts from what the bitmap shows without this effect
        // (its effects so far; the live preview puts this one last);
        // editing, from what the effects before this one made, and the
        // after view runs the ones after it too.
        let stack = match st.edit {
            Some((id, i)) => app.bitmap_fx_stack(id).map(|s| (id, i, s)),
            None => crate::ui::bitmap_preview::selected_bitmap(app).and_then(|(id, _, _)| {
                let s = app.bitmap_fx_stack(id)?;
                let shown = usize::from(app.fx_preview.on_drawing());
                let i = s.effects.len().saturating_sub(shown);
                Some((id, i, s))
            }),
        };
        let after: Vec<BitmapEffect> = match &stack {
            Some((_, index, stack)) => stack.effects.iter().skip(index + 1).cloned().collect(),
            None => Vec::new(),
        };
        let src = match &stack {
            Some((shape, index, stack)) => Source::Stack {
                shape: *shape,
                stack,
                index: *index,
            },
            None => Source::Shown,
        };
        before_after::columns(ui, RIGHT_W, BOTTOM_H, |left, right| {
            let mut picking = st.pick.is_some();
            let preview = before_after::live(
                left,
                app,
                egui::Id::new("effect_preview"),
                &mut st.lab.view,
                &src,
                settings_key(&(&effect, &after)),
                &View::PLAIN,
                &mut picking,
                0.0,
                |_, _, _| {},
                |img, scale| {
                    let mut out = crate::fx::apply_effect(img, &crate::fx::scaled(&effect, scale));
                    for e in after.iter().filter(|e| e.visible) {
                        out = crate::fx::apply_effect(&out, &crate::fx::scaled(e, scale));
                    }
                    out
                },
            );
            if !picking {
                st.pick = None;
            }
            effect_settings(right, app, st, spec, preview);
        });
        ok = super::dialogs::ok_cancel(ui, close);
    });
    finish(app, ctx, st, ok, *close);
}

/// The settings-only window's first size and its smallest.
pub const SETTINGS_ONLY_SIZE: Vec2 = Vec2::new(380.0, 600.0);
pub const SETTINGS_ONLY_MIN: Vec2 = Vec2::new(320.0, 220.0);

/// The effect whose settings-only window was fitted to its settings.
const FITTED: &str = "fx_settings_only_fitted";

/// Values only: the window is fitted once to the settings of the effect
/// `id` when it opens (or Values only is ticked), `spare` being the room
/// under them this frame (#5859). It kept the size made for the largest
/// effects, a tall empty space under the few values of most, where
/// Gaussian Blur's own small window fitted. The user sizes it after.
fn fit_settings_only(ctx: &Context, id: &str, spare: f32) {
    let key = egui::Id::new(FITTED);
    if ctx.data(|d| d.get_temp::<String>(key)).as_deref() == Some(id) {
        return;
    }
    let Some(rect) = crate::ui::chrome::Window::salted_rect(ctx, "fx_settings_only") else {
        return;
    };
    ctx.data_mut(|d| d.insert_temp(key, id.to_string()));
    let room = ctx.content_rect().height() - 8.0;
    let height = (rect.height() - spare + 8.0)
        .max(SETTINGS_ONLY_MIN.y)
        .min(room.max(SETTINGS_ONLY_MIN.y));
    if spare.is_finite() && (height - rect.height()).abs() > 4.0 {
        let fitted = Rect::from_min_size(rect.min, Vec2::new(rect.width(), height));
        crate::ui::chrome::Window::set_salted_rect(ctx, "fx_settings_only", fitted);
        ctx.request_repaint();
    }
}

/// The compact window of an effect with a single value (#4091): its first
/// size and its smallest.
pub const COMPACT_SIZE: Vec2 = Vec2::new(360.0, 330.0);
pub const COMPACT_MIN: Vec2 = Vec2::new(300.0, 260.0);

/// Effects whose dialog opens as the compact settings window (#4091).
pub fn compact_effect(id: &str) -> bool {
    id == "gaussian_blur"
}

/// After the dialog's frame: OK keeps the effect, a close takes the
/// preview back, otherwise the drawing shows the values.
fn finish(app: &mut App, ctx: &Context, st: &mut EffectState, ok: bool, close: bool) {
    if ok {
        app.commit_bitmap_effect(st);
    } else if close {
        app.end_bitmap_effect_preview();
    } else {
        app.preview_bitmap_effect(ctx, st);
    }
}

/// The settings column: the effect's controls (the Tone Curve's curves,
/// Contrast Enhancement's histogram), Reset and the Preview box.
/// `preview` is what the shared preview made this frame: the copy for
/// histograms and the pixel an eyedropper picked.
fn effect_settings(
    ui: &mut Ui,
    app: &mut App,
    st: &mut EffectState,
    spec: &crate::fx::EffectSpec,
    preview: Option<before_after::Live>,
) {
    {
        // An eyedropper picks the colour under a click on the preview (the
        // Tone Curve's adds a node instead).
        let mut node_pick = None;
        if let (Some(name), Some(p)) = (st.pick.clone(), preview.as_ref()) {
            if let Some((x, y)) = p.picked {
                let c = *p.img.get_pixel(x, y);
                if name == NODE_PICK {
                    node_pick = Some(c);
                } else if LEVEL_PICKS.contains(&name.as_str()) {
                    // Contrast Enhancement's eyedroppers take a brightness.
                    let l = crate::fx::util::luma(&c).round() as f64;
                    let (lo, hi) = (
                        st.effect.params.get("input_low").copied().unwrap_or(0.0),
                        st.effect.params.get("input_high").copied().unwrap_or(255.0),
                    );
                    let v = if name == "input_low" {
                        l.min(hi - 1.0)
                    } else {
                        l.max(lo + 1.0)
                    };
                    st.effect.params.insert(name, v.clamp(0.0, 255.0));
                } else {
                    let v = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32;
                    st.effect.params.insert(name, v as f64);
                }
                st.pick = None;
            }
        }
        let thumb = preview.map(|p| p.img);
        if spec.id == "tone_curve" {
            let hist = thumb.as_ref().map(|t| histogram(t));
            tone_curve_part(ui, st, hist.as_ref(), thumb.as_deref(), node_pick, app);
        } else if spec.params.is_empty() {
            ui.label(tr("dialog.no_settings"));
        } else {
            // The settings panel, with the Reset, undo and redo row and
            // the Preview box under it.
            // Room for the presets, Preview, Show Original and All
            // pages rows.
            let below = before_after::STEPS_H + 120.0;
            before_after::panel(ui, "fx_params_scroll", below, |ui| {
                if spec.id == "contrast_enhancement" {
                    // The chosen channel's histogram (brightness for all).
                    let ch = st
                        .effect
                        .params
                        .get("channel")
                        .map(|v| v.max(0.0) as usize)
                        .unwrap_or(0)
                        .min(3);
                    let hist = thumb.as_ref().map(|t| channel_histogram(t, ch));
                    levels_part(ui, st, hist.as_ref(), thumb.as_deref());
                }
                for p in spec.params {
                    let r = ui
                        .vertical(|ui| {
                            param_stacked(ui, p, &mut st.effect.params, Some(&mut st.pick))
                        })
                        .response;
                    before_after::mark(ui, p.name, r.rect);
                    ui.add_space(2.0);
                }
            });
            before_after::steps_for(
                ui,
                egui::Id::new("fx_steps"),
                &mut st.effect.params,
                BTreeMap::new(),
                &crate::ui::tips::keyed("dialog.reset"),
            );
        }
        presets_row(ui, app, st);
        preview_row(ui, app, &mut st.preview);
        original_row(ui, app, st);
        all_pages_row(ui, app, st);
    }
}

/// The effect's presets (#1129): a list that puts a saved preset's
/// settings in the dialog, the name for a new one, Save and Delete.
pub(crate) fn presets_row(ui: &mut Ui, app: &mut App, st: &mut EffectState) {
    let presets: Vec<(usize, FxPreset)> = presets_of(&app.settings.fx_presets, &st.effect.id)
        .into_iter()
        .map(|(i, p)| (i, p.clone()))
        .collect();
    let mut delete = None;
    ui.horizontal(|ui| {
        ui.label(tr("dialog.fx_presets"));
        let chosen = presets
            .iter()
            .find(|(_, p)| p.effect.params == st.effect.params)
            .map(|(i, p)| (*i, p.name.clone()));
        let shown = chosen
            .as_ref()
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| tr("dialog.fx_preset_none"));
        egui::ComboBox::from_id_salt("fx_presets")
            .selected_text(shown)
            .width(150.0)
            .show_ui(ui, |ui| {
                if presets.is_empty() {
                    ui.label(tr("dialog.fx_preset_empty"));
                }
                for (_, p) in &presets {
                    let on = chosen.as_ref().is_some_and(|(_, n)| *n == p.name);
                    if ui.selectable_label(on, &p.name).clicked() {
                        st.effect.params = p.effect.params.clone();
                        st.preset_name = p.name.clone();
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "dialog.fx_presets",
                "dialog.fx_presets_desc",
            ));
        if ui
            .add_enabled(chosen.is_some(), egui::Button::new("\u{00D7}").small())
            .rich_tip(tr("dialog.fx_preset_delete"))
            .rich_disabled_tip(tr("dialog.fx_preset_delete"))
            .clicked()
        {
            delete = chosen.map(|(i, _)| i);
        }
    });
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut st.preset_name)
                .desired_width(170.0)
                .hint_text(tr("dialog.fx_preset_name")),
        )
        .rich_tip(tr("dialog.fx_preset_name"));
        if ui
            .ibutton("dialog.fx_preset_save")
            .rich_tip(crate::ui::tips::pair(
                "dialog.fx_preset_save",
                "dialog.fx_preset_save_desc",
            ))
            .clicked()
        {
            let base = tr("dialog.fx_preset_default_name");
            if save_fx_preset(
                &mut app.settings.fx_presets,
                &st.effect,
                &st.preset_name,
                &base,
            ) {
                app.settings.save();
            }
        }
    });
    if let Some(i) = delete {
        if i < app.settings.fx_presets.len() {
            app.settings.fx_presets.remove(i);
            app.settings.save();
        }
    }
}

/// Show Original (held: the drawing without the effect, #1129) and the
/// Settings only box (the dialog without its Before and After panes,
/// #2799).
fn original_row(ui: &mut Ui, app: &mut App, st: &mut EffectState) {
    ui.horizontal(|ui| {
        let held = ui
            .add_enabled(st.preview, crate::ui::btn_icons::Ib::new("dialog.fx_show_original"))
            .rich_tip(crate::ui::tips::pair(
                "dialog.fx_show_original",
                "dialog.fx_show_original_desc",
            ))
            .rich_disabled_tip(crate::ui::tips::pair(
                "dialog.fx_show_original",
                "dialog.fx_show_original_desc",
            ));
        // Held as long as the button pressed on it stays down: egui lets
        // go of a press on a plain button once it is too long for a click
        // (0.8 s), and the effect came back while still held (#6190).
        let pressed_here = ui.input(|i| {
            i.pointer.primary_down()
                && i.pointer.press_origin().is_some_and(|p| held.rect.contains(p))
        });
        st.show_original = st.preview && (held.is_pointer_button_down_on() || pressed_here);
        // Gaussian Blur's small window counts as Values only, and its box
        // turns the small window on and off for it alone (#4484): ticked
        // while the window was small, unticking it did nothing.
        let blur = compact_effect(&st.effect.id);
        let mut only =
            app.settings.fx_settings_only || (blur && !app.settings.fx_blur_previews);
        if ui
            .checkbox(&mut only, tr("dialog.fx_settings_only"))
            .rich_tip(crate::ui::tips::pair(
                "dialog.fx_settings_only",
                "dialog.fx_settings_only_desc",
            ))
            .changed()
        {
            if blur {
                app.settings.fx_blur_previews = !only;
                if !only {
                    app.settings.fx_settings_only = false;
                }
            } else {
                app.settings.fx_settings_only = only;
            }
            // The drawing is where the effect is seen now.
            if only {
                st.preview = true;
            }
            app.settings.save();
        }
        // The settings beside the drawing in the Effects docker instead
        // (#4253): the next frame moves them there.
        if crate::ui::fx_panel::fits(&st.effect.id) {
            let mut panel = app.settings.fx_in_panel;
            if ui
                .checkbox(&mut panel, tr("dialog.fx_in_panel"))
                .rich_tip(crate::ui::tips::keyed("dialog.fx_in_panel"))
                .changed()
            {
                app.settings.fx_in_panel = panel;
                app.settings.save();
            }
        }
    });
}

/// The All pages box, while adding an effect with a picture selected in a
/// drawing of several pages: OK gives the effect to every picture on all
/// pages too (#1551).
pub fn all_pages_row(ui: &mut Ui, app: &App, st: &mut EffectState) {
    if st.edit.is_some() || app.doc().pages.len() < 2 || !app.selection_has_picture() {
        return;
    }
    ui.checkbox(&mut st.all_pages, tr("dialog.fx_all_pages"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.fx_all_pages",
            "dialog.fx_all_pages_desc",
        ));
}

/// The Preview box (the effect on the drawing while the dialog is open)
/// and, while a preview is being made, a busy mark beside it.
pub fn preview_row(ui: &mut Ui, app: &App, preview: &mut bool) {
    ui.horizontal(|ui| {
        ui.checkbox(preview, tr("dialog.preview"))
            .rich_tip(crate::ui::tips::pair(
                "dialog.preview",
                "dialog.live_preview_desc",
            ));
        if *preview && app.fx_preview.busy() {
            ui.spinner();
            ui.label(
                egui::RichText::new(tr("dialog.preview_busy"))
                    .size(11.0)
                    .color(crate::theme::Tokens::text_dim()),
            );
        }
    });
}

/// Choose an effect from the menu: effects without settings apply at
/// once, the others open their dialog.
pub fn choose_effect(app: &mut App, id: &str) {
    let Some(spec) = crate::fx::spec(id) else {
        return;
    };
    if spec.params.is_empty() && id != "tone_curve" {
        app.add_bitmap_effect(new_effect(id));
    } else {
        let mut st = EffectState::new(id);
        // Options: the settings given last time with OK (#6104).
        if app.settings.fx_remember_last {
            if let Some(last) = app.settings.fx_last.get(id) {
                st.effect.params = last.clone();
            }
        }
        app.dialog = crate::ui::dialogs::Dialog::Effect(st);
    }
}

/// The Properties docker's FX section for a bitmap: its effects with
/// show/hide, edit, move up and down and delete, and Add effect.
/// The buttons of a picture effect's row in the Effects section, in the
/// order they read from the left.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FxRowButton {
    Edit,
    Up,
    Down,
    Remove,
}

impl FxRowButton {
    const ALL: [FxRowButton; 4] = [Self::Edit, Self::Up, Self::Down, Self::Remove];
}

pub fn fx_section(app: &mut App, ui: &mut Ui, id: ShapeId) {
    let effects = app.bitmap_effects(id);
    // Live effects listed above it count as effects too (#4231).
    let live = app
        .doc()
        .find_shape(id)
        .is_some_and(|s| !s.effect_stack().is_empty());
    if effects.is_empty() && !live {
        ui.label(
            egui::RichText::new(tr("docker.no_effects"))
                .color(crate::theme::Tokens::text_dim())
                .size(11.0),
        );
    }
    let n = effects.len();
    let alike = app.settings.effect_rows_alike;
    for (i, e) in effects.iter().enumerate() {
        ui.horizontal(|ui| {
            // An eye, as the stack's effects above and the objects in
            // the Objects docker (#4231).
            let vis = !e.visible;
            if crate::ui::effects_docker::eye_button(ui, e.visible)
                .rich_tip(tr("docker.show_hide_effect"))
                .clicked()
            {
                app.edit_bitmap_effects(id, "Show or Hide Effect", move |l| {
                    if let Some(x) = l.get_mut(i) {
                        x.visible = vis;
                    }
                });
            }
            ui.label(tr(&format!("fx.{}", e.id)));
            // Edit, up, down and remove, after the name, or with "Effect
            // rows alike" at the right edge as the stack's rows above,
            // remove last, clear of the scroll bar (#5223).
            let mut row = |ui: &mut Ui, b: FxRowButton| match b {
                FxRowButton::Edit => {
                    if ui
                        .small_button("\u{270F}")
                        .rich_tip(tr("docker.edit_effect"))
                        .clicked()
                    {
                        app.dialog = crate::ui::dialogs::Dialog::Effect(EffectState {
                            effect: e.clone(),
                            edit: Some((id, i)),
                            channel: 0,
                            lab: Default::default(),
                            pick: None,
                            preview: PREVIEW_AT_START,
                            all_pages: false,
                            show_original: false,
                            preset_name: String::new(),
                        });
                    }
                }
                FxRowButton::Up => {
                    if ui
                        .add_enabled(i > 0, egui::Button::new("\u{23F6}").small())
                        .rich_tip(tr("docker.move_up"))
                        .clicked()
                    {
                        app.edit_bitmap_effects(id, "Reorder Effects", move |l| l.swap(i, i - 1));
                    }
                }
                FxRowButton::Down => {
                    if ui
                        .add_enabled(i + 1 < n, egui::Button::new("\u{23F7}").small())
                        .rich_tip(tr("docker.move_down"))
                        .clicked()
                    {
                        app.edit_bitmap_effects(id, "Reorder Effects", move |l| l.swap(i, i + 1));
                    }
                }
                FxRowButton::Remove => {
                    if ui
                        .small_button("\u{00D7}")
                        .rich_tip(tr("docker.delete_effect"))
                        .clicked()
                    {
                        app.edit_bitmap_effects(id, "Delete Effect", move |l| {
                            if i < l.len() {
                                l.remove(i);
                            }
                        });
                    }
                }
            };
            if alike {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    crate::ui::effects_docker::clear_of_scroll_bar(ui);
                    for b in FxRowButton::ALL.into_iter().rev() {
                        row(ui, b);
                    }
                });
            } else {
                for b in FxRowButton::ALL {
                    row(ui, b);
                }
            }
        });
    }
    let resp = ui
        .ibutton("docker.add_effect")
        .rich_tip(crate::ui::tips::keyed("docker.add_effect"));
    egui::Popup::menu(&resp)
        .id(egui::Id::new("fx_add_menu"))
        .style(crate::ui::menus::menu_popup_style)
        .show(|ui| {
            crate::ui::menus::body(ui, |ui| {
                for (key, group) in crate::fx::groups() {
                    ui.menu_button(tr(key), |ui| {
                        for s in group {
                            if ui.button(tr(&format!("fx.{}", s.id))).clicked() {
                                choose_effect(app, s.id);
                                ui.close();
                            }
                        }
                    });
                }
            })
        });
}

#[cfg(test)]
mod tests {
    use super::channel_key_of;

    #[test]
    fn effect_presets_are_saved_by_effect_and_name() {
        use super::{presets_of, save_fx_preset};
        let mut all = Vec::new();
        let mut blur = crate::fx::new_effect("gaussian_blur");
        blur.params.insert("radius".into(), 3.0);
        blur.visible = false;
        assert!(save_fx_preset(&mut all, &blur, "  ", "Preset"));
        assert!(save_fx_preset(&mut all, &blur, "", "Preset"));
        assert_eq!(all[0].name, "Preset 1");
        assert_eq!(all[1].name, "Preset 2");
        assert!(all[0].effect.visible, "kept shown");
        let emboss = crate::fx::new_effect("emboss");
        assert!(save_fx_preset(&mut all, &emboss, "Soft", "Preset"));
        // The same name replaces the settings.
        blur.params.insert("radius".into(), 9.0);
        assert!(save_fx_preset(&mut all, &blur, "Preset 1", "Preset"));
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].effect.params["radius"], 9.0);
        let blurs = presets_of(&all, "gaussian_blur");
        assert_eq!(blurs.len(), 2);
        assert_eq!(presets_of(&all, "emboss")[0].0, 2);
        // The settings file keeps them.
        let json = serde_json::to_string(&all).expect("json");
        let back: Vec<super::FxPreset> = serde_json::from_str(&json).expect("back");
        assert_eq!(back, all);
    }

    #[test]
    fn presets_keep_numbers_only() {
        let p = super::read_preset(
            r#"{"rgbn": 2, "rgb0x": 0, "rgb0y": 10.5, "name": "x", "bad": null}"#,
        )
        .expect("preset");
        assert_eq!(p.len(), 3);
        assert_eq!(p["rgb0y"], 10.5);
        assert!(super::read_preset("[1, 2]").is_none());
        assert!(super::read_preset("not json").is_none());
    }

    #[test]
    fn resetting_a_channel_leaves_the_others() {
        for k in ["r0x", "r12y", "rn", "rlinear", "rstyle", "rgamma"] {
            assert!(channel_key_of(k, "r"), "{k}");
        }
        for k in ["rgb0x", "rgbn", "rgbstyle", "rx", "red"] {
            assert!(!channel_key_of(k, "r"), "{k}");
        }
        assert!(channel_key_of("rgb3y", "rgb"));
    }
}

#[cfg(test)]
mod show_original_tests {
    use super::*;

    /// #6190: Show Original held down for seconds keeps the drawing
    /// without the effect; it came back after the press grew too long
    /// for a click, the button still held.
    #[test]
    fn show_original_stays_on_while_held_for_seconds() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let mut st = EffectState::new("gaussian_blur");
        st.preview = true;
        let rect = std::cell::Cell::new(egui::Rect::NOTHING);
        let frame = |events: Vec<egui::Event>, t: f64, st: &mut EffectState, app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                time: Some(t),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let top = ui.cursor().min;
                    original_row(ui, app, st);
                    rect.set(egui::Rect::from_min_size(top, egui::vec2(10.0, 10.0)));
                });
            });
            out.textures_delta.clear();
        };
        frame(Vec::new(), 0.0, &mut st, &mut app);
        let at = rect.get().center();
        frame(
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.1,
            &mut st,
            &mut app,
        );
        let mut t = 0.1;
        while t < 3.0 {
            t += 0.1;
            frame(Vec::new(), t, &mut st, &mut app);
            assert!(st.show_original, "let go at {t:.1} s while still held");
        }
        frame(
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            t + 0.1,
            &mut st,
            &mut app,
        );
        frame(Vec::new(), t + 0.2, &mut st, &mut app);
        assert!(!st.show_original);
    }
}
