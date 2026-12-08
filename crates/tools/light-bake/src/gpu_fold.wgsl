// The transport's fold on the device (gpu_fold.rs, live-gi.md): one
// workgroup a point, one invocation a ray of its 256. Each ray's hit is
// mapped to its sender (a surfel by its cell, a sky bin by direction), a
// point's senders are counted in a fixed order, and its links are the top
// MAX_LINKS by count then sender, a dropped sender's count given to the
// kept sender of its kind nearest it in direction: what
// transport::Gathered::fold does on the CPU, which is the reference.
//
// Deterministic: a point's senders are sorted by (sender, ray) so every
// sum is taken in ray order, as the CPU's map takes it, and the one
// sequential step (the dropped senders, each seeing the kept directions
// the ones before it moved) is one invocation's loop.

struct Params {
    points: u32,
    first_sky: u32,
    cell: f32,
    mask: u32,
    keep_dirs: u32,
    use_sky_table: u32,
    tris_at: u32,
    mixed_at: u32,
    table_at: u32,
    pos_at: u32,
    sky_dirs_at: u32,
    sky_cells_at: u32,
    sky_at: u32,
    cap: u32,
    sky_bins: u32,
    pad: u32,
}

struct Ray {
    origin: vec3<f32>,
    limit: f32,
    dir: vec3<f32>,
    after: f32,
}

struct Hit {
    tri: u32,
    t: f32,
    uv: vec2<f32>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> rays: array<Ray>;
@group(0) @binding(2) var<storage, read> hits: array<Hit>;
// `cap * RAYS` slots (the grouped index of each point's ray), then each point's sky.
@group(0) @binding(3) var<storage, read> per: array<u32>;
// The static tables, in words: triangles, mixed corner normals, the surfel
// hash table, surfel positions, sky directions and the sky grid.
@group(0) @binding(4) var<storage, read> stat: array<u32>;
@group(0) @binding(5) var<storage, read_write> out: array<u32>;

const RAYS: u32 = 256u;
const K: u32 = 48u;
const META: u32 = 20u;
const NONE: u32 = 0xffffffffu;
const MISS: u32 = 0xffffffffu;
const FRONT: u32 = 0x80000000u;
const MIXED: u32 = 255u;
const SKY_DISTANCE: f32 = 1.0e4;
const SKY_GRID: u32 = 128u;
const SKY_SCAN: u32 = 255u;
const BACK_FLAG: u32 = 256u;
const LOST_FLAG: u32 = 512u;
const ROW_STRIDE: u32 = 6u;

var<workgroup> keys: array<u32, 256>;
var<workgroup> dx: array<f32, 256>;
var<workgroup> dy: array<f32, 256>;
var<workgroup> dz: array<f32, 256>;
// Ray: its distance bin, and the back and lost flags.
var<workgroup> info: array<u32, 256>;
var<workgroup> dist: array<f32, 256>;
// Sorted position: a sender's rays at its first, the sums of its rays' directions.
var<workgroup> gcount: array<u32, 256>;
var<workgroup> gsx: array<f32, 256>;
var<workgroup> gsy: array<f32, 256>;
var<workgroup> gsz: array<f32, 256>;
var<workgroup> rank_pos: array<u32, 256>;
var<workgroup> distinct: atomic<u32>;
// The kept senders by rank.
var<workgroup> kn: array<u32, 48>;
var<workgroup> ksx: array<f32, 48>;
var<workgroup> ksy: array<f32, 48>;
var<workgroup> ksz: array<f32, 48>;
var<workgroup> kwx: array<f32, 48>;
var<workgroup> kwy: array<f32, 48>;
var<workgroup> kwz: array<f32, 48>;
var<workgroup> kkey: array<u32, 48>;

fn sgn(x: f32) -> f32 {
    return select(-1.0, 1.0, x >= 0.0);
}

// transport::oct
fn oct(d: vec3<f32>) -> vec2<f32> {
    let l1 = abs(d.x) + abs(d.y) + abs(d.z);
    let x = d.x / l1;
    let y = d.y / l1;
    if (d.z >= 0.0) {
        return vec2<f32>(x, y);
    }
    return vec2<f32>((1.0 - abs(y)) * sgn(x), (1.0 - abs(x)) * sgn(y));
}

// transport::oct_bin_of
fn oct_bin(o: vec2<f32>) -> u32 {
    let u = min(u32(max((o.x + 1.0) * 2.0, 0.0)), 3u);
    let v = min(u32(max((o.y + 1.0) * 2.0, 0.0)), 3u);
    return v * 4u + u;
}

fn rnd(x: f32) -> i32 {
    return i32(sign(x) * floor(abs(x) + 0.5));
}

// transport::oct_encode, two snorm16 in a word.
fn pack_oct(d: vec3<f32>) -> u32 {
    let o = oct(d);
    let a = rnd(clamp(o.x, -1.0, 1.0) * 32767.0);
    let b = rnd(clamp(o.y, -1.0, 1.0) * 32767.0);
    return (bitcast<u32>(a) & 0xffffu) | (bitcast<u32>(b) << 16u);
}

// `unit(v).unwrap_or([0, 0, 1])`
fn way(v: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    if (l > 0.0 && l < 3.0e38) {
        return v * (1.0 / l);
    }
    return vec3<f32>(0.0, 0.0, 1.0);
}

fn sky_dir(i: u32) -> vec3<f32> {
    let b = params.sky_dirs_at + i * 4u;
    return vec3<f32>(bitcast<f32>(stat[b]), bitcast<f32>(stat[b + 1u]), bitcast<f32>(stat[b + 2u]));
}

// transport::SkyTable::nearest: the grid's bin where one holds it, else the
// scan (ties to the lower index).
fn sky_nearest(dir: vec3<f32>, o: vec2<f32>) -> u32 {
    if (params.use_sky_table == 1u) {
        let i = min(u32(max((o.x + 1.0) * 64.0, 0.0)), SKY_GRID - 1u);
        let j = min(u32(max((o.y + 1.0) * 64.0, 0.0)), SKY_GRID - 1u);
        let idx = j * SKY_GRID + i;
        let w = stat[params.sky_cells_at + (idx >> 2u)];
        let b = (w >> ((idx & 3u) * 8u)) & 255u;
        if (b != SKY_SCAN) {
            return b;
        }
    }
    var best = 0u;
    var bd = dot(dir, sky_dir(0u));
    for (var i = 1u; i < params.sky_bins; i++) {
        let d = dot(dir, sky_dir(i));
        if (d > bd) {
            best = i;
            bd = d;
        }
    }
    return best;
}

fn fmix(h: u32, w: u32) -> u32 {
    var x = (h ^ w) * 0x9E3779B1u;
    x = x ^ (x >> 15u);
    x = x * 0x85EBCA77u;
    return x ^ (x >> 13u);
}

// gpu_fold::hash
fn cell_hash(cluster: u32, facing: u32, x: i32, y: i32, z: i32) -> u32 {
    var h = fmix(0x01234567u, cluster);
    h = fmix(h, facing);
    h = fmix(h, bitcast<u32>(x));
    h = fmix(h, bitcast<u32>(y));
    return fmix(h, bitcast<u32>(z));
}

fn find(cluster: u32, facing: u32, x: i32, y: i32, z: i32) -> u32 {
    var i = cell_hash(cluster, facing, x, y, z) & params.mask;
    for (var n = 0u; n <= params.mask; n++) {
        let b = params.table_at + i * ROW_STRIDE;
        let v = stat[b + 5u];
        if (v == NONE) {
            return NONE;
        }
        if (stat[b] == cluster && stat[b + 1u] == facing && stat[b + 2u] == bitcast<u32>(x)
            && stat[b + 3u] == bitcast<u32>(y) && stat[b + 4u] == bitcast<u32>(z)) {
            return v;
        }
        i = (i + 1u) & params.mask;
    }
    return NONE;
}

// transport::nearest_surfel
fn nearest_surfel(cluster: u32, facing: u32, at: vec3<f32>) -> u32 {
    let c = vec3<i32>(floor(at / params.cell));
    let exact = find(cluster, facing, c.x, c.y, c.z);
    if (exact != NONE) {
        return exact;
    }
    var best = NONE;
    var bd = 0.0;
    for (var ax = -1; ax <= 1; ax++) {
        for (var ay = -1; ay <= 1; ay++) {
            for (var az = -1; az <= 1; az++) {
                let v = find(cluster, facing, c.x + ax, c.y + ay, c.z + az);
                if (v != NONE) {
                    let b = params.pos_at + v * 4u;
                    let sp = vec3<f32>(bitcast<f32>(stat[b]), bitcast<f32>(stat[b + 1u]), bitcast<f32>(stat[b + 2u]));
                    let d = length(sp - at);
                    if (best == NONE || d < bd || (d == bd && v < best)) {
                        best = v;
                        bd = d;
                    }
                }
            }
        }
    }
    return best;
}

// transport::facing_of: the major axis and sign, ties to the later axis.
fn facing_of(n: vec3<f32>) -> u32 {
    let a = abs(n);
    var k = 0u;
    var best = a.x;
    var v = n.x;
    if (a.y >= best) {
        k = 1u;
        best = a.y;
        v = n.y;
    }
    if (a.z >= best) {
        k = 2u;
        v = n.z;
    }
    return k * 2u + select(0u, 1u, v < 0.0);
}

fn corner(base: u32) -> vec3<f32> {
    return vec3<f32>(bitcast<f32>(stat[base]), bitcast<f32>(stat[base + 1u]), bitcast<f32>(stat[base + 2u]));
}

// Tracer::hit_facing's interpolation, for a triangle whose corners face apart.
fn mixed_facing(index: u32, uv: vec2<f32>) -> u32 {
    let b = params.mixed_at + index * 12u;
    let w0 = 1.0 - uv.x - uv.y;
    let n = corner(b) * w0 + corner(b + 4u) * uv.x + corner(b + 8u) * uv.y;
    return facing_of(n);
}

@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let p = wg.x;
    let cap = params.cap;
    let meta_at = p * META;
    let links_at = cap * META + p * K;
    let dirs_at = cap * (META + K) + p * K;

    // 1. Each ray's sender, distance bin and flags.
    let slot = per[p * RAYS + lid];
    let ray = rays[slot];
    let rec = hits[slot];
    let dir = ray.dir;
    let o = oct(dir);
    var key = NONE;
    var flags = 0u;
    var t = 0.0;
    if (rec.tri == MISS) {
        t = SKY_DISTANCE;
        let sky = per[params.sky_at + p];
        if (sky == NONE) {
            flags = LOST_FLAG;
        } else {
            let b = sky_nearest(dir, o);
            key = ((params.first_sky + sky * params.sky_bins + b) << 8u) | lid;
        }
    } else {
        t = rec.t;
        let tri = rec.tri & ~FRONT;
        let front = (rec.tri & FRONT) != 0u;
        let base = params.tris_at + tri * 3u;
        let cluster = stat[base];
        let f = stat[base + 1u];
        if (!front && ((f >> 8u) & 1u) == 0u) {
            flags = BACK_FLAG;
        } else {
            let at = ray.origin + dir * t;
            var facing = f & 255u;
            if (facing == MIXED) {
                facing = mixed_facing(stat[base + 2u], rec.uv);
            }
            let s = nearest_surfel(cluster, facing, at);
            if (s == NONE) {
                flags = LOST_FLAG;
            } else {
                key = (s << 8u) | lid;
            }
        }
    }
    keys[lid] = key;
    dx[lid] = dir.x;
    dy[lid] = dir.y;
    dz[lid] = dir.z;
    info[lid] = oct_bin(o) | flags;
    dist[lid] = t;
    if (lid == 0u) {
        atomicStore(&distinct, 0u);
    }
    workgroupBarrier();

    // 2. The mean distance of each bin and the back and lost counts, rays in order.
    if (lid < 16u) {
        var sum = 0.0;
        var n = 0u;
        for (var j = 0u; j < RAYS; j++) {
            if ((info[j] & 255u) == lid) {
                sum += dist[j];
                n += 1u;
            }
        }
        out[meta_at + 4u + lid] = bitcast<u32>(select(0.0, sum / f32(n), n > 0u));
    }
    if (lid == 16u) {
        var back = 0u;
        var lost = 0u;
        for (var j = 0u; j < RAYS; j++) {
            back += (info[j] >> 8u) & 1u;
            lost += (info[j] >> 9u) & 1u;
        }
        out[meta_at] = back;
        out[meta_at + 1u] = lost;
    }

    // 3. Sort the keys: a sender's rays end up together, in ray order.
    for (var k = 2u; k <= RAYS; k = k << 1u) {
        for (var j = k >> 1u; j > 0u; j = j >> 1u) {
            let l = lid ^ j;
            if (l > lid) {
                let a = keys[lid];
                let b = keys[l];
                let up = (lid & k) == 0u;
                if ((up && a > b) || (!up && a < b)) {
                    keys[lid] = b;
                    keys[l] = a;
                }
            }
            workgroupBarrier();
        }
    }

    // 4. Each sender's count and direction sum, at its first sorted position.
    let mine = keys[lid];
    let sender = mine >> 8u;
    let valid = mine != NONE;
    let start = valid && (lid == 0u || (keys[lid - 1u] >> 8u) != sender);
    var count = 0u;
    var sx = 0.0;
    var sy = 0.0;
    var sz = 0.0;
    if (start) {
        for (var m = lid; m < RAYS; m++) {
            let km = keys[m];
            if (km == NONE || (km >> 8u) != sender) {
                break;
            }
            let r = km & 255u;
            sx += dx[r];
            sy += dy[r];
            sz += dz[r];
            count += 1u;
        }
        atomicAdd(&distinct, 1u);
    }
    gcount[lid] = count;
    gsx[lid] = sx;
    gsy[lid] = sy;
    gsz[lid] = sz;
    workgroupBarrier();

    // 5. Rank the senders by count, then sender.
    if (start) {
        var rank = 0u;
        for (var m = 0u; m < RAYS; m++) {
            let c = gcount[m];
            if (c > 0u && (c > count || (c == count && (keys[m] >> 8u) < sender))) {
                rank += 1u;
            }
        }
        rank_pos[rank] = lid;
    }
    workgroupBarrier();
    let d = atomicLoad(&distinct);
    if (lid < K && lid < d) {
        let pos = rank_pos[lid];
        kn[lid] = gcount[pos];
        ksx[lid] = gsx[pos];
        ksy[lid] = gsy[pos];
        ksz[lid] = gsz[pos];
        let w = way(vec3<f32>(gsx[pos], gsy[pos], gsz[pos]));
        kwx[lid] = w.x;
        kwy[lid] = w.y;
        kwz[lid] = w.z;
        kkey[lid] = keys[pos] >> 8u;
    }
    workgroupBarrier();

    // 6. Each dropped sender's count and direction go to the kept sender of
    // its kind nearest it in direction, after the dropped before it.
    if (lid == 0u && d > K) {
        for (var r = K; r < d; r++) {
            let pos = rank_pos[r];
            let s = keys[pos] >> 8u;
            let n = gcount[pos];
            let sum = vec3<f32>(gsx[pos], gsy[pos], gsz[pos]);
            let to = way(sum);
            let sky_kind = s >= params.first_sky;
            var best = NONE;
            var bd = 0.0;
            for (var j = 0u; j < K; j++) {
                if ((kkey[j] >= params.first_sky) == sky_kind) {
                    let dd = dot(vec3<f32>(kwx[j], kwy[j], kwz[j]), to);
                    if (best == NONE || dd > bd) {
                        best = j;
                        bd = dd;
                    }
                }
            }
            if (best == NONE) {
                for (var j = 0u; j < K; j++) {
                    let dd = dot(vec3<f32>(kwx[j], kwy[j], kwz[j]), to);
                    if (best == NONE || dd > bd) {
                        best = j;
                        bd = dd;
                    }
                }
            }
            kn[best] += n;
            ksx[best] += sum.x;
            ksy[best] += sum.y;
            ksz[best] += sum.z;
            let w = way(vec3<f32>(ksx[best], ksy[best], ksz[best]));
            kwx[best] = w.x;
            kwy[best] = w.y;
            kwz[best] = w.z;
        }
    }
    workgroupBarrier();

    // 7. The links, in rank order.
    if (lid < K && lid < d) {
        let units = min(kn[lid], RAYS);
        out[links_at + lid] = kkey[lid] | ((units - 1u) << 20u);
        if (params.keep_dirs == 1u) {
            out[dirs_at + lid] = pack_oct(way(vec3<f32>(ksx[lid], ksy[lid], ksz[lid])));
        }
    }
    if (lid == 0u) {
        out[meta_at + 2u] = min(d, K);
        out[meta_at + 3u] = 0u;
    }
}
