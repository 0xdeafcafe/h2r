use super::*;

fn picture(width: u32, height: u32) -> Picture {
    let rgba = (0..width * height * 4).map(|i| (i % 251) as u8).collect();
    Picture {
        name: "p".to_owned(),
        width,
        height,
        rgba,
    }
}

#[test]
fn fit_rounds_each_side_to_the_nearest_power_of_two() {
    let f = fit(&picture(100, 30), 1024);
    assert_eq!((f.width, f.height), (128, 32));
    assert_eq!(f.rgba.len(), 128 * 32 * 4);
}

#[test]
fn fit_clamps_to_the_bounds() {
    let f = fit(&picture(100, 1), 64);
    assert_eq!((f.width, f.height), (64, 4));
}

#[test]
fn fit_returns_a_clone_when_already_fitted() {
    let p = picture(16, 8);
    assert_eq!(fit(&p, 1024), p);
}

#[test]
fn resize_down_averages() {
    let p = Picture {
        name: String::new(),
        width: 2,
        height: 1,
        rgba: vec![0, 0, 0, 255, 100, 200, 50, 255],
    };
    let r = resize(&p, 1, 1);
    assert_eq!(r.rgba, vec![50, 100, 25, 255]);
}

#[test]
fn png_round_trips() {
    let p = picture(5, 3);
    let bytes = encode_png(&p).unwrap();
    let back = decode(&bytes, "p").unwrap();
    assert_eq!(back, p);
}

#[test]
fn decode_refuses_garbage() {
    assert!(decode(b"not a picture", "x").is_err());
}

#[test]
fn fast_png_decodes_to_the_same_pixels() {
    // Rows that differ, alpha that varies and a side that is not a power
    // of two: every row goes through the `Up` filter and back.
    let (width, height) = (37u32, 29u32);
    let rgba = (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            [(x * 7) as u8, (y * 9) as u8, (x * y % 256) as u8, (255 - (x + y) * 3 % 256) as u8]
        })
        .collect();
    let p = Picture { name: "fast".to_owned(), width, height, rgba };
    let bytes = encode_png(&p).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(decode(&bytes, "fast").unwrap(), p);
}
