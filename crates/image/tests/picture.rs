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

/// A picture of 3 by 2 whose pixels are numbered: 1 2 3 above 4 5 6.
fn numbered() -> Picture {
    Picture::new(3, 2, (1..=6u8).flat_map(|n| [n, n + 10, n + 20, n + 30]).collect()).unwrap()
}

/// The first byte of each pixel, row after row.
fn numbers(picture: &Picture) -> Vec<u8> {
    assert!(picture.rgba().chunks(4).all(|p| p[1] == p[0] + 10 && p[2] == p[0] + 20 && p[3] == p[0] + 30));
    assert_eq!(picture.rgba().len(), picture.width() as usize * picture.height() as usize * 4);
    picture.rgba().chunks(4).map(|pixel| pixel[0]).collect()
}

#[test]
fn crop_cuts_a_rectangle_out() {
    let picture = numbered();
    assert_eq!(picture.crop(0, 0, 3, 2), Ok(picture.clone()));
    let part = picture.crop(1, 0, 2, 2).unwrap();
    assert_eq!((part.width(), part.height(), numbers(&part)), (2, 2, vec![2, 3, 5, 6]));
    assert_eq!(numbers(&picture.crop(2, 1, 1, 1).unwrap()), [6]);
    assert_eq!(numbers(&picture.crop(0, 1, 3, 1).unwrap()), [4, 5, 6]);
    let message = |x, y, width, height| picture.crop(x, y, width, height).unwrap_err().to_string();
    assert_eq!(message(1, 0, 3, 2), "a rectangle of 3 by 2 at 1, 0 is not inside of a picture of 3 by 2");
    assert_eq!(message(0, 1, 3, 2), "a rectangle of 3 by 2 at 0, 1 is not inside of a picture of 3 by 2");
    assert_eq!(message(3, 0, 1, 1), "a rectangle of 1 by 1 at 3, 0 is not inside of a picture of 3 by 2");
    assert_eq!(message(0, 2, 1, 1), "a rectangle of 1 by 1 at 0, 2 is not inside of a picture of 3 by 2");
    assert_eq!(
        message(u32::MAX, u32::MAX, u32::MAX, u32::MAX),
        format!("a rectangle of {0} by {0} at {0}, {0} is not inside of a picture of 3 by 2", u32::MAX)
    );
    assert_eq!(message(1, 1, u32::MAX, 1), format!("a rectangle of {} by 1 at 1, 1 is not inside of a picture of 3 by 2", u32::MAX));
    assert_eq!(message(0, 0, 0, 1), "a picture of 0 by 1 has no pixels");
    assert_eq!(message(0, 0, 1, 0), "a picture of 1 by 0 has no pixels");
    assert_eq!(message(3, 2, 0, 0), "a picture of 0 by 0 has no pixels");
}

#[test]
fn flips() {
    let picture = numbered();
    let mirror = picture.flip_horizontal();
    assert_eq!((mirror.width(), mirror.height(), numbers(&mirror)), (3, 2, vec![3, 2, 1, 6, 5, 4]));
    let upside = picture.flip_vertical();
    assert_eq!((upside.width(), upside.height(), numbers(&upside)), (3, 2, vec![4, 5, 6, 1, 2, 3]));
    assert_eq!(mirror.flip_horizontal(), picture);
    assert_eq!(upside.flip_vertical(), picture);
    assert_eq!(numbers(&mirror.flip_vertical()), [6, 5, 4, 3, 2, 1]);
    let one = Picture::new(1, 1, vec![1, 11, 21, 31]).unwrap();
    assert_eq!((one.flip_horizontal(), one.flip_vertical()), (one.clone(), one));
}

#[test]
fn scale_makes_squares_of_pixels() {
    let picture = numbered();
    assert_eq!(picture.scale(1), Ok(picture.clone()));
    let double = picture.scale(2).unwrap();
    assert_eq!((double.width(), double.height()), (6, 4));
    assert_eq!(numbers(&double), [1, 1, 2, 2, 3, 3, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 4, 4, 5, 5, 6, 6]);
    let triple = picture.scale(3).unwrap();
    assert_eq!((triple.width(), triple.height()), (9, 6));
    for y in 0..6 {
        for x in 0..9 {
            assert_eq!(numbers(&triple)[y * 9 + x], numbers(&picture)[y / 3 * 3 + x / 3]);
        }
    }
    // A sprite cut out of what was scaled is the sprite scaled
    assert_eq!(triple.crop(3, 3, 3, 3), picture.crop(1, 1, 1, 1).unwrap().scale(3));
    assert_eq!(picture.scale(0).unwrap_err(), Error::Broken("a picture cannot be scaled by 0: the smallest number is 1".into()));
    // 3 by 2 is within the limits up to 5461 times for the side, and less for the pixels
    assert_eq!(
        picture.scale(5462).unwrap_err(),
        Error::Limit("a picture of 16386 by 10924 is too big: at most 16384 on a side and 36000000 pixels together".into())
    );
    assert!(matches!(picture.scale(2500), Err(Error::Limit(text)) if text.starts_with("a picture of 7500 by 5000 is too big")));
    assert!(matches!(picture.scale(u32::MAX), Err(Error::Limit(_))));
    let wide = Picture::new(MAX_SIDE, 1, vec![9; MAX_SIDE as usize * 4]).unwrap();
    assert!(matches!(wide.scale(2), Err(Error::Limit(_))));
    let big = picture.scale(2449).unwrap();
    assert_eq!((big.width(), big.height(), big.rgba().len()), (7347, 4898, 7347 * 4898 * 4));
    assert_eq!(big.rgba()[big.rgba().len() - 4..], [6, 16, 26, 36]);
}
