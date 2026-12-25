//! FOX-220: app/assets/icon.png without its black square, and the tray icon made from it in every
//! size the tray asks for.

use std::collections::BTreeSet;

use rune::TrayIcon;

const PICTURE: &[u8] = include_bytes!("../assets/icon.png");
const SIDE: u32 = 1024;
/// What the tray takes at 100%, 125%, 150% and 200% display scale.
const TRAY_SIZES: [u32; 4] = [16, 20, 24, 32];
/// Mean difference per colour channel (0 to 255) from icon.png scaled to the same size, drawn on
/// black and on white (the larger one counts). As in FOX-202: a fair resize stays well under it, the
/// three bars, a blank square or the picture with its black square still there are far above.
const MAX_DIFF: f64 = 10.0;
const BACKGROUNDS: [[u8; 3]; 2] = [[0, 0, 0], [255, 255, 255]];

/// Straight RGBA, `width × height`.
struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Image {
    fn of(icon: &TrayIcon) -> Image {
        let bitmap = icon.bitmaps().next().unwrap();
        Image::new(bitmap.width, bitmap.height, bitmap.rgba)
    }

    fn new(width: u32, height: u32, rgba: &[u8]) -> Image {
        Image { width, height, rgba: rgba.to_vec() }
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        self.rgba[i..i + 4].try_into().unwrap()
    }

    /// Alpha of the top-left, top-right, bottom-left and bottom-right pixel.
    fn corners(&self) -> [u8; 4] {
        let (r, b) = (self.width - 1, self.height - 1);
        [(0, 0), (r, 0), (0, b), (r, b)].map(|(x, y)| self.pixel(x, y)[3])
    }
}

fn picture() -> Image {
    Image::of(&TrayIcon::from_png(PICTURE).expect("app/assets/icon.png is a PNG"))
}

/// icon.png scaled to `size` px, in premultiplied space.
fn picture_at(size: u32) -> Image {
    Image::of(&TrayIcon::from_png_resized(PICTURE, size).unwrap())
}

/// Mean difference per colour channel once both are drawn on the same background, the worse of
/// black and white: transparent where one is and the other is not counts.
fn difference(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let over = |p: &[u8], bg: [u8; 3], c: usize| {
        let alpha = f64::from(p[3]) / 255.0;
        f64::from(p[c]) * alpha + f64::from(bg[c]) * (1.0 - alpha)
    };
    let per_background = BACKGROUNDS.map(|bg| {
        let sum: f64 = a
            .chunks_exact(4)
            .zip(b.chunks_exact(4))
            .map(|(p, q)| (0..3).map(|c| (over(p, bg, c) - over(q, bg, c)).abs()).sum::<f64>())
            .sum();
        sum / (a.len() / 4 * 3) as f64
    });
    per_background.into_iter().fold(0.0, f64::max)
}

#[test]
fn tray_icon_is_the_transparent_app_icon_in_every_image_fox220_ac1() {
    let icon = eql_dps::tray::icon();
    let mut wrong = Vec::new();
    let mut corners = Vec::new();
    assert!(icon.bitmaps().next().is_some(), "the tray icon has no image");
    for bitmap in icon.bitmaps() {
        let (w, h) = (bitmap.width, bitmap.height);
        assert_eq!(bitmap.rgba.len(), (w * h * 4) as usize, "{w}×{h} px: its pixels do not match its size");
        assert_eq!(w, h, "the tray icon has a {w}×{h} px image, not square like app/assets/icon.png");
        let diff = difference(bitmap.rgba, &picture_at(w).rgba);
        if diff > MAX_DIFF {
            wrong.push((w, (diff * 10.0).round() / 10.0));
        }
        let corner_alpha = Image::new(w, h, bitmap.rgba).corners();
        if corner_alpha != [0; 4] {
            corners.push((w, corner_alpha));
        }
    }

    assert!(
        wrong.is_empty(),
        "these tray images are not app/assets/icon.png (px, difference; {MAX_DIFF} is allowed): {wrong:?}"
    );
    assert!(corners.is_empty(), "these tray images have corners that are not fully transparent (px, alpha): {corners:?}");
}

#[test]
fn tray_icon_has_each_size_the_tray_asks_for_fox220_ac2() {
    let icon = eql_dps::tray::icon();
    let sizes: Vec<(u32, u32)> = icon.bitmaps().map(|b| (b.width, b.height)).collect();
    let square: BTreeSet<u32> = sizes.iter().filter(|(w, h)| w == h).map(|(w, _)| *w).collect();

    let missing: Vec<_> = TRAY_SIZES.iter().filter(|size| !square.contains(size)).collect();
    assert!(missing.is_empty(), "the tray icon has no {missing:?} px image, so Windows scales one; it has {sizes:?}");
}

#[test]
fn icon_png_has_clear_corners_soft_glow_and_opaque_swords_fox220_ac3() {
    let picture = picture();
    assert_eq!((picture.width, picture.height), (SIDE, SIDE), "app/assets/icon.png is 1024×1024");

    assert_eq!(picture.corners(), [0; 4], "the corners of app/assets/icon.png are not fully transparent");

    // The blue sword runs from the top-left to the middle and the red one from the top-right; their
    // glow is all around them there. Counted in straight colour, so a faint glow still counts.
    let soft = |xs: std::ops::Range<u32>, ys: std::ops::Range<u32>, is_colour: fn([u8; 4]) -> bool| {
        let mut n = 0;
        for y in ys {
            for x in xs.clone() {
                let p = picture.pixel(x, y);
                n += usize::from(is_colour(p) && p[3] > 0 && p[3] < 255);
            }
        }
        n
    };
    let blue = |p: [u8; 4]| i32::from(p[2]) > i32::from(p[0]) + 40;
    let red = |p: [u8; 4]| i32::from(p[0]) > i32::from(p[1]) + 40 && i32::from(p[0]) > i32::from(p[2]) + 40;
    // Out of 90 000 pixels, more than a third of them blue or red today.
    const SOME: usize = 500;
    let blue_glow = soft(100..400, 100..400, blue);
    let red_glow = soft(624..924, 100..400, red);
    assert!(blue_glow >= SOME, "only {blue_glow} semi-transparent blue pixels around the blue sword (top left)");
    assert!(red_glow >= SOME, "only {red_glow} semi-transparent red pixels around the red sword (top right)");

    // Where the swords cross: metal, no outline, no background.
    let mut see_through = Vec::new();
    for y in 496..528 {
        for x in 496..528 {
            if picture.pixel(x, y)[3] != 255 {
                see_through.push((x, y, picture.pixel(x, y)[3]));
            }
        }
    }
    assert!(
        see_through.is_empty(),
        "where the swords cross is not opaque ({} pixels, first (x, y, alpha): {:?})",
        see_through.len(),
        see_through.first()
    );
}
