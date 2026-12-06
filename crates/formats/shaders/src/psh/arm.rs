//! Where a lit pass dots its bump map with the vertex lighting vector
//! (docs/rewrites/native-render/lighting/gpu-lightmaps.md, "What layer 3
//! draws"): the term the layer-3 arm replaces by `light(n)`.
//!
//! A retail world pass lights its bump as a factor on the lightmap colour:
//! one combiner dots the bump texel with the tangent-space lighting vector
//! (stream `30`, carried in an interpolant), and the result scales the
//! lightmap's product. The arm evaluates the bundle at the bump normal
//! instead, so that factor must be 1 where the bundle draws: the dot's
//! output is replaced ([`ArmDot`]) and the lightmap stage takes `light(n)`.
//!
//! [`bump_dot`] finds the dot and proves the replacement leaves the rest of
//! the program as it is. Its rules, each refusal named:
//!
//! | Rule | Why |
//! |---|---|
//! | exactly one RGB dot reads `t<b>` and a lighting vector register | the bump term to replace |
//! | `b` is a plain 2D fetch before the lightmap stage | the arm reads its texel as the normal |
//! | the bump input maps as its texture is stored: `expand_normal` unsigned, `signed_identity` signed | the arm decodes the texel the same way |
//! | the dot's sum is discarded and its blue is not copied to alpha | the dot reaches nothing but its register |
//! | the dot's value is read only as a factor of a product (`A*B`, `C*D`, `E*F`) with an identity mapping and no bias on the output | a factor of 1 then removes it exactly |
//! | that product chain meets the lightmap's (`t<lightmap>` through products) before the colour | the bump scales the lightmap, which `light(n)` stands for |

use super::{Combiners, Input, InputMap, OutMap, PixelShaderDef, Reg, Stage, TexMode};

/// The combiner output the arm replaces where the bundle draws: stage
/// `combiner`'s RGB `A.B` (or `C.D` when `cd`), set to 1 ([`bump_dot`]);
/// or, with `offset`, its alpha sum `k (n.L - z.L)`, set to 0
/// ([`bump_offset`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ArmDot {
    pub combiner: u8,
    pub cd: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offset: bool,
}

/// What [`bump_dot`] found: the bump stage and its dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BumpDot {
    pub bump: u8,
    pub dot: ArmDot,
}

/// How a register's RGB value relates to the bump term and the lightmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Term {
    /// Neither.
    Clean,
    /// The lightmap times factors without the bump.
    Lightmap,
    /// The bump term times factors without the lightmap.
    Bump,
    /// The lightmap times the bump term: what `light(n)` stands for.
    Met,
}

/// The product of two factors' terms.
fn product(a: Term, b: Term) -> Result<Term, String> {
    use Term::*;
    Ok(match (a, b) {
        (Bump, Met) | (Met, Bump) => return Err("the bump term scales the lit colour twice".into()),
        (Met, _) | (_, Met) => Met,
        (Bump, Lightmap) | (Lightmap, Bump) => Met,
        (Bump, _) | (_, Bump) => Bump,
        (Lightmap, _) | (_, Lightmap) => Lightmap,
        (Clean, Clean) => Clean,
    })
}

/// A value that is not a product of its inputs: the bump term may not be
/// in it, and a lit colour stays lit.
fn mixed(terms: &[Term], what: &str) -> Result<Term, String> {
    if terms.contains(&Term::Bump) {
        return Err(format!("the bump term is {what}"));
    }
    Ok(if terms.contains(&Term::Met) { Term::Met } else { Term::Clean })
}

fn biased(m: OutMap) -> bool {
    matches!(m, OutMap::Bias | OutMap::Shl1Bias | OutMap::Shl2Bias | OutMap::Shr1Bias)
}

struct Flow {
    rgb: [Term; 16],
}

impl Flow {
    fn slot(r: Reg) -> Option<usize> {
        Some(match r {
            Reg::V0 => 0,
            Reg::V1 => 1,
            Reg::T(n) if n < 4 => 2 + usize::from(n),
            Reg::R0 => 6,
            Reg::R1 => 7,
            _ => return None,
        })
    }
    fn get(&self, r: Reg) -> Term {
        Self::slot(r).map_or(Term::Clean, |s| self.rgb[s])
    }
    fn set(&mut self, r: Reg, t: Term) {
        if let Some(s) = Self::slot(r) {
            self.rgb[s] = t;
        }
    }
    /// An input's term: its register's RGB, or clean for a replicated
    /// alpha (no dot of the bump writes alpha).
    fn input(&self, i: &Input) -> Term {
        if i.alpha { Term::Clean } else { self.get(i.reg) }
    }
    /// An input read as a factor: the bump term only unmapped.
    fn factor(&self, i: &Input) -> Result<Term, String> {
        let t = self.input(i);
        if t == Term::Bump && !matches!(i.map, InputMap::UnsignedIdentity | InputMap::SignedIdentity) {
            return Err(format!("the bump term is read with {:?}", i.map));
        }
        Ok(t)
    }
}

/// The dot of `def`'s bump map with the lighting vector, for the layer-3
/// arm at stage `lightmap`. `vector` holds the registers that carry the
/// vertex lighting vector (an interpolant the vertex program writes from
/// it); `signed` has bit `n` where stage `n`'s RGB is stored signed.
/// `Err` names why the pass keeps the flat normal.
pub fn bump_dot(def: &PixelShaderDef, lightmap: u8, vector: &[Reg], signed: u8) -> Result<BumpDot, String> {
    let c: Combiners = def.decode();
    let found = find_dot(&c, lightmap, vector, signed)?;
    flow(&c, lightmap, found.dot.dot)?;
    Ok(found.dot)
}

/// What [`find_dot`] found: the dot, the register it writes and how it
/// reads the lighting vector.
struct FoundDot {
    dot: BumpDot,
    dest: Reg,
    vector: Input,
}

/// The one RGB dot of a bump map with a lighting vector register, by
/// [`bump_dot`]'s first four rules.
fn find_dot(c: &Combiners, lightmap: u8, vector: &[Reg], signed: u8) -> Result<FoundDot, String> {
    let mut found: Option<(BumpDot, InputMap, Input)> = None;
    for (n, st) in c.stages.iter().enumerate() {
        let o = &st.rgb.output;
        let [a, b, cc, d] = st.rgb.inputs;
        for (cd, dot, x, y) in [(false, o.ab_dot, a, b), (true, o.cd_dot, cc, d)] {
            if !dot || x.alpha || y.alpha {
                continue;
            }
            let pick = |t: Input, v: Input| match (t.reg, vector.contains(&v.reg)) {
                (Reg::T(s), true) if s < lightmap => Some((s, t.map, v)),
                _ => None,
            };
            let Some((bump, map, v)) = pick(x, y).or_else(|| pick(y, x)) else { continue };
            if found.is_some() {
                return Err("two dots of a bump map with the lighting vector".into());
            }
            let dot = ArmDot { combiner: n as u8, cd, offset: false };
            found = Some((BumpDot { bump, dot }, map, v));
        }
    }
    let Some((found, map, v)) = found else {
        return Err("no dot of a bump map with the lighting vector".into());
    };
    let b = usize::from(found.bump);
    if c.texture_modes[b] != TexMode::Project2d {
        return Err(format!("the bump stage {b} is not a plain 2D fetch"));
    }
    let want = if signed & (1 << b) != 0 { InputMap::SignedIdentity } else { InputMap::ExpandNormal };
    if map != want {
        return Err(format!("the bump stage {b} is read with {map:?}, its texels need {want:?}"));
    }
    let o = &c.stages[usize::from(found.dot.combiner)].rgb.output;
    let (dest, bta) = if found.dot.cd { (o.cd, o.cd_blue_to_alpha) } else { (o.ab, o.ab_blue_to_alpha) };
    if dest == Reg::Zero || Flow::slot(dest).is_none() {
        return Err("the dot is discarded".into());
    }
    if o.sum != Reg::Zero {
        return Err("the dot is summed".into());
    }
    if bta {
        return Err("the dot's blue is copied to alpha".into());
    }
    Ok(FoundDot { dot: found, dest, vector: v })
}

/// Whether `st` writes `reg`'s alpha: an alpha portion's output, or an RGB
/// portion's blue copied to alpha.
fn writes_alpha(st: &Stage, reg: Reg) -> bool {
    let (a, o) = (&st.alpha.output, &st.rgb.output);
    [a.ab, a.cd, a.sum].contains(&reg) || (o.ab_blue_to_alpha && o.ab == reg) || (o.cd_blue_to_alpha && o.cd == reg)
}

/// Whether `st` writes `reg`'s RGB.
fn writes_rgb(st: &Stage, reg: Reg) -> bool {
    let o = &st.rgb.output;
    [o.ab, o.cd, o.sum].contains(&reg)
}

/// The constant 1 (`zero` inverted).
fn one(i: &Input) -> bool {
    i.reg == Reg::Zero && i.map == InputMap::UnsignedInvert
}

/// Whether the alpha of `reg` before stage `n` is `L.b * 1` ([`bump_offset`]'s
/// `z`): the last stage before `n` to write it does so with that product
/// alone, `vector` read as the dot reads it.
fn flat_term(c: &Combiners, n: usize, reg: Reg, vector: Input) -> bool {
    let Some(j) = (0..n).rev().find(|&j| writes_alpha(&c.stages[j], reg)) else { return false };
    let st = &c.stages[j];
    let (a, o) = (&st.alpha.output, &st.rgb.output);
    if a.map != OutMap::Identity || a.sum == reg || (o.ab_blue_to_alpha && o.ab == reg) || (o.cd_blue_to_alpha && o.cd == reg) {
        return false;
    }
    let is_l = |x: &Input| x.reg == vector.reg && !x.alpha && x.map == vector.map;
    let [ia, ib, ic, id] = st.alpha.inputs;
    let product = |x: Input, y: Input| (is_l(&x) && one(&y)) || (is_l(&y) && one(&x));
    (a.ab != reg || product(ia, ib)) && (a.cd != reg || product(ic, id))
}

/// Stage `n`'s alpha sum `k * d.b - k * z.a` ([`bump_offset`]): its
/// register, where it is one.
fn offset_at(c: &Combiners, n: usize, dot: Reg, vector: Input) -> Option<Reg> {
    let st = &c.stages[n];
    let a = &st.alpha.output;
    if a.ab != Reg::Zero || a.cd != Reg::Zero || a.sum == Reg::Zero || Flow::slot(a.sum).is_none() {
        return None;
    }
    if a.mux || a.map != OutMap::Identity {
        return None;
    }
    let plain = |m: InputMap| matches!(m, InputMap::UnsignedIdentity | InputMap::SignedIdentity);
    // `k * d.b`: `k`, an alpha read as it is.
    let dot_product = |x: Input, y: Input| {
        let is_d = |i: &Input| i.reg == dot && !i.alpha && i.map == InputMap::SignedIdentity;
        let is_k = |i: &Input| i.alpha && plain(i.map) && i.reg != Reg::Zero;
        if is_d(&x) && is_k(&y) { Some(y.reg) } else if is_d(&y) && is_k(&x) { Some(x.reg) } else { None }
    };
    // `-k * z.a`: both signed, one negated.
    let flat_product = |x: Input, y: Input| {
        let signs = [x.map, y.map];
        let negated = signs.contains(&InputMap::SignedNegate) && signs.contains(&InputMap::SignedIdentity);
        if !negated || !x.alpha || !y.alpha {
            return Vec::new();
        }
        let mut ks = Vec::new();
        if flat_term(c, n, x.reg, vector) {
            ks.push(y.reg);
        }
        if flat_term(c, n, y.reg, vector) {
            ks.push(x.reg);
        }
        ks
    };
    let [ia, ib, ic, id] = st.alpha.inputs;
    let matched = |p: (Input, Input), q: (Input, Input)| dot_product(p.0, p.1).is_some_and(|k| flat_product(q.0, q.1).contains(&k));
    (matched((ia, ib), (ic, id)) || matched((ic, id), (ia, ib))).then_some(a.sum)
}

/// The retail tangent-space bump of the lit world passes (03a's
/// `lightmap_tex_detail`, `lightmap_env` and `old_lightmap_tangentspace`,
/// which `tex_bump`, `tex_bump_env_combined` and
/// `tex_bump_detail_blend_detail` draw), for the layer-3 arm at stage
/// `lightmap`. Such a pass does not scale the lightmap by the dot, which
/// [`bump_dot`] wants: it adds the bump's offset from the flat normal,
/// weighed per vertex,
///
/// ```text
/// d.rgb = n . L                    the RGB dot of t<b> with the lighting vector
/// z.a   = L.b * 1                  the flat normal's, z = (0, 0, 1)
/// x.a   = k * d.b - k * z.a        k (n.L - z.L), k an interpolant's alpha
/// r.rgb = t<lm> * 1 + t<lm> * x.a  the page times 1 + k (n.L - z.L)
/// ```
///
/// The arm sets `x.a` to 0 where the bundle draws ([`ArmDot::offset`]), so
/// `light(n)` stands for `page * (1 + k (n.L - z.L))`; the dot and `z`
/// stay for their other reads (the specular). `vector` and `signed` are
/// [`bump_dot`]'s. `Err` names why the pass keeps the flat normal. The
/// rules, each refusal named:
///
/// | Rule | Why |
/// |---|---|
/// | [`bump_dot`]'s dot, written to a register, neither summed nor its blue copied to alpha | the bump term |
/// | one later alpha sum of `k * d.b` (`d` signed) and `-k * z.a` (signed, one negated), its products discarded, no mux, scale or bias; `z.a` last written as the lighting vector's blue (read as the dot reads it) times 1 | the offset to remove |
/// | `d` is not written between the dot and the offset | it reads the dot |
/// | a later RGB sum of `t<lm> * 1` and `t<lm> * x.a` (`x` signed), its products discarded, no mux, scale or bias, the page unwritten before it | the page times `1 + x.a`, which `light(n)` stands for |
/// | until `x.a` is written again it is read nowhere else, and `r0.a` is not muxed on while it is `x` | removing it changes nothing else |
pub fn bump_offset(def: &PixelShaderDef, lightmap: u8, vector: &[Reg], signed: u8) -> Result<BumpDot, String> {
    let c: Combiners = def.decode();
    let found = find_dot(&c, lightmap, vector, signed)?;
    let k = usize::from(found.dot.dot.combiner);
    let mut offset: Option<(usize, Reg)> = None;
    for n in k + 1..c.stages.len() {
        let Some(x) = offset_at(&c, n, found.dest, found.vector) else { continue };
        if offset.is_some() {
            return Err("two offsets of the bump from the flat normal".into());
        }
        if (k + 1..n).any(|m| writes_rgb(&c.stages[m], found.dest)) {
            return Err("the dot is written again before its offset".into());
        }
        offset = Some((n, x));
    }
    let Some((n, x)) = offset else {
        return Err("no offset k (n.L - z.L) of the bump from the flat normal".into());
    };
    let lm = Reg::T(lightmap);
    let page = |i: &Input| i.reg == lm && !i.alpha && i.map == InputMap::UnsignedIdentity;
    let by_x = |i: &Input| i.reg == x && i.alpha && i.map == InputMap::SignedIdentity;
    let times = |p: &Input, q: &Input, f: &dyn Fn(&Input) -> bool| (page(p) && f(q)) || (page(q) && f(p));
    let reads_x = |inputs: &[Input]| inputs.iter().filter(|i| i.reg == x && i.alpha).count();
    let mut lit = false;
    let mut live = true;
    for m in n + 1..c.stages.len() {
        let st = &c.stages[m];
        let o = &st.rgb.output;
        let [ia, ib, ic, id] = st.rgb.inputs;
        let is_lit = live
            && !lit
            && o.ab == Reg::Zero
            && o.cd == Reg::Zero
            && o.sum != Reg::Zero
            && !o.mux
            && !o.ab_dot
            && !o.cd_dot
            && o.map == OutMap::Identity
            && ((times(&ia, &ib, &one) && times(&ic, &id, &by_x)) || (times(&ic, &id, &one) && times(&ia, &ib, &by_x)))
            && (0..m).all(|e| !writes_rgb(&c.stages[e], lm));
        if live {
            let reads = reads_x(&st.rgb.inputs) + reads_x(&st.alpha.inputs);
            let muxed = x == Reg::R0 && (o.mux || st.alpha.output.mux);
            if muxed || reads > usize::from(is_lit) {
                return Err("the offset is read elsewhere".into());
            }
        }
        lit |= is_lit;
        if writes_alpha(st, x) {
            live = false;
        }
    }
    if !lit {
        return Err("the offset does not scale the lightmap as 1 + offset".into());
    }
    if live && let Some(fc) = &c.final_combiner {
        if reads_x(&[fc.a, fc.b, fc.c, fc.d, fc.e, fc.f]) > 0 || (fc.g.reg == x && fc.g.alpha) {
            return Err("the offset is read elsewhere".into());
        }
    }
    Ok(BumpDot { bump: found.dot.bump, dot: ArmDot { combiner: n as u8, cd: false, offset: true } })
}

/// Follows the bump term from its dot to the colour ([`bump_dot`]'s last
/// two rules).
fn flow(c: &Combiners, lightmap: u8, at: ArmDot) -> Result<(), String> {
    let mut f = Flow { rgb: [Term::Clean; 16] };
    f.set(Reg::T(lightmap), Term::Lightmap);
    for (n, st) in c.stages.iter().enumerate() {
        let before = Flow { rgb: f.rgb };
        // The alpha portion reads blue where it names a register's RGB.
        for i in &st.alpha.inputs {
            if !i.alpha && before.get(i.reg) == Term::Bump {
                return Err("the bump term is read as blue".into());
            }
        }
        let o = &st.rgb.output;
        let [a, b, cc, d] = st.rgb.inputs;
        let part = |dot: bool, x: &Input, y: &Input, ours: bool| -> Result<Term, String> {
            if ours {
                return Ok(Term::Bump);
            }
            if dot {
                return mixed(&[before.input(x), before.input(y)], "dotted again");
            }
            product(before.factor(x)?, before.factor(y)?)
        };
        let ab = part(o.ab_dot, &a, &b, n == usize::from(at.combiner) && !at.cd)?;
        let cd = part(o.cd_dot, &cc, &d, n == usize::from(at.combiner) && at.cd)?;
        let sum = if o.sum == Reg::Zero { Term::Clean } else { mixed(&[ab, cd], if o.mux { "muxed" } else { "added" })? };
        let mapped = |t: Term| -> Result<Term, String> {
            if biased(o.map) {
                return mixed(&[t], "biased");
            }
            Ok(t)
        };
        let ours = n == usize::from(at.combiner);
        for (reg, t) in [(o.ab, ab), (o.cd, cd), (o.sum, sum)] {
            if reg == Reg::Zero {
                continue;
            }
            // The dot's own value is 1 under the arm, after its map.
            let t = if ours && t == Term::Bump { t } else { mapped(t)? };
            if t == Term::Bump && (o.ab_blue_to_alpha && reg == o.ab || o.cd_blue_to_alpha && reg == o.cd) {
                return Err("the bump term's blue is copied to alpha".into());
            }
            f.set(reg, t);
        }
    }
    let lit = match &c.final_combiner {
        None => {
            if f.get(Reg::V1) == Term::Bump {
                return Err("the bump term reaches the colour unscaled".into());
            }
            f.get(Reg::R0)
        }
        Some(fc) => {
            if !fc.g.alpha && f.get(fc.g.reg) == Term::Bump {
                return Err("the bump term is read as blue".into());
            }
            // Special registers: `v1 + r0` is a sum, `E * F` a product.
            let sum = || mixed(&[f.get(Reg::V1), f.get(Reg::R0)], "added");
            let ef = || -> Result<Term, String> {
                let e = if fc.e.reg == Reg::V1R0Sum { sum()? } else { f.factor(&fc.e)? };
                let ff = if fc.f.reg == Reg::V1R0Sum { sum()? } else { f.factor(&fc.f)? };
                product(e, ff)
            };
            let term = |i: &Input| -> Result<Term, String> {
                Ok(match i.reg {
                    Reg::V1R0Sum => sum()?,
                    Reg::EfProd => ef()?,
                    _ => f.factor(i)?,
                })
            };
            let (a, b, cc, d) = (term(&fc.a)?, term(&fc.b)?, term(&fc.c)?, term(&fc.d)?);
            // `(1 - A) * C`: A is a factor only when C reads zero.
            let c_zero = fc.c.reg == Reg::Zero && fc.c.map == InputMap::UnsignedIdentity;
            if a == Term::Bump && !c_zero {
                return Err("the bump term is the final combiner's blend".into());
            }
            for (t, what) in [(cc, "the final combiner's C"), (d, "added in the final combiner")] {
                if t == Term::Bump {
                    return Err(format!("the bump term is {what}"));
                }
            }
            let ab = product(a, b)?;
            if ab == Term::Bump {
                return Err("the bump term reaches the colour unscaled".into());
            }
            [ab, cc, d].into_iter().find(|t| *t == Term::Met).unwrap_or(Term::Clean)
        }
    };
    if lit != Term::Met {
        return Err("the bump term does not scale the lightmap in the colour".into());
    }
    Ok(())
}
