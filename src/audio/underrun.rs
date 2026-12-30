//! Smooth local device starvation without adding samples to the source clocks.
const RAMP: usize = super::RATE * 3 / 1000;

#[derive(Default)]
pub(super) struct Underrun {
    pub(super) ended: bool,
    pub(super) events: u64,
    pub(super) missing: u64,
    gap: usize,
    rise: usize,
    from: [i16; 2],
    last: [i16; 2],
}

#[cfg(test)]
mod tests;

fn blend(from: [i16; 2], to: [i16; 2], frame: usize, length: usize) -> [i16; 2] {
    let t = frame as f32 / length as f32;
    let w = t * t * (3. - 2. * t);
    std::array::from_fn(|ch| {
        let start = f32::from(from[ch]);
        (start + (f32::from(to[ch]) - start) * w).round() as i16
    })
}

impl Underrun {
    pub(super) fn pending(&self) -> Option<[i16; 2]> {
        (self.gap != 0 || self.rise != 0).then_some(self.last)
    }

    pub(super) fn recover_from(&mut self, frame: [i16; 2]) {
        self.from = frame;
        self.rise = RAMP;
    }

    // Only the local hardware buffer can receive synthetic samples. The
    // real source count, analysis, stream copy and Bridge are already set.
    pub(super) fn output(
        &mut self,
        out: &mut [i16],
        n: usize,
        remaining: Option<usize>,
        muted: bool,
    ) {
        if remaining == Some(0) && n == 0 {
            self.gap = 0;
            self.rise = 0;
            self.last = [0; 2];
            return;
        }
        if muted {
            self.from = [0; 2];
            self.last = [0; 2];
        }
        let (source, padding) = out.as_chunks_mut::<2>().0.split_at_mut(n);
        if n > 0 {
            // Confirm a gap only between two actual blocks. Exclude final
            // padding, including a decoder that announced EOF a block late.
            if self.gap != 0 {
                self.events += 1;
                self.missing += std::mem::take(&mut self.gap) as u64;
                self.recover_from(self.last);
            }
            // A short gap can end mid-ramp. Blend from the last delivered
            // value to avoid adding a held sample to the new attack.
            if self.rise != 0 {
                // A short pause release or a known EOF must still finish
                // on the exact final source sample, even mid-recovery.
                let elapsed = RAMP - self.rise;
                let len = remaining.map_or(RAMP, |left| RAMP.min(elapsed + n + left));
                for sample in source.iter_mut().take(self.rise) {
                    self.rise -= 1;
                    *sample = blend(self.from, *sample, RAMP - self.rise, len);
                }
            }
            self.last = source[n - 1];
        }
        if remaining.is_none() && !padding.is_empty() {
            if self.gap == 0 {
                self.from = self.last;
            }
            let left = RAMP.saturating_sub(self.gap);
            for (i, sample) in padding.iter_mut().take(left).enumerate() {
                *sample = blend(self.from, [0; 2], self.gap + i + 1, RAMP);
            }
            self.gap += padding.len();
            self.last = padding[padding.len() - 1];
        }
    }
}
