use super::*;

fn close(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
}

/// A 16 by 8 retail page drawn at 2x (32 by 16): chart A, retail texels
/// 2..6 by 1..3, doubled to 8 by 4 at (20, 10); chart B, 10..14 by 4..8,
/// at half size to 2 by 2 at (2, 2).
fn two() -> (Vec<ChartRemap>, [u32; 2], [u32; 2]) {
    let a = ChartRemap { page: 3, rect: [2, 1, 6, 3], at: [20, 10], scale: 2.0 };
    let b = ChartRemap { page: 3, rect: [10, 4, 14, 8], at: [2, 2], scale: 0.5 };
    (vec![a, b], [16, 8], [32, 16])
}

#[test]
fn a_remap_round_trips_and_lands_the_rectangle_on_its_place() {
    let (charts, retail, bundle) = two();
    for c in &charts {
        let [x0, y0, x1, y1] = c.rect;
        let [px0, py0, px1, py1] = c.placed();
        let corner = |x: u32, y: u32| [x as f32 / retail[0] as f32, y as f32 / retail[1] as f32];
        let lo = c.remap_uv(corner(x0, y0), retail, bundle);
        let hi = c.remap_uv(corner(x1, y1), retail, bundle);
        assert!(close(lo, [px0 as f32 / bundle[0] as f32, py0 as f32 / bundle[1] as f32]), "{c:?}: {lo:?}");
        assert!(close(hi, [px1 as f32 / bundle[0] as f32, py1 as f32 / bundle[1] as f32]), "{c:?}: {hi:?}");
        for uv in [[0.2, 0.3], [0.31, 0.17], [0.75, 0.9]] {
            let back = c.unmap_uv(c.remap_uv(uv, retail, bundle), retail, bundle);
            assert!(close(back, uv), "{uv:?} came back {back:?}");
        }
    }
    assert_eq!(charts[0].size(), [8, 4]);
    assert_eq!(charts[1].size(), [2, 2]);
}

#[test]
fn page_uv_takes_the_chart_and_keeps_coordinates_off_every_chart() {
    let (charts, retail, bundle) = two();
    let uv = [3.5 / 16.0, 2.0 / 8.0];
    assert!(close(page_uv(&charts, 3, uv, retail, bundle), charts[0].remap_uv(uv, retail, bundle)));
    // A texel one past chart B's edge still takes B (an interpolant's stray).
    let stray = [14.2 / 16.0, 5.0 / 8.0];
    assert!(close(page_uv(&charts, 3, stray, retail, bundle), charts[1].remap_uv(stray, retail, bundle)));
    // Far from both, and on another page: unchanged.
    let far = [0.5 / 16.0, 7.5 / 8.0];
    assert_eq!(page_uv(&charts, 3, far, retail, bundle), far);
    assert_eq!(page_uv(&charts, 4, uv, retail, bundle), uv);
}

#[test]
fn the_remap_texture_answers_as_each_chart_and_is_the_identity_without_charts() {
    let (charts, retail, bundle) = two();
    let t = remap_texels(&charts, retail, bundle);
    assert_eq!(t.words.len(), (t.width * t.height) as usize);
    assert_eq!(t.width, 16);
    for c in &charts {
        let [x0, y0, x1, y1] = c.rect;
        for y in y0..y1 {
            for x in x0..x1 {
                let uv = [(x as f32 + 0.3) / 16.0, (y as f32 + 0.6) / 8.0];
                assert!(close(t.remap(uv), c.remap_uv(uv, retail, bundle)), "texel ({x}, {y})");
            }
        }
    }
    // The ring: a texel beside chart A takes A; one far from both stays.
    let beside = [6.5 / 16.0, 1.5 / 8.0];
    assert!(close(t.remap(beside), charts[0].remap_uv(beside, retail, bundle)));
    let far = [0.5 / 16.0, 7.5 / 8.0];
    assert_eq!(t.remap(far), far);
    let id = remap_texels(&[], retail, bundle);
    assert_eq!((id.width, id.height), (4, 3));
    for uv in [[0.0, 0.0], [0.4, 0.9], [1.0, 1.0]] {
        assert_eq!(id.remap(uv), uv);
    }
}
