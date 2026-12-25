use crate::app::App;
use tracedraw_core::geometry::{Affine, Point, Rect, Size};
use tracedraw_core::{Command, ShapeKind};

fn shape_count(app: &App) -> usize {
    app.doc().all_layers().map(|layer| layer.shapes.len()).sum()
}

fn shape(app: &App, id: tracedraw_core::ShapeId) -> tracedraw_core::Shape {
    app.doc().find_shape(id).expect("shape exists").clone()
}

#[test]
fn each_canvas_object_can_be_edited_and_undone_redone_on_its_own() {
    let mut app = App::headless();

    let first_page = app.doc().pages[0].id;
    app.engine
        .run(&Command::AddPage {
            name: Some("Q06 page".into()),
            size: Size::new(210.0, 297.0),
            layer: None,
        })
        .expect("add page");
    let page = app.doc().pages[1].id;
    app.engine
        .run(&Command::ResizePage {
            page,
            size: Size::new(300.0, 200.0),
        })
        .expect("resize page");
    assert_eq!(app.doc().pages[1].size, Size::new(300.0, 200.0));
    app.undo();
    assert_eq!(app.doc().pages[1].size, Size::new(210.0, 297.0));
    app.redo();
    assert_eq!(app.doc().pages[1].size, Size::new(300.0, 200.0));
    app.undo();
    app.undo();
    assert_eq!(app.doc().pages.len(), 1);
    app.redo();
    assert_eq!(app.doc().pages[1].id, page);
    app.undo();
    assert_eq!(app.doc().pages[0].id, first_page);

    let shape_id = app
        .new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 30.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("create shape");
    let shape_before_edit = shape(&app, shape_id);
    app.engine
        .run(&Command::TransformShapes {
            shapes: vec![shape_id],
            transform: Affine::translate((5.0, 0.0)),
        })
        .expect("edit shape");
    let shape_after_edit = shape(&app, shape_id);
    assert_ne!(shape_after_edit, shape_before_edit);
    app.undo();
    assert_eq!(shape(&app, shape_id), shape_before_edit);
    app.redo();
    assert_eq!(shape(&app, shape_id), shape_after_edit);
    app.undo();
    app.undo();
    assert_eq!(shape_count(&app), 0);

    app.settings.autocorrect.enabled = false;
    app.start_text(Point::new(10.0, 10.0), None);
    app.text_insert("Q06 sample");
    app.finish_text();
    let text_id = *app.selection.first().expect("new text selected");
    let text_before_edit = shape(&app, text_id);
    app.begin_text_edit(text_id);
    app.text_insert(" edited");
    app.finish_text();
    let text_after_edit = shape(&app, text_id);
    assert_ne!(text_after_edit, text_before_edit);
    app.undo();
    assert_eq!(shape(&app, text_id), text_before_edit);
    app.redo();
    assert_eq!(shape(&app, text_id), text_after_edit);
    app.undo();
    app.undo();
    assert_eq!(shape_count(&app), 0);

    let image_path =
        std::env::temp_dir().join(format!("tracedraw-q06-{}-image.png", std::process::id()));
    image::RgbaImage::from_pixel(4, 3, image::Rgba([90, 120, 180, 255]))
        .save(&image_path)
        .expect("write synthetic image");
    app.import_bitmap(&image_path);
    let image_id = *app.selection.first().expect("imported image selected");
    let image_before_edit = shape(&app, image_id);
    app.engine
        .run(&Command::TransformShapes {
            shapes: vec![image_id],
            transform: Affine::translate((5.0, 0.0)),
        })
        .expect("edit image");
    let image_after_edit = shape(&app, image_id);
    assert_ne!(image_after_edit, image_before_edit);
    app.undo();
    assert_eq!(shape(&app, image_id), image_before_edit);
    app.redo();
    assert_eq!(shape(&app, image_id), image_after_edit);
    app.undo();
    app.undo();
    assert_eq!(shape_count(&app), 0);
    std::fs::remove_file(image_path).expect("remove synthetic image");
}

#[test]
fn invalid_page_dimensions_and_unreadable_images_leave_no_partial_edit() {
    let mut app = App::headless();
    let original = app.doc().clone();

    for size in [
        Size::new(0.0, 20.0),
        Size::new(-1.0, 20.0),
        Size::new(f64::NAN, 20.0),
        Size::new(20.0, f64::INFINITY),
    ] {
        assert!(
            app.engine
                .run(&Command::AddPage {
                    name: Some("invalid".into()),
                    size,
                    layer: None,
                })
                .is_err(),
            "accepted invalid page size {size:?}"
        );
        assert_eq!(
            app.doc(),
            &original,
            "failed page creation changed document"
        );
        assert!(app.engine.history_labels().0.is_empty());
    }

    let page = original.pages[0].id;
    for cmd in [
        Command::InsertPage {
            at: 1,
            name: None,
            size: Size::new(10.0, 0.0),
            layer: None,
            shapes: Vec::new(),
        },
        Command::ResizePage {
            page,
            size: Size::new(10.0, f64::NAN),
        },
    ] {
        assert!(app.engine.run(&cmd).is_err());
        assert_eq!(app.doc(), &original, "failed page edit changed document");
        assert!(app.engine.history_labels().0.is_empty());
    }

    let missing_image =
        std::env::temp_dir().join(format!("tracedraw-q06-{}-missing.png", std::process::id()));
    let malformed_image = std::env::temp_dir().join(format!(
        "tracedraw-q06-{}-malformed.png",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&missing_image);
    std::fs::write(&malformed_image, b"not an image").expect("write invalid image fixture");
    for path in [&missing_image, &malformed_image] {
        app.import_bitmap(path);
        assert_eq!(app.doc(), &original, "failed image import changed document");
        assert_eq!(shape_count(&app), 0);
        assert!(app.engine.history_labels().0.is_empty());
        assert!(!app.status.is_empty(), "failed import must report an error");
    }
    std::fs::remove_file(malformed_image).expect("remove invalid image fixture");
}
