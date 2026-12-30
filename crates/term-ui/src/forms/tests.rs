//! Form geometry regression tests: viewport caret following and select popups.
use super::viewport::follow_caret;
use gpui::px;
use super::*;

#[test]
fn viewport_keeps_caret_visible_and_clamps_after_shrinking() {
    assert_eq!(
        follow_caret(px(0.0), px(100.0), px(300.0), px(300.0)),
        px(202.0)
    );
    assert_eq!(
        follow_caret(px(202.0), px(100.0), px(300.0), px(0.0)),
        px(0.0)
    );
    assert_eq!(
        follow_caret(px(200.0), px(100.0), px(40.0), px(40.0)),
        px(0.0)
    );
    assert_eq!(
        follow_caret(px(50.0), px(100.0), px(300.0), px(80.0)),
        px(50.0)
    );
}

#[test]
fn select_height_is_natural_without_an_explicit_limit() {
    assert_eq!(
        select_menu_height_at_scale(3, 1.0),
        select_menu_height(3)
    );
    assert_eq!(
        select_menu_height_at_scale(3, 1.1),
        (3.0 * 29.0 + 2.0 * 5.0) / 1.1
    );
    assert_eq!(
        select_requested_height(20, None),
        select_menu_height(20)
    );
    assert_eq!(select_requested_height(20, Some(320.0)), 320.0);
    assert_eq!(
        select_requested_height(2, Some(320.0)),
        select_menu_height(2)
    );
}

#[test]
fn tall_popup_is_clipped_on_roomier_side_without_overlapping_trigger() {
    let (_, _, y, height, below) =
        select_popup_rect_fit(10.0, 250.0, 100.0, 26.0, 320.0, 450.0);
    assert!(!below);
    assert!(height < 320.0);
    assert!(y >= 4.0);
    assert_eq!(y + height + SELECT_GAP, 250.0);
    let (_, _, y, height, below) =
        select_popup_rect_fit(10.0, 50.0, 100.0, 26.0, 320.0, 450.0);
    assert!(below);
    assert_eq!((y, height), (82.0, 320.0));
}

#[test]
fn popup_uses_shared_gap_alignment_and_flips() {
    let h = select_menu_height(6);
    assert_eq!(
        select_popup_rect(20.0, 40.0, 120.0, 26.0, h, 400.0),
        (20.0, 120.0, 72.0, true)
    );
    assert_eq!(
        select_popup_rect(20.0, 330.0, 120.0, 26.0, h, 400.0),
        (20.0, 120.0, 330.0 - h - SELECT_GAP, false)
    );
}
