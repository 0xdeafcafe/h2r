//! Lightmap samples across a stationary object's footprint. Every ray
//! uses the existing collision, texture and bundle paths. Never move the
//! object's body to sample at another point.

use super::*;

#[derive(Default)]
struct Mean {
    count: u32,
    incident: [f32; 3],
    colours: [[u32; 4]; 2],
}

impl Mean {
    fn add(&mut self, direction: [f32; 3], colours: [u32; 2]) {
        self.count += 1;
        for (sum, component) in self.incident.iter_mut().zip(direction) {
            *sum += component;
        }
        for (sum, packed) in self.colours.iter_mut().zip(colours) {
            for (channel, value) in sum.iter_mut().zip(packed.to_le_bytes()) {
                *channel += u32::from(value);
            }
        }
    }

    fn finish(self) -> Option<([f32; 3], [u32; 2])> {
        if self.count == 0 {
            return None;
        }
        let length = self.incident.iter().map(|x| x * x).sum::<f32>().sqrt();
        let direction = if length > 1e-6 {
            self.incident.map(|x| x / length)
        } else {
            [0.0; 3]
        };
        let packed = self
            .colours
            .map(|sum| u32::from_le_bytes(sum.map(|c| ((c + self.count / 2) / self.count) as u8)));
        Some((direction, packed))
    }
}

pub(super) fn sample<M: Memory, J: Collide<M>>(
    r: &mut Run<'_, M, J>,
    entry: u32,
    centre: u32,
    args: [u32; 5],
    first: u32,
    radius: f32,
    offsets: &[[f32; 3]],
) -> Result<bool, GuestFault> {
    let out = args[3];
    let origin = r.vec3(centre)?.map(f32::from_bits);
    let mut mean = Mean::default();
    // The centre ray already ran. Both a resident texel and one from
    // the store are valid. A missed ray contributes no colour or weight.
    let mut result = first;
    let mut points = offsets.iter();
    loop {
        if matches!(result, 0 | 3) {
            mean.add(
                r.vec3(out)?.map(f32::from_bits),
                [r.u32(out.wrapping_add(12))?, r.u32(out.wrapping_add(16))?],
            );
        }
        let Some(offset) = points.next() else { break };
        let point = std::array::from_fn(|i| (origin[i] + offset[i] * radius).to_bits());
        result = r.directions_at(entry, centre, args, Some(point))?;
    }
    trace::with(|t| t.footprint_hits = Some(mean.count));
    let Some((direction, [base, light])) = mean.finish() else {
        return Ok(false);
    };
    r.set_vec3(out, direction.map(f32::to_bits))?;
    r.set_u32(out.wrapping_add(12), base)?;
    r.set_u32(out.wrapping_add(16), light)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footprint_averages_channels_separately_and_normalises_the_incident() {
        let mut mean = Mean::default();
        for colour in [0x000408, 0x212031, 0x191829, 0x192031, 0x191829] {
            mean.add([0.0, 0.0, -1.0], [0xff6b5244, colour]);
        }
        assert_eq!(
            mean.finish(),
            Some(([0.0, 0.0, -1.0], [0xff6b5244, 0x161726]))
        );
        assert!(Mean::default().finish().is_none());
    }
}
