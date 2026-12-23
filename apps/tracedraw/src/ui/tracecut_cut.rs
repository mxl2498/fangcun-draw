//! The settings of TraceCut's Cut tools in the TraceCut window: plotter
//! output (with the test cut), CNC toolpaths, weeding, bridges, cut
//! order, CutContour and registration marks. See docs/behavior/tracecut.md.

use crate::ui::btn_icons::IconUi;
use crate::app::Units;
use crate::i18n::tr;
use crate::tracecut::{ToolId, TraceCutState, WeedClick};
use crate::tracecut_send::{Destination, CAN_SEND};
use crate::ui::tips::RichTip;
use crate::ui::tracecut::{length, row};
use egui::Ui;
use tracedraw_tracecut::cnc::{self, CncSpec, Lead, Milling, Ramp, Side, Zero};
use tracedraw_tracecut::laser::{self, Firmware, GroupBy, Mode};
use tracedraw_tracecut::cut::hpgl::{Machine, Origin, MAX_PASSES};
use tracedraw_tracecut::cut::marks::MarkStyle;
use tracedraw_tracecut::cut::order::{Direction, StartAt};
use tracedraw_tracecut::cut::weed::{WeedMode, MAX_DIVIDERS};

/// What a Cut tool's settings asked for besides a change of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Cut the test square now.
    TestCut,
    /// Laser Output: run the frame of the job.
    LaserFrame,
    /// Laser Output: run the material test grid.
    LaserTest,
    /// Laser Output: save the laser lines as a clean DXF.
    LaserDxf,
}

/// A plain number field.
fn number(ui: &mut Ui, v: &mut f64, range: (f64, f64), decimals: usize, tip: &str) {
    let mut x = *v;
    let r = ui
        .add_sized(
            [110.0, 22.0],
            crate::ui::field::NumField::new(&mut x)
                .range(range.0..=range.1)
                .max_decimals(decimals),
        )
        .rich_tip(crate::ui::tips::keyed(tip));
    if r.changed() && x.is_finite() {
        *v = x.clamp(range.0, range.1);
    }
}

/// A whole-number field.
fn count(ui: &mut Ui, v: &mut u32, range: (u32, u32), tip: &str) {
    let mut x = f64::from(*v);
    number(ui, &mut x, (f64::from(range.0), f64::from(range.1)), 0, tip);
    *v = x.round().clamp(f64::from(range.0), f64::from(range.1)) as u32;
}

/// A list of `options`, each named by its i18n key.
fn choice<T: PartialEq + Copy>(ui: &mut Ui, id: &str, v: &mut T, options: &[(T, &str)], tip: &str) {
    let shown = options
        .iter()
        .find(|(o, _)| o == v)
        .map(|(_, k)| tr(k))
        .unwrap_or_default();
    crate::ui::keynav::ComboBox::from_id_salt(("tracecut", id))
        .selected_text(shown)
        .width(200.0)
        .show_ui(ui, |ui| {
            for (o, k) in options {
                ui.selectable_value(v, *o, tr(k));
            }
        })
        .response
        .rich_tip(crate::ui::tips::keyed(tip));
}

/// A check box with its tip.
fn check(ui: &mut Ui, v: &mut bool, key: &str) {
    ui.checkbox(v, tr(key))
        .rich_tip(crate::ui::tips::keyed(key));
}

/// The settings of a Cut tool other than the clean-up ones; `None` for
/// those.
pub fn settings(ui: &mut Ui, units: Units, st: &mut TraceCutState) -> Option<Action> {
    let mut action = None;
    match st.tool {
        ToolId::PlotterOutput => action = plotter(ui, units, st),
        ToolId::CncToolpath => cnc_settings(ui, units, &mut st.settings.cnc),
        ToolId::LaserOutput => action = laser_settings(ui, units, st),
        ToolId::Weeding => {
            let s = &mut st.settings.weeding;
            row(ui, &tr("tracecut.weed_mode"), |ui| {
                choice(
                    ui,
                    "weed_mode",
                    &mut s.mode,
                    &[
                        (WeedMode::Lines, "tracecut.weed_lines"),
                        (WeedMode::Boxes, "tracecut.weed_boxes"),
                        (WeedMode::Rows, "tracecut.weed_rows"),
                    ],
                    "tracecut.weed_mode",
                )
            });
            match s.mode {
                WeedMode::Lines => {
                    row(ui, &tr("tracecut.weed_gap"), |ui| {
                        length(ui, units, &mut s.gap, (0.0, 100.0), "tracecut.weed_gap")
                    });
                    row(ui, &tr("tracecut.weed_shorten"), |ui| {
                        length(
                            ui,
                            units,
                            &mut s.shorten,
                            (0.0, 100.0),
                            "tracecut.weed_shorten",
                        )
                    });
                    row(ui, &tr("tracecut.weed_dividers"), |ui| {
                        count(
                            ui,
                            &mut s.dividers,
                            (0, MAX_DIVIDERS),
                            "tracecut.weed_dividers",
                        )
                    });
                }
                // Lines across between rows of objects, the waste peeled
                // in strips (#4423).
                WeedMode::Rows => {
                    row(ui, &tr("tracecut.weed_gap"), |ui| {
                        length(ui, units, &mut s.gap, (0.0, 100.0), "tracecut.weed_rows_gap")
                    });
                    row(ui, "", |ui| check(ui, &mut s.between, "tracecut.weed_between"));
                }
                WeedMode::Boxes => {
                    row(ui, &tr("tracecut.weed_box_x"), |ui| {
                        length(
                            ui,
                            units,
                            &mut s.box_x,
                            (0.0, 1000.0),
                            "tracecut.weed_box_x",
                        )
                    });
                    row(ui, &tr("tracecut.weed_box_y"), |ui| {
                        length(
                            ui,
                            units,
                            &mut s.box_y,
                            (0.0, 1000.0),
                            "tracecut.weed_box_y",
                        )
                    });
                }
            }
            row(ui, "", |ui| check(ui, &mut s.frame, "tracecut.weed_frame"));
            if s.frame {
                row(ui, &tr("tracecut.weed_margin"), |ui| {
                    length(
                        ui,
                        units,
                        &mut s.margin,
                        (0.0, 1000.0),
                        "tracecut.weed_margin",
                    )
                });
            }
            // Lines put in by clicks in the preview, across or up and
            // down, as many as needed (#5722).
            let t = &mut st.settings;
            row(ui, &tr("tracecut.weed_click"), |ui| {
                choice(
                    ui,
                    "weed_click",
                    &mut t.weed_click,
                    &[
                        (WeedClick::Off, "tracecut.weed_click_off"),
                        (WeedClick::Across, "tracecut.weed_click_across"),
                        (WeedClick::UpDown, "tracecut.weed_click_updown"),
                    ],
                    "tracecut.weed_click",
                )
            });
            if !t.weed_clicks.is_empty() {
                row(ui, "", |ui| {
                    if ui
                        .ibutton("tracecut.weed_click_clear")
                        .rich_tip(crate::ui::tips::keyed("tracecut.weed_click_clear"))
                        .clicked()
                    {
                        t.weed_clicks.clear();
                    }
                });
            }
        }
        ToolId::Bridges => {
            let s = &mut st.settings.bridges;
            row(ui, &tr("tracecut.bridge_length"), |ui| {
                length(
                    ui,
                    units,
                    &mut s.length,
                    (0.1, 100.0),
                    "tracecut.bridge_length",
                )
            });
            row(ui, &tr("tracecut.bridge_count"), |ui| {
                ui.radio_value(&mut s.per_outline, true, tr("tracecut.bridge_per_outline"))
                    .rich_tip(crate::ui::tips::keyed("tracecut.bridge_per_outline"));
                ui.radio_value(&mut s.per_outline, false, tr("tracecut.bridge_every"))
                    .rich_tip(crate::ui::tips::keyed("tracecut.bridge_every"));
            });
            if s.per_outline {
                row(ui, "", |ui| {
                    count(ui, &mut s.count, (1, 100), "tracecut.bridge_per_outline")
                });
            } else {
                row(ui, "", |ui| {
                    length(
                        ui,
                        units,
                        &mut s.every,
                        (1.0, 10_000.0),
                        "tracecut.bridge_every",
                    )
                });
            }
            row(ui, &tr("tracecut.bridge_min"), |ui| {
                length(
                    ui,
                    units,
                    &mut s.min_outline,
                    (0.0, 100_000.0),
                    "tracecut.bridge_min",
                )
            });
        }
        ToolId::CutOrder => {
            let s = &mut st.settings.order;
            row(ui, &tr("tracecut.order_start"), |ui| {
                choice(
                    ui,
                    "order_start",
                    &mut s.start,
                    &[
                        (StartAt::Nearest, "tracecut.start_nearest"),
                        (StartAt::BottomLeft, "tracecut.start_bottom_left"),
                        (StartAt::Keep, "tracecut.start_keep"),
                    ],
                    "tracecut.order_start",
                )
            });
            row(ui, &tr("tracecut.order_direction"), |ui| {
                choice(
                    ui,
                    "order_direction",
                    &mut s.direction,
                    &[
                        (Direction::Keep, "tracecut.direction_keep"),
                        (Direction::Clockwise, "tracecut.direction_cw"),
                        (Direction::CounterClockwise, "tracecut.direction_ccw"),
                    ],
                    "tracecut.order_direction",
                )
            });
            row(ui, "", |ui| {
                check(ui, &mut s.inner_first, "tracecut.inner_first")
            });
        }
        ToolId::CutContour => {
            let s = &mut st.settings.contour;
            row(ui, &tr("tracecut.contour_width"), |ui| {
                length(
                    ui,
                    units,
                    &mut s.width,
                    (0.0, 10.0),
                    "tracecut.contour_width",
                )
            });
            row(ui, "", |ui| {
                check(ui, &mut s.remove_fill, "tracecut.contour_remove_fill")
            });
            // A bleed in the object's colour, and one merged cut line
            // round each object (#2098).
            row(ui, &tr("tracecut.contour_bleed"), |ui| {
                length(
                    ui,
                    units,
                    &mut s.bleed,
                    crate::tracecut_cut::BLEED_RANGE,
                    "tracecut.contour_bleed",
                )
            });
            row(ui, "", |ui| {
                check(ui, &mut s.merge, "tracecut.contour_merge")
            });
        }
        ToolId::RegistrationMarks => {
            let s = &mut st.settings.marks;
            row(ui, &tr("tracecut.marks_place"), |ui| {
                ui.radio_value(&mut s.page, false, tr("tracecut.marks_around"))
                    .rich_tip(crate::ui::tips::keyed("tracecut.marks_around"));
                ui.radio_value(&mut s.page, true, tr("tracecut.marks_page"))
                    .rich_tip(crate::ui::tips::keyed("tracecut.marks_page"));
            });
            let r = &mut s.spec;
            row(ui, &tr("tracecut.marks_style"), |ui| {
                choice(
                    ui,
                    "marks_style",
                    &mut r.style,
                    &[
                        (MarkStyle::Square, "tracecut.mark_square"),
                        (MarkStyle::Circle, "tracecut.mark_circle"),
                        (MarkStyle::Corner, "tracecut.mark_corner"),
                    ],
                    "tracecut.marks_style",
                )
            });
            if r.style == MarkStyle::Corner {
                row(ui, &tr("tracecut.mark_arm"), |ui| {
                    length(
                        ui,
                        units,
                        &mut r.corner_length,
                        (1.0, 200.0),
                        "tracecut.mark_arm",
                    )
                });
                row(ui, &tr("tracecut.mark_arm_width"), |ui| {
                    length(
                        ui,
                        units,
                        &mut r.corner_width,
                        (0.1, 50.0),
                        "tracecut.mark_arm_width",
                    )
                });
            } else {
                row(ui, &tr("tracecut.mark_size"), |ui| {
                    length(ui, units, &mut r.size, (0.5, 100.0), "tracecut.mark_size")
                });
            }
            row(ui, &tr("tracecut.mark_offset"), |ui| {
                length(
                    ui,
                    units,
                    &mut r.offset,
                    (0.0, 200.0),
                    "tracecut.mark_offset",
                )
            });
            row(ui, &tr("tracecut.mark_spacing"), |ui| {
                length(
                    ui,
                    units,
                    &mut r.spacing,
                    (0.0, 10_000.0),
                    "tracecut.mark_spacing",
                )
            });
        }
        _ => {}
    }
    action
}

/// CNC Toolpath: the tool, the side and direction, the depths, the
/// rates, the origin, the ramps and leads and the holding tabs.
fn cnc_settings(ui: &mut Ui, units: Units, s: &mut CncSpec) {
    row(ui, &tr("tracecut.cnc_tool"), |ui| {
        length(
            ui,
            units,
            &mut s.tool_diameter,
            cnc::TOOL_RANGE,
            "tracecut.cnc_tool",
        )
    });
    row(ui, &tr("tracecut.cnc_side"), |ui| {
        choice(
            ui,
            "cnc_side",
            &mut s.side,
            &[
                (Side::Auto, "tracecut.cnc_side_auto"),
                (Side::Outside, "tracecut.cnc_side_outside"),
                (Side::Inside, "tracecut.cnc_side_inside"),
                (Side::OnLine, "tracecut.cnc_side_on"),
            ],
            "tracecut.cnc_side",
        )
    });
    row(ui, &tr("tracecut.cnc_direction"), |ui| {
        choice(
            ui,
            "cnc_direction",
            &mut s.milling,
            &[
                (Milling::Conventional, "tracecut.cnc_conventional"),
                (Milling::Climb, "tracecut.cnc_climb"),
            ],
            "tracecut.cnc_direction",
        )
    });
    row(ui, &tr("tracecut.cnc_depth"), |ui| {
        length(
            ui,
            units,
            &mut s.depth,
            cnc::DEPTH_RANGE,
            "tracecut.cnc_depth",
        )
    });
    row(ui, &tr("tracecut.cnc_pass_depth"), |ui| {
        length(
            ui,
            units,
            &mut s.pass_depth,
            cnc::DEPTH_RANGE,
            "tracecut.cnc_pass_depth",
        )
    });
    row(ui, &tr("tracecut.cnc_safe_z"), |ui| {
        length(
            ui,
            units,
            &mut s.safe_z,
            cnc::SAFE_Z_RANGE,
            "tracecut.cnc_safe_z",
        )
    });
    row(ui, &tr("tracecut.cnc_feed"), |ui| {
        number(ui, &mut s.feed, cnc::RATE_RANGE, 0, "tracecut.cnc_feed")
    });
    row(ui, &tr("tracecut.cnc_plunge"), |ui| {
        number(ui, &mut s.plunge, cnc::RATE_RANGE, 0, "tracecut.cnc_plunge")
    });
    row(ui, &tr("tracecut.cnc_spindle"), |ui| {
        number(
            ui,
            &mut s.spindle,
            cnc::SPINDLE_RANGE,
            0,
            "tracecut.cnc_spindle",
        )
    });
    row(ui, &tr("tracecut.cnc_tolerance"), |ui| {
        length(
            ui,
            units,
            &mut s.tolerance,
            cnc::TOLERANCE_RANGE,
            "tracecut.cnc_tolerance",
        )
    });
    row(ui, &tr("tracecut.cnc_origin"), |ui| {
        choice(
            ui,
            "cnc_origin",
            &mut s.zero,
            &[
                (Zero::JobCorner, "tracecut.cnc_origin_corner"),
                (Zero::Origin, "tracecut.cnc_origin_ruler"),
            ],
            "tracecut.cnc_origin",
        )
    });
    row(ui, &tr("tracecut.cnc_ramp"), |ui| {
        choice(
            ui,
            "cnc_ramp",
            &mut s.ramp,
            &[
                (Ramp::Off, "tracecut.cnc_ramp_off"),
                (Ramp::Smooth, "tracecut.cnc_ramp_smooth"),
                (Ramp::ZigZag, "tracecut.cnc_ramp_zigzag"),
            ],
            "tracecut.cnc_ramp",
        )
    });
    if s.ramp != Ramp::Off {
        row(ui, &tr("tracecut.cnc_ramp_length"), |ui| {
            length(
                ui,
                units,
                &mut s.ramp_length,
                cnc::RAMP_RANGE,
                "tracecut.cnc_ramp_length",
            )
        });
    }
    row(ui, &tr("tracecut.cnc_lead"), |ui| {
        choice(
            ui,
            "cnc_lead",
            &mut s.lead,
            &[
                (Lead::Off, "tracecut.cnc_lead_off"),
                (Lead::Line, "tracecut.cnc_lead_line"),
                (Lead::Arc, "tracecut.cnc_lead_arc"),
            ],
            "tracecut.cnc_lead",
        )
    });
    if s.lead != Lead::Off {
        row(ui, &tr("tracecut.cnc_lead_length"), |ui| {
            length(
                ui,
                units,
                &mut s.lead_length,
                cnc::LEAD_RANGE,
                "tracecut.cnc_lead_length",
            )
        });
    }
    row(ui, "", |ui| check(ui, &mut s.tabs, "tracecut.cnc_tabs"));
    if s.tabs {
        row(ui, &tr("tracecut.cnc_tab_count"), |ui| {
            count(
                ui,
                &mut s.tab_count,
                cnc::TAB_COUNT_RANGE,
                "tracecut.cnc_tab_count",
            )
        });
        row(ui, &tr("tracecut.cnc_tab_width"), |ui| {
            length(
                ui,
                units,
                &mut s.tab_width,
                cnc::TAB_RANGE,
                "tracecut.cnc_tab_width",
            )
        });
        row(ui, &tr("tracecut.cnc_tab_height"), |ui| {
            length(
                ui,
                units,
                &mut s.tab_height,
                cnc::TAB_RANGE,
                "tracecut.cnc_tab_height",
            )
        });
    }
    // The machine's own commands round the job (#4343).
    for (text, key, hint) in [
        (&mut s.header, "tracecut.cnc_header", "M8"),
        (&mut s.footer, "tracecut.cnc_footer", "M9"),
    ] {
        row(ui, &tr(key), |ui| {
            ui.add_sized(
                [200.0, 48.0],
                egui::TextEdit::multiline(text)
                    .code_editor()
                    .desired_rows(2)
                    .hint_text(hint),
            )
            .rich_tip(crate::ui::tips::keyed(key));
        });
    }
}

/// The i18n key of a laser mode's name.
fn mode_key(m: Mode) -> &'static str {
    match m {
        Mode::Cut => "tracecut.laser_mode_cut",
        Mode::Score => "tracecut.laser_mode_score",
        Mode::Engrave => "tracecut.laser_mode_engrave",
        Mode::Skip => "tracecut.laser_mode_skip",
    }
}

/// Where a program goes: a file, a port or the network.
fn destination_rows(
    ui: &mut Ui,
    dest: &mut Destination,
    port: &mut String,
    host: &mut String,
    hint: &str,
) {
    if !CAN_SEND {
        return;
    }
    row(ui, &tr("tracecut.destination"), |ui| {
        for d in Destination::ALL {
            ui.radio_value(dest, d, tr(d.key()))
                .rich_tip(crate::ui::tips::keyed(d.key()));
        }
    });
    match dest {
        Destination::Port => {
            row(ui, &tr("tracecut.port"), |ui| {
                ui.add_sized([200.0, 22.0], egui::TextEdit::singleline(port))
                    .rich_tip(crate::ui::tips::keyed("tracecut.port"));
            });
        }
        Destination::Network => {
            row(ui, &tr("tracecut.host"), |ui| {
                ui.add_sized(
                    [200.0, 22.0],
                    egui::TextEdit::singleline(host).hint_text(hint),
                )
                .rich_tip(crate::ui::tips::keyed("tracecut.host"));
            });
        }
        Destination::File => {}
    }
}

/// Laser Output: the firmware, a row of settings per laser layer of the
/// selection, the beam and curve settings, where the program goes, the
/// frame, the material test and the DXF.
fn laser_settings(ui: &mut Ui, units: Units, st: &mut TraceCutState) -> Option<Action> {
    let mut action = None;
    let keys = st.laser_keys.clone();
    let s = &mut st.settings.laser;
    let before = s.spec.firmware;
    row(ui, &tr("tracecut.laser_firmware"), |ui| {
        choice(
            ui,
            "laser_firmware",
            &mut s.spec.firmware,
            &[
                (Firmware::Grbl, "tracecut.laser_grbl"),
                (Firmware::Marlin, "tracecut.laser_marlin"),
            ],
            "tracecut.laser_firmware",
        )
    });
    if s.spec.firmware != before {
        s.spec.max_power = s.spec.firmware.default_max_power();
    }
    row(ui, &tr("tracecut.laser_max_power"), |ui| {
        number(
            ui,
            &mut s.spec.max_power,
            laser::MAX_POWER_RANGE,
            0,
            "tracecut.laser_max_power",
        )
    });
    if s.spec.firmware == Firmware::Grbl {
        row(ui, "", |ui| check(ui, &mut s.spec.dynamic, "tracecut.laser_dynamic"));
    }
    row(ui, &tr("tracecut.laser_group_by"), |ui| {
        choice(
            ui,
            "laser_group_by",
            &mut s.spec.group_by,
            &[
                (GroupBy::Color, "tracecut.laser_by_color"),
                (GroupBy::Layer, "tracecut.laser_by_layer"),
            ],
            "tracecut.laser_group_by",
        )
    });
    if keys.is_empty() {
        row(ui, "", |ui| {
            ui.label(egui::RichText::new(tr("tracecut.laser_no_layers")).weak())
        });
    }
    for (key, color) in &keys {
        ui.separator();
        row(ui, &tr("tracecut.laser_layer"), |ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            ui.painter().rect_filled(
                r,
                2.0,
                egui::Color32::from_rgb(color[0], color[1], color[2]),
            );
            ui.label(egui::RichText::new(key).strong());
        });
        let ls = s.spec.layer(key);
        let mut edit = ls;
        row(ui, &tr("tracecut.laser_mode"), |ui| {
            choice(
                ui,
                &format!("laser_mode_{key}"),
                &mut edit.mode,
                &Mode::ALL.map(|m| (m, mode_key(m))),
                "tracecut.laser_mode",
            )
        });
        if edit.mode != ls.mode {
            // A new mode starts from its own power and speed.
            edit = laser::LayerSpec::for_mode(edit.mode);
        }
        if edit.mode != Mode::Skip {
            row(ui, &tr("tracecut.laser_power"), |ui| {
                number(ui, &mut edit.power, laser::POWER_RANGE, 1, "tracecut.laser_power")
            });
            row(ui, &tr("tracecut.laser_speed"), |ui| {
                number(ui, &mut edit.speed, laser::SPEED_RANGE, 1, "tracecut.laser_speed")
            });
            row(ui, &tr("tracecut.passes"), |ui| {
                count(ui, &mut edit.passes, laser::PASSES_RANGE, "tracecut.passes")
            });
            if edit.mode == Mode::Engrave {
                row(ui, &tr("tracecut.laser_interval"), |ui| {
                    length(
                        ui,
                        units,
                        &mut edit.interval,
                        laser::INTERVAL_RANGE,
                        "tracecut.laser_interval",
                    )
                });
            }
            row(ui, "", |ui| check(ui, &mut edit.air, "tracecut.laser_air"));
        }
        if edit != ls {
            *s.spec.layer_mut(key) = edit;
        }
    }
    ui.separator();
    row(ui, &tr("tracecut.laser_overscan"), |ui| {
        length(
            ui,
            units,
            &mut s.spec.overscan,
            laser::OVERSCAN_RANGE,
            "tracecut.laser_overscan",
        )
    });
    row(ui, &tr("tracecut.cnc_tolerance"), |ui| {
        length(
            ui,
            units,
            &mut s.spec.tolerance,
            laser::TOLERANCE_RANGE,
            "tracecut.cnc_tolerance",
        )
    });
    row(ui, &tr("tracecut.cnc_origin"), |ui| {
        choice(
            ui,
            "laser_origin",
            &mut s.spec.zero,
            &[
                (Zero::JobCorner, "tracecut.cnc_origin_corner"),
                (Zero::Origin, "tracecut.cnc_origin_ruler"),
            ],
            "tracecut.laser_origin",
        )
    });
    row(ui, "", |ui| {
        check(ui, &mut s.spec.inner_first, "tracecut.inner_first")
    });
    destination_rows(
        ui,
        &mut s.destination,
        &mut s.port,
        &mut s.host,
        "192.168.1.30:23",
    );
    if CAN_SEND && s.destination != Destination::File {
        row(ui, "", |ui| check(ui, &mut s.wait_ok, "tracecut.laser_wait_ok"));
    }
    ui.separator();
    row(ui, &tr("tracecut.laser_frame_power"), |ui| {
        number(
            ui,
            &mut s.spec.frame_power,
            laser::POWER_RANGE,
            1,
            "tracecut.laser_frame_power",
        )
    });
    row(ui, &tr("tracecut.laser_frame_speed"), |ui| {
        number(
            ui,
            &mut s.spec.frame_speed,
            laser::SPEED_RANGE,
            1,
            "tracecut.laser_frame_speed",
        );
        if ui
            .ibutton("tracecut.laser_frame")
            .rich_tip(crate::ui::tips::keyed("tracecut.laser_frame"))
            .clicked()
        {
            action = Some(Action::LaserFrame);
        }
    });
    ui.separator();
    let t = &mut s.spec.test;
    row(ui, &tr("tracecut.laser_test_mode"), |ui| {
        choice(
            ui,
            "laser_test_mode",
            &mut t.mode,
            &[Mode::Engrave, Mode::Score, Mode::Cut].map(|m| (m, mode_key(m))),
            "tracecut.laser_test_mode",
        )
    });
    row(ui, &tr("tracecut.laser_test_power"), |ui| {
        number(ui, &mut t.power_min, laser::POWER_RANGE, 1, "tracecut.laser_test_power");
        ui.label("-");
        number(ui, &mut t.power_max, laser::POWER_RANGE, 1, "tracecut.laser_test_power");
    });
    row(ui, &tr("tracecut.laser_test_speed"), |ui| {
        number(ui, &mut t.speed_min, laser::SPEED_RANGE, 1, "tracecut.laser_test_speed");
        ui.label("-");
        number(ui, &mut t.speed_max, laser::SPEED_RANGE, 1, "tracecut.laser_test_speed");
    });
    row(ui, &tr("tracecut.laser_test_steps"), |ui| {
        count(ui, &mut t.columns, laser::STEPS_RANGE, "tracecut.laser_test_steps");
        ui.label("x");
        count(ui, &mut t.rows, laser::STEPS_RANGE, "tracecut.laser_test_steps");
    });
    row(ui, &tr("tracecut.laser_test_cell"), |ui| {
        length(ui, units, &mut t.cell, laser::CELL_RANGE, "tracecut.laser_test_cell")
    });
    row(ui, &tr("tracecut.laser_test_gap"), |ui| {
        length(ui, units, &mut t.gap, laser::GAP_RANGE, "tracecut.laser_test_gap")
    });
    if t.mode == Mode::Engrave {
        row(ui, &tr("tracecut.laser_interval"), |ui| {
            length(
                ui,
                units,
                &mut t.interval,
                laser::INTERVAL_RANGE,
                "tracecut.laser_interval",
            )
        });
    }
    row(ui, "", |ui| {
        check(ui, &mut t.labels, "tracecut.laser_test_labels");
        if ui
            .ibutton("tracecut.laser_test")
            .rich_tip(crate::ui::tips::keyed("tracecut.laser_test"))
            .clicked()
        {
            action = Some(Action::LaserTest);
        }
    });
    ui.separator();
    row(ui, "", |ui| {
        if ui
            .ibutton("tracecut.laser_dxf")
            .rich_tip(crate::ui::tips::keyed("tracecut.laser_dxf"))
            .clicked()
        {
            action = Some(Action::LaserDxf);
        }
    });
    action
}

/// Plotter Output: the machine and its knife, the order, where the job
/// goes, and the test cut.
fn plotter(ui: &mut Ui, units: Units, st: &mut TraceCutState) -> Option<Action> {
    let s = &mut st.settings.plotter;
    let mut action = None;
    // The machine sets the commands; a profile with commands of its own
    // shows as Custom.
    let mut machine = Machine::of(&s.profile);
    row(ui, &tr("tracecut.machine"), |ui| {
        let shown = match machine {
            Some(m) => tr(machine_key(m)),
            None => tr("tracecut.machine_custom"),
        };
        crate::ui::keynav::ComboBox::from_id_salt(("tracecut", "machine"))
            .selected_text(shown)
            .width(200.0)
            .show_ui(ui, |ui| {
                for m in Machine::ALL {
                    ui.selectable_value(&mut machine, Some(m), tr(machine_key(m)));
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("tracecut.machine"));
    });
    if let Some(m) = machine {
        if Machine::of(&s.profile) != Some(m) {
            s.profile = m.apply(&s.profile);
        }
    }
    let p = &mut s.profile;
    row(ui, &tr("tracecut.knife_offset"), |ui| {
        length(
            ui,
            units,
            &mut p.knife_offset,
            (0.0, 2.0),
            "tracecut.knife_offset",
        )
    });
    row(ui, &tr("tracecut.overcut"), |ui| {
        length(ui, units, &mut p.overcut, (0.0, 10.0), "tracecut.overcut")
    });
    row(ui, &tr("tracecut.passes"), |ui| {
        count(ui, &mut p.passes, (1, MAX_PASSES), "tracecut.passes")
    });
    row(ui, &tr("tracecut.speed"), |ui| {
        number(ui, &mut p.velocity, (0.0, 2000.0), 1, "tracecut.speed")
    });
    row(ui, &tr("tracecut.force"), |ui| {
        number(ui, &mut p.force, (0.0, 2000.0), 0, "tracecut.force")
    });
    row(ui, &tr("tracecut.origin"), |ui| {
        choice(
            ui,
            "origin",
            &mut p.origin,
            &[
                (Origin::BottomLeft, "tracecut.origin_bottom_left"),
                (Origin::BottomRight, "tracecut.origin_bottom_right"),
                (Origin::TopLeft, "tracecut.origin_top_left"),
                (Origin::TopRight, "tracecut.origin_top_right"),
            ],
            "tracecut.origin",
        )
    });
    row(ui, "", |ui| {
        check(ui, &mut p.mirror, "tracecut.mirror");
        check(ui, &mut p.rotate, "tracecut.rotate");
    });
    row(ui, "", |ui| {
        check(ui, &mut p.weed_frame, "tracecut.weed_frame")
    });
    if p.weed_frame {
        row(ui, &tr("tracecut.weed_margin"), |ui| {
            length(
                ui,
                units,
                &mut p.weed_margin,
                (0.0, 1000.0),
                "tracecut.weed_margin",
            )
        });
    }
    // Stop past the job (#5577), off at first.
    row(ui, "", |ui| {
        check(ui, &mut p.advance_after, "tracecut.advance_after")
    });
    if p.advance_after {
        row(ui, &tr("tracecut.advance_gap"), |ui| {
            length(
                ui,
                units,
                &mut p.advance_gap,
                (0.0, 1000.0),
                "tracecut.advance_gap",
            )
        });
    }
    row(ui, "", |ui| {
        check(ui, &mut s.optimize, "tracecut.optimize");
        if s.optimize {
            check(ui, &mut s.inner_first, "tracecut.inner_first");
        }
    });
    if CAN_SEND {
        row(ui, &tr("tracecut.destination"), |ui| {
            for d in Destination::ALL {
                ui.radio_value(&mut s.destination, d, tr(d.key()))
                    .rich_tip(crate::ui::tips::keyed(d.key()));
            }
        });
        match s.destination {
            Destination::Port => {
                row(ui, &tr("tracecut.port"), |ui| {
                    ui.add_sized([200.0, 22.0], egui::TextEdit::singleline(&mut s.port))
                        .rich_tip(crate::ui::tips::keyed("tracecut.port"));
                });
                // The port's speed and handshake, set before each job
                // (#4626); "As set" leaves the port alone.
                row(ui, &tr("tracecut.port_speed"), |ui| {
                    let name = |b: u32| {
                        if b == 0 {
                            tr("tracecut.port_speed_as_set")
                        } else {
                            b.to_string()
                        }
                    };
                    crate::ui::keynav::ComboBox::from_id_salt(("tracecut", "port_speed"))
                        .selected_text(name(s.port_setup.baud))
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for b in crate::tracecut_send::BAUDS {
                                ui.selectable_value(&mut s.port_setup.baud, b, name(b));
                            }
                        })
                        .response
                        .rich_tip(crate::ui::tips::keyed("tracecut.port_speed"));
                });
                if s.port_setup.baud != 0 {
                    row(ui, &tr("tracecut.port_flow"), |ui| {
                        let options: Vec<_> = crate::tracecut_send::Flow::ALL
                            .iter()
                            .map(|f| (*f, f.key()))
                            .collect();
                        choice(ui, "port_flow", &mut s.port_setup.flow, &options, "tracecut.port_flow");
                    });
                }
            }
            Destination::Network => {
                row(ui, &tr("tracecut.host"), |ui| {
                    ui.add_sized(
                        [200.0, 22.0],
                        egui::TextEdit::singleline(&mut s.host).hint_text("192.168.1.20:9100"),
                    )
                    .rich_tip(crate::ui::tips::keyed("tracecut.host"));
                });
            }
            Destination::File => {}
        }
    }
    row(ui, &tr("tracecut.test_size"), |ui| {
        length(
            ui,
            units,
            &mut s.test_size,
            (5.0, 200.0),
            "tracecut.test_size",
        );
        if ui
            .ibutton("tracecut.test_cut")
            .rich_tip(crate::ui::tips::keyed("tracecut.test_cut"))
            .clicked()
        {
            action = Some(Action::TestCut);
        }
    });
    action
}

/// The i18n key of a built-in machine's name.
fn machine_key(m: Machine) -> &'static str {
    match m {
        Machine::Hpgl => "tracecut.machine_hpgl",
        Machine::HpglPenSelect => "tracecut.machine_hpgl_pen",
        Machine::HpglLines => "tracecut.machine_hpgl_lines",
    }
}

/// TraceCut > Cut Queue (#5236): how the knife moves, where the jobs go,
/// the buttons that add the selection and send the queue, and the list
/// of jobs with their material, copies and place.
pub fn queue_panel(app: &mut crate::app::App, ui: &mut Ui, st: &mut TraceCutState) {
    use crate::tracecut_queue::MAX_COPIES;
    let q = &mut st.settings.queue;
    row(ui, "", |ui| check(ui, &mut q.smooth_curves, "tracecut.queue_smooth"));
    row(ui, &tr("tracecut.queue_corner_limit"), |ui| {
        number(ui, &mut q.corner_limit, (0.0, 180.0), 0, "tracecut.queue_corner_limit")
    });
    row(ui, &tr("tracecut.queue_corner_speed"), |ui| {
        number(ui, &mut q.corner_velocity, (0.0, 2000.0), 1, "tracecut.queue_corner_speed")
    });
    row(ui, "", |ui| check(ui, &mut q.pause_between, "tracecut.queue_pause"));
    // Nested copies (#5419, Options > General, off at first).
    if app.settings.tracecut.nest_queue {
        row(ui, "", |ui| check(ui, &mut q.nest, "tracecut.queue_nest"));
        if q.nest {
            row(ui, &tr("tracecut.queue_media_width"), |ui| {
                number(ui, &mut q.media_width, (10.0, 10_000.0), 0, "tracecut.queue_media_width")
            });
            row(ui, &tr("tracecut.queue_nest_gap"), |ui| {
                number(ui, &mut q.nest_gap, (0.0, 100.0), 1, "tracecut.queue_nest_gap")
            });
        }
    } else {
        q.nest = false;
    }
    let q = q.clone();
    let plotter = st.plotter_settings();
    let dest = plotter.destination.usable();
    let to = match dest {
        Destination::File => tr(dest.key()),
        _ => format!("{} {}", tr(dest.key()), plotter.target()),
    };
    row(ui, &tr("tracecut.destination"), |ui| {
        ui.label(to);
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!app.selection.is_empty(), crate::ui::btn_icons::Ib::new("tracecut.queue_add"))
            .rich_tip(crate::ui::tips::keyed("tracecut.queue_add"))
            .clicked()
        {
            app.tracecut_queue_add(&plotter, &q);
        }
        let send = if q.pause_between {
            "tracecut.queue_send_next"
        } else {
            "tracecut.queue_send_all"
        };
        if ui
            .add_enabled(
                !app.tracecut_queue_pending().is_empty(),
                crate::ui::btn_icons::Ib::new(send),
            )
            .rich_tip(crate::ui::tips::keyed(send))
            .clicked()
        {
            app.tracecut_queue_send(&plotter, &q, Some(ui.ctx().clone()));
        }
        if ui
            .add_enabled(
                app.cut_queue.iter().any(|j| j.sent),
                crate::ui::btn_icons::Ib::new("tracecut.queue_clear_sent"),
            )
            .rich_tip(crate::ui::tips::keyed("tracecut.queue_clear_sent"))
            .clicked()
        {
            app.cut_queue.retain(|j| !j.sent);
        }
    });
    let n = app.cut_queue.len();
    // (job, -1 up, 1 down, 0 remove)
    let mut change: Option<(usize, i8)> = None;
    egui::Grid::new("tracecut_cut_queue")
        .num_columns(5)
        .striped(true)
        .show(ui, |ui| {
            for i in 0..n {
                let Some(j) = app.cut_queue.get_mut(i) else {
                    break;
                };
                ui.label(if j.sent { "\u{2714}" } else { " " })
                    .rich_tip(tr("tracecut.queue_sent"));
                ui.label(j.name.as_str());
                ui.add(
                    egui::TextEdit::singleline(&mut j.material)
                        .desired_width(90.0)
                        .hint_text(tr("tracecut.queue_material")),
                )
                .rich_tip(crate::ui::tips::keyed("tracecut.queue_material"));
                count(ui, &mut j.copies, (1, MAX_COPIES), "tracecut.queue_copies");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(i > 0, egui::Button::new("\u{23F6}").small())
                        .rich_tip(tr("docker.move_up"))
                        .clicked()
                    {
                        change = Some((i, -1));
                    }
                    if ui
                        .add_enabled(i + 1 < n, egui::Button::new("\u{23F7}").small())
                        .rich_tip(tr("docker.move_down"))
                        .clicked()
                    {
                        change = Some((i, 1));
                    }
                    if ui
                        .small_button("\u{00D7}")
                        .rich_tip(tr("effects.remove"))
                        .clicked()
                    {
                        change = Some((i, 0));
                    }
                });
                ui.end_row();
            }
        });
    match change {
        Some((i, 0)) if i < app.cut_queue.len() => {
            app.cut_queue.remove(i);
        }
        Some((i, d)) => app.tracecut_queue_move(i, d < 0),
        None => {}
    }
}
