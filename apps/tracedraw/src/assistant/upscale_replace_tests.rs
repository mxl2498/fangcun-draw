use super::{PendingReplacement, ReplaceError};
use crate::app::App;
use crate::assistant::nondestruct_edit::Bitmap;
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
