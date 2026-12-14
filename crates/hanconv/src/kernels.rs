//! INT8 dot products with i32 accumulation. Integer addition is exact and order-independent (the worst
//! case, 384 × 128 × 127 ≈ 6.2M, fits in i32), so every kernel returns the same value as the scalar one
//! and model outputs are bit-identical whichever kernel a CPU gets.
//!
//! Caller contract: `b` (the quantized activations) lies in −127..=127; `a` (weights) may be −128.
//! Kernels are chosen at runtime from what the CPU reports; `HANCONV_KERNEL` forces one for testing.

pub type Dot = fn(&[i8], &[i8]) -> i32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Scalar,
    #[cfg(target_arch = "x86_64")]
    Avx2,
    #[cfg(any(
        target_arch = "aarch64",
        all(target_arch = "arm", target_feature = "neon")
    ))]
    Neon,
    #[cfg(target_arch = "aarch64")]
    NeonDot,
}

impl Kernel {
    pub fn name(self) -> &'static str {
        match self {
            Kernel::Scalar => "scalar",
            #[cfg(target_arch = "x86_64")]
            Kernel::Avx2 => "avx2",
            #[cfg(any(
                target_arch = "aarch64",
                all(target_arch = "arm", target_feature = "neon")
            ))]
            Kernel::Neon => "neon",
            #[cfg(target_arch = "aarch64")]
            Kernel::NeonDot => "neon-dotprod",
        }
    }

    /// Every kernel this CPU can run, slowest first.
    pub fn available() -> Vec<Kernel> {
        #[allow(unused_mut)]
        let mut out = vec![Kernel::Scalar];
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            out.push(Kernel::Avx2);
        }
        #[cfg(any(
            target_arch = "aarch64",
            all(target_arch = "arm", target_feature = "neon")
        ))]
        out.push(Kernel::Neon);
        #[cfg(target_arch = "aarch64")]
        if std::arch::is_aarch64_feature_detected!("dotprod") {
            out.push(Kernel::NeonDot);
        }
        out
    }

    /// The fastest available kernel, unless `HANCONV_KERNEL` names another available one.
    pub fn detect() -> Kernel {
        let all = Kernel::available();
        if let Ok(name) = std::env::var("HANCONV_KERNEL")
            && let Some(k) = all.iter().find(|k| k.name() == name)
        {
            return *k;
        }
        *all.last().unwrap()
    }

    pub fn dot(self) -> Dot {
        match self {
            Kernel::Scalar => dot_scalar,
            #[cfg(target_arch = "x86_64")]
            Kernel::Avx2 => |a, b| unsafe { x86::dot_avx2(a, b) },
            #[cfg(any(
                target_arch = "aarch64",
                all(target_arch = "arm", target_feature = "neon")
            ))]
            Kernel::Neon => |a, b| unsafe { neon::dot_neon(a, b) },
            #[cfg(target_arch = "aarch64")]
            Kernel::NeonDot => |a, b| unsafe { neon::dot_neon_dot(a, b) },
        }
    }
}

pub fn dot_scalar(a: &[i8], b: &[i8]) -> i32 {
    debug_assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(&x, &y)| x as i32 * y as i32).sum()
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use std::arch::x86_64::*;

    /// maddubs needs one unsigned operand: |a| (−128 becomes 128 unsigned) times b with a's sign.
    /// `sign_epi8(b, a)` cannot overflow because b ≠ −128. Pair sums stay ≤ 2 × 128 × 127 = 32,512, so
    /// maddubs never saturates.
    #[target_feature(enable = "avx2")]
    pub unsafe fn dot_avx2(a: &[i8], b: &[i8]) -> i32 {
        debug_assert_eq!(a.len(), b.len());
        let n = a.len();
        let ones = _mm256_set1_epi16(1);
        let mut acc = _mm256_setzero_si256();
        let mut i = 0;
        while i + 32 <= n {
            let va = unsafe { _mm256_loadu_si256(a.as_ptr().add(i) as *const __m256i) };
            let vb = unsafe { _mm256_loadu_si256(b.as_ptr().add(i) as *const __m256i) };
            let p = _mm256_maddubs_epi16(_mm256_abs_epi8(va), _mm256_sign_epi8(vb, va));
            acc = _mm256_add_epi32(acc, _mm256_madd_epi16(p, ones));
            i += 32;
        }
        let s = _mm_add_epi32(
            _mm256_castsi256_si128(acc),
            _mm256_extracti128_si256(acc, 1),
        );
        let s = _mm_add_epi32(s, _mm_shuffle_epi32(s, 0b01_00_11_10));
        let s = _mm_add_epi32(s, _mm_shuffle_epi32(s, 0b10_11_00_01));
        _mm_cvtsi128_si32(s) + super::dot_scalar(&a[i..], &b[i..])
    }
}

#[cfg(any(
    target_arch = "aarch64",
    all(target_arch = "arm", target_feature = "neon")
))]
mod neon {
    #[cfg(target_arch = "aarch64")]
    use std::arch::aarch64::*;
    #[cfg(target_arch = "arm")]
    use std::arch::arm::*;

    /// Widening multiply to i16 (|product| ≤ 16,384) and pairwise accumulate into i32.
    #[cfg_attr(target_arch = "aarch64", target_feature(enable = "neon"))]
    #[cfg_attr(target_arch = "arm", target_feature(enable = "neon"))]
    pub unsafe fn dot_neon(a: &[i8], b: &[i8]) -> i32 {
        debug_assert_eq!(a.len(), b.len());
        let n = a.len();
        let mut acc = vdupq_n_s32(0);
        let mut i = 0;
        while i + 16 <= n {
            let va = unsafe { vld1q_s8(a.as_ptr().add(i)) };
            let vb = unsafe { vld1q_s8(b.as_ptr().add(i)) };
            acc = vpadalq_s16(acc, vmull_s8(vget_low_s8(va), vget_low_s8(vb)));
            acc = vpadalq_s16(acc, vmull_s8(vget_high_s8(va), vget_high_s8(vb)));
            i += 16;
        }
        let lanes: [i32; 4] = unsafe { std::mem::transmute(acc) };
        lanes.iter().sum::<i32>() + super::dot_scalar(&a[i..], &b[i..])
    }

    /// SDOT: four 8-bit products summed into each i32 lane, exact.
    #[cfg(target_arch = "aarch64")]
    #[target_feature(enable = "neon,dotprod")]
    pub unsafe fn dot_neon_dot(a: &[i8], b: &[i8]) -> i32 {
        debug_assert_eq!(a.len(), b.len());
        let n = a.len();
        let mut acc = vdupq_n_s32(0);
        let mut i = 0;
        while i + 16 <= n {
            let va = unsafe { vld1q_s8(a.as_ptr().add(i)) };
            let vb = unsafe { vld1q_s8(b.as_ptr().add(i)) };
            acc = vdotq_s32(acc, va, vb);
            i += 16;
        }
        vaddvq_s32(acc) + super::dot_scalar(&a[i..], &b[i..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernels_agree_with_scalar() {
        let mut seed = 0x9E37_79B9u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for n in [0, 1, 15, 16, 31, 32, 128, 256, 384, 400] {
            for round in 0..200 {
                let a: Vec<i8> = (0..n)
                    .map(|_| if round == 0 { -128 } else { next() as i8 })
                    .collect();
                let b: Vec<i8> = (0..n)
                    .map(|_| {
                        if round == 0 {
                            -127
                        } else {
                            (next() as i8).max(-127)
                        }
                    })
                    .collect();
                let want = dot_scalar(&a, &b);
                for k in Kernel::available() {
                    assert_eq!(k.dot()(&a, &b), want, "{} n={n} round={round}", k.name());
                }
            }
        }
    }
}
