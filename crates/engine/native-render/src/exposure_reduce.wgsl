// The luminance measure's GPU half (docs/engine/native-render/lighting/
// adaptive-exposure.md): the view's part of the frame cut into a grid (the
// weight map's), each cell the mean luminance of its texels. The CPU takes
// the grid through `exposure::measure`. The game supplies `decode`, the
// colour a texel of its frame stands for before its tone curve (a game's
// frame is not linear), which this source is followed by
// (`exposure::reduce_source`). A texel's luminance is the
// `intensity_vector` (0.299, 0.587, 0.114).

struct Params {
    // The view's rect in texels: x, y, width, height.
    rect: vec4<u32>,
    // The grid's width and height.
    grid: vec4<u32>,
};

@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> cells: array<f32>;
@group(0) @binding(2) var<uniform> p: Params;

const INTENSITY: vec3<f32> = vec3<f32>(0.299, 0.587, 0.114);

var<workgroup> sums: array<f32, 64>;

// One workgroup a cell: its 64 threads stride over the cell's texels,
// then sum in halves.
@compute @workgroup_size(8, 8)
fn reduce(
    @builtin(workgroup_id) cell: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let x0 = p.rect.x + cell.x * p.rect.z / p.grid.x;
    let x1 = p.rect.x + (cell.x + 1u) * p.rect.z / p.grid.x;
    let y0 = p.rect.y + cell.y * p.rect.w / p.grid.y;
    let y1 = p.rect.y + (cell.y + 1u) * p.rect.w / p.grid.y;
    var s = 0.0;
    for (var y = y0 + lid.y; y < y1; y += 8u) {
        for (var x = x0 + lid.x; x < x1; x += 8u) {
            s += dot(decode(textureLoad(frame, vec2<i32>(i32(x), i32(y)), 0).rgb), INTENSITY);
        }
    }
    sums[li] = s;
    workgroupBarrier();
    for (var half = 32u; half > 0u; half = half / 2u) {
        if (li < half) {
            sums[li] += sums[li + half];
        }
        workgroupBarrier();
    }
    if (li == 0u) {
        let n = (x1 - x0) * (y1 - y0);
        cells[cell.y * p.grid.x + cell.x] = select(0.0, sums[0] / f32(n), n > 0u);
    }
}
