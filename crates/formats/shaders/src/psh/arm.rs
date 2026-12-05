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

use super::{Combiners, Input, InputMap, OutMap, PixelShaderDef, Reg, TexMode};

/// The combiner output the arm sets to 1 where the bundle draws: stage
/// `combiner`'s RGB `A.B` (or `C.D` when `cd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ArmDot {
    pub combiner: u8,
    pub cd: bool,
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
    let mut found: Option<(BumpDot, InputMap)> = None;
    for (n, st) in c.stages.iter().enumerate() {
        let o = &st.rgb.output;
        let [a, b, cc, d] = st.rgb.inputs;
        for (cd, dot, x, y) in [(false, o.ab_dot, a, b), (true, o.cd_dot, cc, d)] {
            if !dot || x.alpha || y.alpha {
                continue;
            }
            let pick = |t: Input, v: Input| match (t.reg, vector.contains(&v.reg)) {
                (Reg::T(s), true) if s < lightmap => Some((s, t.map)),
                _ => None,
            };
            let Some((bump, map)) = pick(x, y).or_else(|| pick(y, x)) else { continue };
            if found.is_some() {
                return Err("two dots of a bump map with the lighting vector".into());
            }
            let dot = ArmDot { combiner: n as u8, cd };
            found = Some((BumpDot { bump, dot }, map));
        }
    }
    let Some((found, map)) = found else {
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
    flow(&c, lightmap, found.dot)?;
    Ok(found)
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
