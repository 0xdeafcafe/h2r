//! What the guest's shader programs are, as translation inputs.
//!
//! The vertex program (microcode), the pixel combiner definition and the
//! constants a translated draw consumes ([`ShaderInputs`]), and the sampler
//! key. The rules that need the pixel translator (combiner words, the fog
//! unit's parameters, the alpha comparison) are `native-render`'s
//! `guest_shader`. No NV2A
//! register or push-buffer type crosses: a caller hands in the values.

use crate::state::TextureStageState;
#[cfg(feature = "gpu")]
use crate::translate::SamplerKey;

/// NV2A vertex program slots.
pub const PROGRAM_SLOTS: usize = 136;
/// Vertex shader constant registers (`c[-96..95]`, stored 0..191).
pub const CONSTANTS: usize = 192;

/// A draw's constant registers ([`ShaderInputs::constants`]), shared by
/// the draws that see the same registers.
pub type Constants = std::sync::Arc<[[f32; 4]; CONSTANTS]>;

/// Constant blocks of draws already run, for the next draws to fill: with
/// the render thread, a draw's 3 KiB block was allocated on the game
/// thread and freed on the render thread, and the allocator returned the
/// freed pages to the system (`madvise`) as fast.
static SPARE_CONSTANTS: std::sync::Mutex<Vec<Constants>> = std::sync::Mutex::new(Vec::new());

/// Most blocks kept spare (6 MiB).
const SPARE_CONSTANT_BLOCKS: usize = 2048;

/// A constant block no one else holds, to overwrite: a spare one, or a
/// new one. Spares still shared are let go (their holders free them).
pub fn spare_constants() -> Constants {
    if let Ok(mut s) = SPARE_CONSTANTS.lock() {
        while let Some(mut c) = s.pop() {
            if std::sync::Arc::get_mut(&mut c).is_some() {
                return c;
            }
        }
    }
    std::sync::Arc::new([[0.0; 4]; CONSTANTS])
}

/// Keeps the blocks of draws already run for [`spare_constants`], up to a
/// limit, taking the lock once. Blocks other draws or the device still
/// hold are only let go.
pub fn recycle_constants(blocks: &mut Vec<Constants>) {
    blocks.retain(|c| std::sync::Arc::strong_count(c) == 1);
    if !blocks.is_empty()
        && let Ok(mut s) = SPARE_CONSTANTS.lock()
    {
        let room = SPARE_CONSTANT_BLOCKS.saturating_sub(s.len());
        s.extend(blocks.drain(..).take(room));
    }
    blocks.clear();
}

/// How vertices are processed for a draw.
#[derive(Clone, Debug, PartialEq)]
pub enum VertexProcessing {
    /// Fixed-function transform selected by an FVF code (`SetVertexShader`
    /// with an even handle).
    FixedFunction {
        /// The FVF.
        fvf: u32,
    },
    /// A vertex program in program memory.
    Program {
        /// First slot (`SelectVertexShaderDirect`/`LoadVertexShader` address).
        start: u32,
        /// Microcode from `start` up to and including the final instruction
        /// (4 dwords per slot).
        microcode: Microcode,
    },
}

/// Vertex microcode, shared: the device hands every draw of an unchanged
/// program the same words, and the shader keys built from a draw hold them
/// too. A clone is a reference count; equality is pointer equality first
/// (then the words); the hash is the words' hash, made once. It
/// dereferences to the words, and prints and serializes as them (as the
/// `Vec<u32>` it replaces did), so persisted program ids are unchanged.
#[derive(Clone)]
pub struct Microcode {
    words: std::sync::Arc<[u32]>,
    hash: u64,
    ends_at_first_final: bool,
}

impl Microcode {
    /// Shares `words`, hashing them once.
    pub fn new(words: std::sync::Arc<[u32]>) -> Self {
        let hash = Self::hash_words(&words);
        let ends_at_first_final = !words.is_empty() && words.len().is_multiple_of(4)
            && words.chunks_exact(4).position(|i| i[3] & 1 != 0) == Some(words.len() / 4 - 1);
        Self { words, hash, ends_at_first_final }
    }

    /// The hash [`new`](Self::new) gives `words`: FNV-1a over the dwords
    /// (only in-process maps use it).
    pub fn hash_words(words: &[u32]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for w in words {
            hash = (hash ^ *w as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// The words' hash, as [`hash_words`](Self::hash_words) gives it.
    pub fn words_hash(&self) -> u64 {
        self.hash
    }

    /// Whether these words have exactly the extent selected by NV2A
    /// program lookup. Check once when interning a prepared BSP program.
    pub fn ends_at_first_final(&self) -> bool {
        self.ends_at_first_final
    }

    /// Whether `self` and `other` share their words (not only equal ones).
    pub fn same(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.words, &other.words)
    }
}

impl From<Vec<u32>> for Microcode {
    fn from(words: Vec<u32>) -> Self {
        Self::new(words.into())
    }
}

impl std::ops::Deref for Microcode {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        &self.words
    }
}

impl PartialEq for Microcode {
    fn eq(&self, other: &Self) -> bool {
        self.same(other) || (self.hash == other.hash && self.words == other.words)
    }
}

impl Eq for Microcode {}

impl std::hash::Hash for Microcode {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

impl std::fmt::Debug for Microcode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.words.iter()).finish()
    }
}

impl serde::Serialize for Microcode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.words.iter())
    }
}

impl<'de> serde::Deserialize<'de> for Microcode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<u32>::deserialize(d).map(Self::from)
    }
}

/// Everything a translated shader pair consumes for one draw.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderInputs {
    /// Vertex side.
    pub vertex: VertexProcessing,
    /// Vertex registers the layout supplies (bit n = `v`n).
    pub provided_inputs: u16,
    /// `SetVertexData*` defaults for registers the layout does not supply.
    pub vertex_defaults: [[f32; 4]; 16],
    /// Constant registers, hardware order (index = register + 96). Shared
    /// with the draws before while no register changes.
    pub constants: Constants,
    /// The 60-dword `D3DPIXELSHADERDEF`, or `None` for the fixed-function
    /// combiner D3D derives from the texture-stage states. Shared with the
    /// draw before when its words are the same.
    pub pixel_shader: Option<std::sync::Arc<[u32; 60]>>,
    /// Render-state slots 0..57 (`PS*`: combiner inputs/outputs/constants as
    /// the guest last wrote them; constants can change without a new PSDEF).
    /// Shared with the draw before when the words are the same.
    pub combiner_state: std::sync::Arc<[u32; 57]>,
    /// Device `+0x788` at the draw: whether the definition bound by
    /// `SetPixelShader` had a final combiner (`PSDEF[8] | PSDEF[9]`, latched
    /// at bind). The lazy commit reads this, not the definition, so it
    /// survives later zero pushes and reuse of the definition's buffer.
    pub final_combiner_latch: bool,
    /// Device flag 2 (`+0x8`) at the draw: the projection is affine. With a
    /// fog table, pre-transformed vertices then take their fog coordinate
    /// from z instead of w (`0x3f6f40`; `PassthroughFog`).
    pub affine_projection: bool,
}

/// The pixel options' `border` for a stage: the `BORDER` axes when the stage
/// reads signed channels, uses a non-preset colour, or the host cannot
/// clamp to border. The shader path approximates linear filtering at edges.
pub fn shader_border(s: &TextureStageState, sign: u8, clamp_to_border: bool) -> u8 {
    use crate::state::TextureAddress;
    if sign == 0 && clamp_to_border && matches!(s.border_color, 0 | 0xff00_0000 | 0xffff_ffff) {
        return 0;
    }
    [s.address_u, s.address_v, s.address_w]
        .iter()
        .enumerate()
        .fold(0, |m, (axis, &a)| m | u8::from(a == TextureAddress::Border) << axis)
}

#[cfg(feature = "gpu")]
/// Sampler paired with the border-axis mask from [`shader_border`].
pub fn sampler_key(
    stage: &TextureStageState,
    caps: crate::translate::Capabilities,
    shader_border: u8,
) -> SamplerKey {
    let mut key = SamplerKey::from_stage(stage, caps);
    if shader_border != 0 {
        // The shader supplies the border; the sampler clamps.
        for (axis, mode) in [&mut key.address_u, &mut key.address_v, &mut key.address_w]
            .into_iter()
            .enumerate()
        {
            if shader_border >> axis & 1 != 0 {
                *mode = wgpu::AddressMode::ClampToEdge;
            }
        }
        key.border = None;
    }
    key
}

/// Whether `rows` (a 4x4 matrix) is a perspective projection.
pub fn is_perspective(rows: &[[f32; 4]]) -> bool {
    let m = std::array::from_fn(|i| rows[i].map(f64::from));
    crate::guest_projection::camera::Persp::split(&m).is_some()
}

/// Widen the lens of a captured perspective matrix, leaving orthographic
/// matrices intact: a `factor` below 1 scales the horizontal row, one above
/// 1 scales the vertical row by its inverse (`canvas_fit::Lens`).
pub fn widen_projection_rows(rows: &mut [[f32; 4]], factor: f32) -> bool {
    if factor == 1.0
        || !factor.is_finite()
        || factor <= 0.0
        || rows.len() != 4
        || !is_perspective(rows)
    {
        return false;
    }
    let (x, y) = (canvas_fit::horizontal_term(factor), canvas_fit::vertical_term(factor));
    rows[0] = rows[0].map(|v| v * x);
    rows[1] = rows[1].map(|v| v * y);
    true
}

#[cfg(test)]
mod tests {
    use super::Microcode;
    use std::hash::{BuildHasher, Hash};

    /// A recycled constant block comes back for the next draw instead of
    /// a new allocation.
    #[test]
    fn constant_blocks_are_reused() {
        let mut block = super::spare_constants();
        std::sync::Arc::get_mut(&mut block).expect("unshared")[7] = [1.0, 2.0, 3.0, 4.0];
        let at = &*block as *const _;
        // A block still held elsewhere is not kept.
        let held = super::spare_constants();
        let mut shared = vec![held.clone()];
        super::recycle_constants(&mut shared);
        assert!(shared.is_empty());
        assert_eq!(std::sync::Arc::strong_count(&held), 1);
        let mut spent = vec![block];
        super::recycle_constants(&mut spent);
        assert!(spent.is_empty());
        // Other tests may take or give blocks meanwhile: look for ours.
        let mut taken = Vec::new();
        let found = (0..super::SPARE_CONSTANT_BLOCKS).any(|_| {
            let b = super::spare_constants();
            let hit = std::ptr::eq(&*b, at);
            taken.push(b);
            hit
        });
        super::recycle_constants(&mut taken);
        assert!(found);
    }

    #[cfg(feature = "gpu")]
    /// Shared microcode prints, serializes (so persisted program ids) and
    /// compares as the words it holds, shared or not.
    #[test]
    fn microcode_is_its_words() {
        let words = vec![0x1234_5678u32, 0, 7, 0xFFFF_FFFF];
        let a = Microcode::from(words.clone());
        let b = Microcode::from(words.clone());
        let c = Microcode::from(vec![1u32, 2, 3, 5]);
        assert!(!a.same(&b));
        assert!(a.same(&a.clone()));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(*a, words[..]);
        assert_eq!(format!("{a:?}"), format!("{words:?}"));
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&words).unwrap()
        );
        assert_eq!(
            crate::pipeline_store::program_id(&a),
            crate::pipeline_store::program_id(&words)
        );
        let back: Microcode = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back, a);
        let s = std::hash::RandomState::new();
        let h = |m: &Microcode| {
            let mut st = s.build_hasher();
            m.hash(&mut st);
            std::hash::Hasher::finish(&st)
        };
        assert_eq!(h(&a), h(&b));
        assert_eq!(h(&back), h(&a));
    }
}
