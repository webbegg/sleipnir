use rune::Pixels;

use super::{ImageSource, Images, NoImages};
use crate::doc::Picture;

fn picture(image: &str, width: u32, height: u32) -> Picture {
    Picture { image: image.into(), width, height, caption: None, side: None }
}

#[test]
fn studio_card_doc_images_resolve_by_id_or_fall_back() {
    let mut images = Images::new();
    images.insert("login-before", Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]));
    assert!(images.get("login-before").is_some());
    assert!(images.get("login-after").is_none(), "an unknown id resolves to nothing");
    assert!(NoImages.get("login-before").is_none());
}

#[test]
fn studio_card_doc_picture_box_scales_down_to_fit_keeping_its_shape() {
    assert_eq!(picture("a", 640, 400).fit(320.0), (320.0, 200.0));
    assert_eq!(picture("a", 200, 100).fit(320.0), (200.0, 100.0), "never scaled up");
    assert_eq!(picture("a", 0, 100).fit(320.0), (0.0, 0.0), "an empty picture has no box (the parser refuses one)");
    assert_eq!(picture("a", 100, 50).fit(-10.0), (0.0, 0.0), "no room, no box");
    assert_eq!(picture("a", 100, 50).fit(0.0), (0.0, 0.0));
}
