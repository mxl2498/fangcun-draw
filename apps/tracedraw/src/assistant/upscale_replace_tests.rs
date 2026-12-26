use super::{PendingReplacement, ReplaceError};
use crate::app::App;
use crate::assistant::nondestruct_edit::{Bitmap, Edit, MaskShape, Original, Session};
use crate::assistant::nondestruct_manifest::{from_result, sha256_hex, EditManifest, ReasonCode};
use crate::assistant::snapshot::SelectionSnapshot;
use tracedraw_core::document::ShapeKind;
use tracedraw_core::geometry::{Affine, Rect};
use tracedraw_core::{Command, ShapeId};

fn setup() -> (App, ShapeId, ShapeId, Bitmap) {
    let mut app = App::headless();
    let image = image::RgbaImage::from_pixel(5, 3, image::Rgba([200, 0, 20, 255]));
    let source = ShapeKind::Bitmap {
        rect: Rect::new(10., 20., 120., 75.),
        width_px: 5,
        height_px: 3,
        png: crate::bitmap_fx::encode(&image).unwrap().into(),
        fx: None,
    };
    let id = app.new_shape(source.clone()).unwrap();
    // A second valid target makes accidental retargeting observable.
    let other = app.new_shape(source).unwrap();
    app.engine
        .run(&Command::SetOpacity {
            shapes: vec![id],
            opacity: 0.625,
        })
        .unwrap();
    app.engine
        .run(&Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::translate((7., -3.)) * Affine::rotate(0.3),
        })
        .unwrap();
    app.select(vec![id]);
    let candidate = Bitmap::solid(10, 6, [0, 200, 90, 180]).unwrap();
    (app, id, other, candidate)
}

#[test]
fn confirm_returns_original_and_only_replaces_pixels_until_one_undo() {
    let (mut app, id, _, candidate) = setup();
    let original = app.doc().clone();
    let pending = PendingReplacement::prepare(&app, &candidate).unwrap();
    let retained = pending.confirm(&mut app).unwrap();
    assert_eq!(retained, original.find_shape(id).unwrap().kind);

    // Compare decoded pixels without depending on PNG compression settings.
    let mut expected = original.clone();
    let ShapeKind::Bitmap {
        width_px,
        height_px,
        png,
        ..
    } = &mut expected.find_shape_mut(id).unwrap().kind
    else {
        panic!("expected a bitmap source");
    };
    let ShapeKind::Bitmap { png: actual, .. } = &app.doc().find_shape(id).unwrap().kind else {
        panic!("expected a bitmap replacement");
    };
    let decoded = crate::bitmap_fx::decode(actual).unwrap();
    assert_eq!(decoded.dimensions(), (10, 6));
    assert_eq!(decoded.as_raw().as_slice(), candidate.pixels());
    *width_px = 10;
    *height_px = 6;
    *png = actual.clone();
    // This also checks the crop rectangle, layer order, opacity and transform.
    assert_eq!(app.doc(), &expected);
    app.undo();
    assert_eq!(app.doc(), &original);
}

#[test]
fn replace_inside_a_clip_preserves_the_frame_and_undo_restores_contents() {
    let (mut app, id, _, candidate) = setup();
    let frame = app.new_shape(ShapeKind::Rect {
        rect: Rect::new(20., 30., 60., 55.),
        radius: 0.,
        corners: None,
    }).unwrap();
    app.engine.run(&Command::PlaceInside { contents: vec![id], frame }).unwrap();
    app.select(vec![id]);
    let original = app.doc().clone();
    assert_eq!(original.ancestors(id), vec![frame]);
    let pending = PendingReplacement::prepare(&app, &candidate).unwrap();
    pending.confirm(&mut app).unwrap();
    let mut restored = app.doc().clone();
    assert_ne!(restored.find_shape(id).unwrap().kind, original.find_shape(id).unwrap().kind);
    restored.find_shape_mut(id).unwrap().kind = original.find_shape(id).unwrap().kind.clone();
    assert_eq!(restored, original);
    app.undo();
    assert_eq!(app.doc(), &original);
}

#[test]
fn active_preview_blocks_confirmation_without_consuming_the_preview() {
    let (mut app, _, _, candidate) = setup();
    let original = app.doc().clone();
    let pending = PendingReplacement::prepare(&app, &candidate).unwrap();
    app.engine.begin_preview();
    assert_eq!(pending.confirm(&mut app).unwrap_err(), ReplaceError::Blocked);
    assert!(app.engine.in_preview());
    app.engine.withdraw_preview();
    assert_eq!(app.doc(), &original);
}

#[test]
fn reject_linked_source_without_detaching_it() {
    let (mut app, id, _, candidate) = setup();
    app.engine.run(&Command::SetObjectData {
        shape: id,
        data: vec![(crate::package::LINK_KEY.into(), "sample.png".into())],
    }).unwrap();
    let original = app.doc().clone();
    assert_eq!(PendingReplacement::prepare(&app, &candidate).unwrap_err(), ReplaceError::UnsupportedSource);
    assert_eq!(app.doc(), &original);
}

#[test]
fn cancel_leaves_document_and_revision_untouched() {
    let (app, _, _, candidate) = setup();
    let original = app.doc().clone();
    let revision = app.engine.revision();
    PendingReplacement::prepare(&app, &candidate).unwrap().cancel();
    assert_eq!(app.doc(), &original);
    assert_eq!(app.engine.revision(), revision);
}

#[test]
fn changed_selection_rejects_both_late_results_and_pending_confirmation() {
    let (mut app, _, other, candidate) = setup();
    let snapshot = SelectionSnapshot::take(&app);
    let pending = PendingReplacement::prepare(&app, &candidate).unwrap();
    let original = app.doc().clone();
    let revision = app.engine.revision();
    app.select(vec![other]);
    assert_eq!(PendingReplacement::prepare_from(&app, snapshot, &candidate).unwrap_err(), ReplaceError::Stale);
    assert_eq!(pending.confirm(&mut app).unwrap_err(), ReplaceError::Stale);
    assert_eq!(app.doc(), &original);
    assert_eq!(app.engine.revision(), revision);
}

#[test]
fn unrelated_edit_invalidates_snapshot_and_confirmation_without_changing_selection() {
    let (mut app, _, other, candidate) = setup();
    let snapshot = SelectionSnapshot::take(&app);
    let pending = PendingReplacement::prepare(&app, &candidate).unwrap();
    app.engine
        .run(&Command::SetOpacity {
            shapes: vec![other],
            opacity: 0.5,
        })
        .unwrap();
    let edited = app.doc().clone();
    let revision = app.engine.revision();
    assert_eq!(PendingReplacement::prepare_from(&app, snapshot, &candidate).unwrap_err(), ReplaceError::Stale);
    assert_eq!(pending.confirm(&mut app).unwrap_err(), ReplaceError::Stale);
    assert_eq!(app.doc(), &edited);
    assert_eq!(app.engine.revision(), revision);
}

#[test]
fn prepare_rejects_unchanged_size_and_scaling_only_one_axis() {
    let (app, _, _, _) = setup();
    let original = app.doc().clone();
    let revision = app.engine.revision();
    for (width, height) in [(5, 3), (10, 3), (5, 6)] {
        let candidate = Bitmap::solid(width, height, [0, 200, 90, 180]).unwrap();
        assert_eq!(
            PendingReplacement::prepare(&app, &candidate).unwrap_err(),
            ReplaceError::InvalidScale,
            "unexpectedly accepted {width}x{height}"
        );
    }
    assert_eq!(app.doc(), &original);
    assert_eq!(app.engine.revision(), revision);
}

fn edit_result(edit: Edit) -> (EditManifest, Bitmap) {
    let original = Original::new(Bitmap::solid(5, 3, [200, 0, 20, 255]).unwrap());
    let mut session = Session::begin(&original);
    let report = session.apply(edit).unwrap();
    let manifest = from_result(&session, &report, "edit-1", &"a".repeat(64)).unwrap();
    (manifest, session.working().clone())
}

fn prepare_edit(
    app: &App,
    snapshot: SelectionSnapshot,
    manifest: &EditManifest,
    pixels: &Bitmap,
) -> Result<PendingReplacement, ReplaceError> {
    PendingReplacement::prepare_edit_from(
        app,
        snapshot,
        "edit-1",
        &"a".repeat(64),
        &manifest.to_json().unwrap(),
        pixels,
    )
}

#[test]
fn edited_pixels_preserve_clip_placement_rotation_and_order_until_one_undo() {
    for edit in [
        Edit::Crop {
            x: 1,
            y: 0,
            width: 3,
            height: 2,
        },
        Edit::Mask {
            shape: MaskShape::Rect {
                x: 0,
                y: 0,
                width: 2,
                height: 1,
            },
            invert: false,
        },
        Edit::ColorAdjust {
            brightness: 20,
            contrast: 0,
            saturation: 0,
        },
    ] {
        let (mut app, id, _, _) = setup();
        let frame = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(20., 30., 60., 55.),
                radius: 0.,
                corners: None,
            })
            .unwrap();
        app.engine
            .run(&Command::PlaceInside {
                contents: vec![id],
                frame,
            })
            .unwrap();
        app.select(vec![id]);
        let original = app.doc().clone();
        let snapshot = SelectionSnapshot::take(&app);
        let (manifest, pixels) = edit_result(edit);
        let pending = prepare_edit(&app, snapshot, &manifest, &pixels).unwrap();
        assert_eq!(app.doc(), &original);
        let retained = pending.confirm(&mut app).unwrap();
        assert_eq!(retained, original.find_shape(id).unwrap().kind);

        let mut expected = original.clone();
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            ..
        } = &mut expected.find_shape_mut(id).unwrap().kind
        else {
            panic!("expected a bitmap");
        };
        let ShapeKind::Bitmap { png: actual, .. } = &app.doc().find_shape(id).unwrap().kind else {
            panic!("expected the edited bitmap");
        };
        let decoded = crate::bitmap_fx::decode(actual).unwrap();
        assert_eq!(decoded.dimensions(), (pixels.width(), pixels.height()));
        assert_eq!(decoded.as_raw().as_slice(), pixels.pixels());
        *width_px = pixels.width();
        *height_px = pixels.height();
        *png = actual.clone();
        assert_eq!(app.doc(), &expected);
        app.undo();
        assert_eq!(app.doc(), &original);
    }
}

#[test]
fn refused_or_mismatched_edit_never_changes_the_drawing() {
    let (app, _, _, _) = setup();
    let original = app.doc().clone();
    let revision = app.engine.revision();
    let (manifest, pixels) = edit_result(Edit::Crop {
        x: 0,
        y: 1,
        width: 4,
        height: 2,
    });
    let changes: &[fn(&mut EditManifest)] = &[
        |m| m.succeeded = false,
        |m| m.reason = Some(ReasonCode::InvalidValue),
        |m| m.replace_original = true,
        |m| m.width_px += 1,
        |m| m.alpha = "none".into(),
        |m| m.color.bits = 16,
        |m| m.color.model = "gray".into(),
        |m| m.color.icc_sha256 = Some("b".repeat(64)),
        |m| m.task.push('2'),
        |m| m.capability_digest = "b".repeat(64),
        |m| m.original_sha256 = "c".repeat(64),
        |m| m.image_sha256 = "d".repeat(64),
    ];
    for change in changes {
        let mut bad = manifest.clone();
        change(&mut bad);
        assert!(prepare_edit(&app, SelectionSnapshot::take(&app), &bad, &pixels).is_err());
    }
    assert_eq!(app.doc(), &original);
    assert_eq!(app.engine.revision(), revision);
}

#[test]
fn an_empty_or_enlarged_result_is_invalid_even_with_a_matching_checksum() {
    let (app, _, _, enlarged) = setup();
    let (mut manifest, _) = edit_result(Edit::Crop {
        x: 0,
        y: 0,
        width: 3,
        height: 2,
    });
    for pixels in [Bitmap::EMPTY, enlarged] {
        manifest.width_px = pixels.width();
        manifest.height_px = pixels.height();
        manifest.image_sha256 = sha256_hex(pixels.pixels());
        assert_eq!(
            prepare_edit(&app, SelectionSnapshot::take(&app), &manifest, &pixels).unwrap_err(),
            ReplaceError::InvalidEdit
        );
    }
}

#[test]
fn edits_cannot_follow_selection_to_an_identical_bitmap() {
    let (mut app, _, other, _) = setup();
    let original = app.doc().clone();
    let (manifest, pixels) = edit_result(Edit::Crop {
        x: 1,
        y: 0,
        width: 4,
        height: 2,
    });
    let snapshot = SelectionSnapshot::take(&app);
    let pending = prepare_edit(&app, snapshot.clone(), &manifest, &pixels).unwrap();
    app.select(vec![other]);
    assert_eq!(
        prepare_edit(&app, snapshot, &manifest, &pixels).unwrap_err(),
        ReplaceError::Stale
    );
    assert_eq!(pending.confirm(&mut app).unwrap_err(), ReplaceError::Stale);
    assert_eq!(app.doc(), &original);
}
