//! INT8 GRU inference, matching `training/quantize.py` `Int8GRU` and `train_v2.Tables.predict`.
//!
//! Weights are signed INT8 rows with an FP32 scale per row; every input vector is quantized with its
//! own symmetric scale (round half to even, clamp to ±127); products accumulate in i32; biases, gates
//! and recurrent state stay FP32. Float operations keep PyTorch's evaluation order.
use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use crate::kernels::{Dot, Kernel};
use crate::npy::{Array, npz_from_bytes, read_npz};
use crate::{Direction, Error, LENGTH};

const WIDTH: usize = 128;

struct Mat {
    rows: usize,
    cols: usize,
    w: Vec<i8>,
    scale: Vec<f32>,
    dot: Dot,
}

impl Mat {
    fn load(a: &HashMap<String, Array>, name: &str) -> Result<Mat, Error> {
        let arr = a.get(name).ok_or_else(|| format!("missing {name}"))?;
        let scale = a
            .get(&format!("{name}.scale"))
            .ok_or_else(|| format!("missing {name}.scale"))?
            .f32()?;
        let (rows, cols) = (arr.shape[0], arr.shape[1]);
        if scale.len() != rows {
            return Err(format!("{name}: scale length").into());
        }
        Ok(Mat {
            rows,
            cols,
            w: arr.i8()?,
            scale,
            dot: Kernel::detect().dot(),
        })
    }
}

fn vector(a: &HashMap<String, Array>, name: &str) -> Result<Vec<f32>, Error> {
    a.get(name).ok_or_else(|| format!("missing {name}"))?.f32()
}

/// 1.5 × 2²³: adding then subtracting it rounds |x| < 2²² to an integer, ties to even, in plain IEEE
/// arithmetic, which vectorizes (`round_ties_even` is a library call on baseline x86-64).
const ROUND: f32 = 12_582_912.0;

#[inline(always)]
fn round_even(x: f32) -> f32 {
    (x + ROUND) - ROUND
}

fn quantize(x: &[f32], q: &mut [i8]) -> f32 {
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    let scale = if peak == 0.0 { 1.0 } else { peak / 127.0 };
    for (q, v) in q.iter_mut().zip(x) {
        *q = round_even(v / scale).clamp(-127.0, 127.0) as i8;
    }
    scale
}

fn linear(m: &Mat, bias: &[f32], x: &[f32], y: &mut [f32]) {
    debug_assert_eq!(x.len(), m.cols);
    let mut q = [0i8; 3 * WIDTH];
    let q = &mut q[..m.cols];
    let s = quantize(x, q);
    for (r, y) in y[..m.rows].iter_mut().enumerate() {
        let row = &m.w[r * m.cols..(r + 1) * m.cols];
        let acc = (m.dot)(row, q);
        *y = acc as f32 * s * m.scale[r] + bias[r];
    }
}

// exp, tanh and sigmoid use only IEEE add, multiply, divide, min/max and integer bit operations, with
// no table lookups and no branches, so every target computes bit-identical results and loops over them
// vectorize. Rust never contracts float operations into FMA. Error is a few ulp, far below the INT8
// quantization noise.

/// Cody–Waite reduction with ln 2 split into an exact high part and a correction, then the Cephes
/// `expf` polynomial on |r| ≤ ln2/2, scaled by 2ⁿ through the exponent bits.
#[inline(always)]
#[allow(clippy::excessive_precision)] // Cephes constants as published; they round to the same f32s
pub fn exp(x: f32) -> f32 {
    const LOG2E: f32 = std::f32::consts::LOG2_E;
    const LN2_HI: f32 = 0.693_359_375;
    const LN2_LO: f32 = -2.121_944_4e-4;
    let x = x.clamp(-87.0, 88.0); // keeps 2ⁿ a normal number (n in −126..=127)
    let t = x * LOG2E + ROUND;
    let n = t - ROUND;
    let bits = t.to_bits() as i32 - ROUND.to_bits() as i32; // n as an integer
    let r = x - n * LN2_HI - n * LN2_LO;
    let z = r * r;
    let p = ((((1.987_569_1e-4 * r + 1.398_199_9e-3) * r + 8.333_452e-3) * r + 4.166_579_6e-2) * r
        + 1.666_666_5e-1)
        * r
        + 5.000_000_1e-1;
    let y = p * z + r + 1.0;
    y * f32::from_bits(((bits + 127) << 23) as u32)
}

/// Cephes `tanhf`: an odd polynomial for |x| < 0.625 (keeps relative accuracy near zero), otherwise
/// 1 − 2/(e^{2|x|} + 1) with x's sign. Both sides are computed and one selected, without branches.
#[inline(always)]
#[allow(clippy::excessive_precision)] // Cephes constants as published; they round to the same f32s
pub fn tanh(x: f32) -> f32 {
    let a = x.abs();
    let z = x * x;
    let small =
        ((((-5.704_988_7e-3 * z + 2.063_908_9e-2) * z - 5.373_971_6e-2) * z + 1.333_144_2e-1) * z
            - 3.333_328_2e-1)
            * z
            * x
            + x;
    let large = (1.0 - 2.0 / (exp(2.0 * a) + 1.0)).copysign(x);
    if a < 0.625 { small } else { large }
}

#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + exp(-x))
}

struct Gru {
    ih: Mat,
    hh: Mat,
    bih: Vec<f32>,
    bhh: Vec<f32>,
}

impl Gru {
    fn load(a: &HashMap<String, Array>, suffix: &str) -> Result<Gru, Error> {
        Ok(Gru {
            ih: Mat::load(a, &format!("encoder.weight_ih{suffix}"))?,
            hh: Mat::load(a, &format!("encoder.weight_hh{suffix}"))?,
            bih: vector(a, &format!("encoder.bias_ih{suffix}"))?,
            bhh: vector(a, &format!("encoder.bias_hh{suffix}"))?,
        })
    }

    fn project(&self, x: &[f32], g: &mut [f32]) {
        linear(&self.ih, &self.bih, x, g);
    }

    fn step(&self, g: &[f32], h: &mut [f32; WIDTH]) {
        let mut gh = [0f32; 3 * WIDTH];
        linear(&self.hh, &self.bhh, h, &mut gh);
        for k in 0..WIDTH {
            let r = sigmoid(g[k] + gh[k]);
            let z = sigmoid(g[WIDTH + k] + gh[WIDTH + k]);
            let n = tanh(g[2 * WIDTH + k] + r * gh[2 * WIDTH + k]);
            h[k] = n + z * (h[k] - n);
        }
    }

    /// Runs over `xs` (LENGTH × input) and writes hidden states into columns `col..col+WIDTH` of `out`.
    fn scan(&self, xs: &[f32], reverse: bool, out: &mut [f32], col: usize) {
        let input = self.ih.cols;
        let mut gi = vec![0f32; LENGTH * 3 * WIDTH];
        for t in 0..LENGTH {
            self.project(
                &xs[t * input..(t + 1) * input],
                &mut gi[t * 3 * WIDTH..(t + 1) * 3 * WIDTH],
            );
        }
        self.scan_projected(&gi, reverse, 0..LENGTH, [0f32; WIDTH], out, col);
    }

    /// Recurrence over `range` (ascending, or descending when `reverse`) from state `h`.
    fn scan_projected(
        &self,
        gi: &[f32],
        reverse: bool,
        range: std::ops::Range<usize>,
        mut h: [f32; WIDTH],
        out: &mut [f32],
        col: usize,
    ) {
        let steps: Box<dyn Iterator<Item = usize>> = if reverse {
            Box::new(range.rev())
        } else {
            Box::new(range)
        };
        for t in steps {
            self.step(&gi[t * 3 * WIDTH..(t + 1) * 3 * WIDTH], &mut h);
            out[t * 2 * WIDTH + col..t * 2 * WIDTH + col + WIDTH].copy_from_slice(&h);
        }
    }
}

/// Layer-0 input projections per token, forward then reverse (2 × 384 values). Results are
/// bit-identical to projecting inside the window because each projection depends only on the token.
pub struct TokenCache {
    rows: Vec<Option<Box<[f32]>>>,
}

struct Head {
    w: Mat,
    b: Vec<f32>,
}

/// Model output at one candidate position, as `collect()` records it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prediction {
    pub pred: u16,
    pub score: f32,
    pub gate: f32,
    pub supported: bool,
}

pub struct Model {
    pub config: Value,
    pub sha256: Option<String>,
    token: Vec<u16>,
    embedding: Mat,
    layers: [[Gru; 2]; 2],
    heads: [Head; 2],
    gates: [Head; 2],
    candidates: [Vec<[u16; 4]>; 2],
    /// Layer-0 reverse states over an all-padding window, indexed by position.
    padding: Vec<[f32; WIDTH]>,
    kernel: Kernel,
}

impl Model {
    pub fn load(path: &Path) -> Result<Model, Error> {
        Model::from_arrays(read_npz(path)?)
    }

    /// A model from `model-int8.npz` bytes.
    pub fn from_npz(bytes: &[u8]) -> Result<Model, Error> {
        Model::from_arrays(npz_from_bytes(bytes)?)
    }

    fn from_arrays(a: HashMap<String, Array>) -> Result<Model, Error> {
        let meta: Value =
            serde_json::from_slice(a.get("metadata").ok_or("missing metadata")?.bytes())?;
        if meta["format"] != "hanstat-gru-int8-v2" {
            return Err(format!("unsupported format {}", meta["format"]).into());
        }
        let config = meta["config"].clone();
        let mut token = vec![1u16; 65536];
        for (i, c) in config["vocab"]
            .as_array()
            .ok_or("vocab")?
            .iter()
            .enumerate()
        {
            token[c.as_u64().ok_or("vocab entry")? as usize] = i as u16;
        }
        let mut candidates = [vec![[0u16; 4]; 65536], vec![[0u16; 4]; 65536]];
        for d in Direction::ALL {
            for (key, forms) in config["candidates"][d.name()]
                .as_object()
                .ok_or("candidates")?
            {
                let key = key.chars().next().ok_or("empty key")? as usize;
                for (k, c) in forms.as_str().ok_or("forms")?.chars().enumerate() {
                    candidates[d as usize][key][k] = c as u16;
                }
            }
        }
        let head = |kind: &str, d: Direction| -> Result<Head, Error> {
            Ok(Head {
                w: Mat::load(&a, &format!("{kind}.{}.weight", d.name()))?,
                b: vector(&a, &format!("{kind}.{}.bias", d.name()))?,
            })
        };
        let mut model = Model {
            sha256: None,
            token,
            embedding: Mat::load(&a, "embedding.weight")?,
            layers: [
                [Gru::load(&a, "_l0")?, Gru::load(&a, "_l0_reverse")?],
                [Gru::load(&a, "_l1")?, Gru::load(&a, "_l1_reverse")?],
            ],
            heads: [
                head("heads", Direction::S2tw)?,
                head("heads", Direction::Tw2s)?,
            ],
            gates: [
                head("gates", Direction::S2tw)?,
                head("gates", Direction::Tw2s)?,
            ],
            candidates,
            config,
            padding: Vec::new(),
            kernel: Kernel::detect(),
        };
        let empty = [0u16; LENGTH];
        let emb = model.embed(&empty);
        let mut states = vec![0f32; LENGTH * 2 * WIDTH];
        model.layers[0][1].scan(&emb, true, &mut states, 0);
        model.padding = (0..LENGTH)
            .map(|t| {
                states[t * 2 * WIDTH..t * 2 * WIDTH + WIDTH]
                    .try_into()
                    .unwrap()
            })
            .collect();
        Ok(model)
    }

    pub fn kernel(&self) -> Kernel {
        self.kernel
    }

    /// Switches every matrix to kernel. Outputs do not change; only speed does.
    pub fn set_kernel(&mut self, kernel: Kernel) {
        let dot = kernel.dot();
        self.kernel = kernel;
        for layer in &mut self.layers {
            for g in layer.iter_mut() {
                g.ih.dot = dot;
                g.hh.dot = dot;
            }
        }
        for h in self.heads.iter_mut().chain(self.gates.iter_mut()) {
            h.w.dot = dot;
        }
    }

    fn embed(&self, src: &[u16; LENGTH]) -> Vec<f32> {
        let mut emb = vec![0f32; LENGTH * WIDTH];
        for (t, &c) in src.iter().enumerate() {
            emb[t * WIDTH..(t + 1) * WIDTH].copy_from_slice(&self.embedding_row(c));
        }
        emb
    }

    fn embedding_row(&self, c: u16) -> [f32; WIDTH] {
        let tok = self.token[c as usize] as usize;
        let s = self.embedding.scale[tok];
        let mut row = [0f32; WIDTH];
        for (e, &w) in row
            .iter_mut()
            .zip(&self.embedding.w[tok * WIDTH..(tok + 1) * WIDTH])
        {
            *e = w as f32 * s;
        }
        row
    }

    /// Projections for every distinct character in `codes` plus padding.
    pub fn token_cache(&self, codes: impl IntoIterator<Item = u16>) -> TokenCache {
        let mut rows: Vec<Option<Box<[f32]>>> = vec![None; self.embedding.rows];
        for c in std::iter::once(0).chain(codes) {
            let tok = self.token[c as usize] as usize;
            if rows[tok].is_none() {
                let e = self.embedding_row(c);
                let mut g = vec![0f32; 6 * WIDTH];
                self.layers[0][0].project(&e, &mut g[..3 * WIDTH]);
                self.layers[0][1].project(&e, &mut g[3 * WIDTH..]);
                rows[tok] = Some(g.into_boxed_slice());
            }
        }
        TokenCache { rows }
    }

    /// Same results as [`Model::forward`] at positions `..=last`, with less work: cached layer-0
    /// projections, precomputed reverse states over trailing padding, and layer 1's forward pass
    /// stopped at `last`. Positions after the text must be zero (padding).
    pub fn forward_fast(
        &self,
        src: &[u16; LENGTH],
        d: Direction,
        cache: &TokenCache,
        last: usize,
    ) -> (Vec<[f32; 4]>, Vec<[f32; 8]>) {
        let len = src.iter().rposition(|&c| c != 0).map_or(0, |p| p + 1);
        debug_assert!(src[len..].iter().all(|&c| c == 0));
        let emb = self.embed(src);
        let (mut gf, mut gb) = (
            vec![0f32; LENGTH * 3 * WIDTH],
            vec![0f32; LENGTH * 3 * WIDTH],
        );
        for (t, &c) in src.iter().enumerate() {
            let row = cache.rows[self.token[c as usize] as usize]
                .as_ref()
                .expect("token missing from cache");
            gf[t * 3 * WIDTH..(t + 1) * 3 * WIDTH].copy_from_slice(&row[..3 * WIDTH]);
            gb[t * 3 * WIDTH..(t + 1) * 3 * WIDTH].copy_from_slice(&row[3 * WIDTH..]);
        }
        let mut l0 = vec![0f32; LENGTH * 2 * WIDTH];
        self.layers[0][0].scan_projected(&gf, false, 0..LENGTH, [0f32; WIDTH], &mut l0, 0);
        for t in len..LENGTH {
            l0[t * 2 * WIDTH + WIDTH..(t + 1) * 2 * WIDTH].copy_from_slice(&self.padding[t]);
        }
        let start = if len < LENGTH {
            self.padding[len]
        } else {
            [0f32; WIDTH]
        };
        self.layers[0][1].scan_projected(&gb, true, 0..len, start, &mut l0, WIDTH);
        let mut l1 = vec![0f32; LENGTH * 2 * WIDTH];
        let (fwd, rev) = (&self.layers[1][0], &self.layers[1][1]);
        let (mut gf, mut gb) = (
            vec![0f32; LENGTH * 3 * WIDTH],
            vec![0f32; LENGTH * 3 * WIDTH],
        );
        for t in 0..LENGTH {
            let x = &l0[t * 2 * WIDTH..(t + 1) * 2 * WIDTH];
            if t <= last {
                fwd.project(x, &mut gf[t * 3 * WIDTH..(t + 1) * 3 * WIDTH]);
            }
            rev.project(x, &mut gb[t * 3 * WIDTH..(t + 1) * 3 * WIDTH]);
        }
        fwd.scan_projected(&gf, false, 0..last + 1, [0f32; WIDTH], &mut l1, 0);
        rev.scan_projected(&gb, true, 0..LENGTH, [0f32; WIDTH], &mut l1, WIDTH);
        self.heads_at(&l1, &emb, d, last)
    }

    fn heads_at(
        &self,
        states: &[f32],
        emb: &[f32],
        d: Direction,
        last: usize,
    ) -> (Vec<[f32; 4]>, Vec<[f32; 8]>) {
        let (head, gate) = (&self.heads[d as usize], &self.gates[d as usize]);
        let mut logits = vec![[0f32; 4]; LENGTH];
        let mut gates = vec![[0f32; 8]; LENGTH];
        let mut joined = [0f32; 3 * WIDTH];
        for t in 0..=last.min(LENGTH - 1) {
            let s = &states[t * 2 * WIDTH..(t + 1) * 2 * WIDTH];
            linear(&head.w, &head.b, s, &mut logits[t]);
            joined[..2 * WIDTH].copy_from_slice(s);
            joined[2 * WIDTH..].copy_from_slice(&emb[t * WIDTH..(t + 1) * WIDTH]);
            linear(&gate.w, &gate.b, &joined, &mut gates[t]);
        }
        (logits, gates)
    }

    /// Alternative forms for `c` in this direction, zero-padded; all zero when `c` is not a candidate.
    pub fn options(&self, d: Direction, c: u16) -> [u16; 4] {
        self.candidates[d as usize][c as usize]
    }

    pub fn is_candidate(&self, d: Direction, c: u16) -> bool {
        self.options(d, c)[0] != 0
    }

    /// Raw logits (4) and gate logits (8) for every position of one source window.
    pub fn forward(&self, src: &[u16; LENGTH], d: Direction) -> (Vec<[f32; 4]>, Vec<[f32; 8]>) {
        let emb = self.embed(src);
        let mut states = emb.clone();
        for layer in &self.layers {
            let mut next = vec![0f32; LENGTH * 2 * WIDTH];
            layer[0].scan(&states, false, &mut next, 0);
            layer[1].scan(&states, true, &mut next, WIDTH);
            states = next;
        }
        self.heads_at(&states, &emb, d, LENGTH - 1)
    }

    /// Candidate choice and OpenCC-error gate at one position, given OpenCC's proposal `base`.
    pub fn predict(
        &self,
        d: Direction,
        src: u16,
        base: u16,
        named: bool,
        logits: [f32; 4],
        gates: [f32; 8],
    ) -> Prediction {
        let opts = self.options(d, src);
        let mut l = logits;
        for k in 0..4 {
            if opts[k] == 0 {
                l[k] = -1e4;
            }
        }
        let max = l.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let e = l.map(|v| exp(v - max));
        let sum: f32 = e.iter().sum();
        let p = e.map(|v| v / sum);
        let mut label = 0;
        for k in 1..4 {
            if p[k] > p[label] {
                label = k;
            }
        }
        let matched = (0..4).find(|&k| opts[k] != 0 && opts[k] == base);
        let slot = matched.unwrap_or(0) + if named { 4 } else { 0 };
        Prediction {
            pred: opts[label],
            score: p[label],
            gate: sigmoid(gates[slot]),
            supported: matched.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_accuracy() {
        let (mut exp_rel, mut tanh_abs, mut tanh_rel, mut sig_abs) = (0f64, 0f64, 0f64, 0f64);
        for i in -2_000_000..=2_000_000 {
            let x = i as f32 * 4.35e-5; // −87 … 87
            let want = (x as f64).exp();
            exp_rel = exp_rel.max(((exp(x) as f64) - want).abs() / want);
            let s = x / 4.0; // −21.75 … 21.75
            tanh_abs = tanh_abs.max(((tanh(s) as f64) - (s as f64).tanh()).abs());
            if s != 0.0 && s.abs() < 1.0 {
                tanh_rel = tanh_rel
                    .max(((tanh(s) as f64) - (s as f64).tanh()).abs() / (s as f64).tanh().abs());
            }
            sig_abs = sig_abs.max(((sigmoid(s) as f64) - 1.0 / (1.0 + (-(s as f64)).exp())).abs());
        }
        eprintln!(
            "exp max rel {exp_rel:.2e}, tanh max abs {tanh_abs:.2e} rel(|x|<1) {tanh_rel:.2e}, sigmoid max abs {sig_abs:.2e}"
        );
        assert!(exp_rel < 4e-7 && tanh_abs < 3e-7 && tanh_rel < 4e-7 && sig_abs < 2e-7);
        assert_eq!(round_even(2.5), 2.0);
        assert_eq!(round_even(-2.5), -2.0);
        assert_eq!(round_even(3.5), 4.0);
        assert_eq!(round_even(-126.5), -126.0);
        for i in -130_000..=130_000 {
            let x = i as f32 * 0.001_f32;
            assert_eq!(round_even(x), x.round_ties_even(), "{x}");
        }
    }
}
