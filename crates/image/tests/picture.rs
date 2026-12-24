//! A picture in memory.
use tanda_image::{Error, Picture, MAX_PIXELS, MAX_SIDE};

#[test]
fn a_picture_has_four_bytes_for_each_pixel() {
    let picture = Picture::new(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 255]).unwrap();
    assert_eq!((picture.width(), picture.height(), picture.rgba()), (2, 1, &[1, 2, 3, 4, 5, 6, 7, 255][..]));
    assert!(!picture.is_opaque());
    assert!(Picture::new(1, 1, vec![0, 0, 0, 255]).unwrap().is_opaque());
    assert_eq!(format!("{picture:?}"), "Picture(2 by 1, 8 bytes)");
    assert_eq!(picture.into_rgba(), [1, 2, 3, 4, 5, 6, 7, 255]);
    let message = |width, height, rgba: Vec<u8>| Picture::new(width, height, rgba).unwrap_err();
    assert_eq!(message(2, 2, vec![0; 15]), Error::Broken("a picture of 2 by 2 needs 16 bytes, and there are 15".into()));
    assert_eq!(message(2, 2, vec![0; 17]), Error::Broken("a picture of 2 by 2 needs 16 bytes, and there are 17".into()));
    assert_eq!(message(0, 2, vec![]), Error::Broken("a picture of 0 by 2 has no pixels".into()));
    assert_eq!(message(2, 0, vec![]), Error::Broken("a picture of 2 by 0 has no pixels".into()));
    for (width, height) in [(MAX_SIDE + 1, 1), (1, MAX_SIDE + 1), (6001, 6000), (u32::MAX, u32::MAX)] {
        assert!(matches!(message(width, height, vec![]), Error::Limit(text) if text.contains("too big")), "{width} {height}");
    }
    assert!(u64::from(MAX_SIDE) * u64::from(MAX_SIDE) > MAX_PIXELS);
    assert!(Picture::new(MAX_SIDE, 1, vec![0; MAX_SIDE as usize * 4]).is_ok());
}
