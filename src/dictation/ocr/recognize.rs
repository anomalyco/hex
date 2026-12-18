//! PP-OCRv6 preprocessing, quad rectification and CTC decoding.

use image::{DynamicImage, Rgb, RgbImage};
use tract_onnx::prelude::Tensor;

use super::geometry::{Pt, dist};

pub(super) const DET_LIMIT_SIDE: u32 = 960;
pub(super) const REC_HEIGHT: u32 = 48;
const WIDTH_BUCKETS: [u32; 8] = [160, 256, 384, 512, 768, 1024, 1536, 2048];
const MAX_WIDTH: u32 = 2048;

struct DetNormalize {
    mean: [f32; 3],
    std: [f32; 3],
    scale: f32,
    bgr: bool,
}

const DET_NORMALIZE: DetNormalize = DetNormalize {
    mean: [0.485, 0.456, 0.406],
    std: [0.229, 0.224, 0.225],
    scale: 1.0 / 255.0,
    bgr: true,
};

pub(super) struct Preprocessed {
    pub data: Vec<f32>,
    pub resize_w: u32,
    pub resize_h: u32,
    pub ratio_w: f32,
    pub ratio_h: f32,
    pub orig_w: u32,
    pub orig_h: u32,
}

impl Preprocessed {
    pub(super) fn tensor(&self) -> Result<Tensor, String> {
        Tensor::from_shape(
            &[1, 3, self.resize_h as usize, self.resize_w as usize],
            &self.data,
        )
        .map_err(|error| format!("could not build detector tensor: {error}"))
    }
}

pub(super) fn preprocess(img: &RgbImage) -> Preprocessed {
    let orig_w = img.width();
    let orig_h = img.height();
    let (resize_w, resize_h) = resize_dims(orig_w, orig_h);
    let resized = DynamicImage::ImageRgb8(img.clone())
        .resize_exact(resize_w, resize_h, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let (rw, rh) = (resize_w as usize, resize_h as usize);
    let plane = rh * rw;
    let mut data = vec![0f32; 3 * plane];
    for y in 0..rh {
        for x in 0..rw {
            let px = resized.get_pixel(x as u32, y as u32).0;
            let idx = y * rw + x;
            let chans = if DET_NORMALIZE.bgr {
                [px[2], px[1], px[0]]
            } else {
                [px[0], px[1], px[2]]
            };
            for c in 0..3 {
                let v = chans[c] as f32 * DET_NORMALIZE.scale;
                data[c * plane + idx] = (v - DET_NORMALIZE.mean[c]) / DET_NORMALIZE.std[c];
            }
        }
    }
    Preprocessed {
        data,
        resize_w,
        resize_h,
        ratio_w: resize_w as f32 / orig_w.max(1) as f32,
        ratio_h: resize_h as f32 / orig_h.max(1) as f32,
        orig_w,
        orig_h,
    }
}

fn resize_dims(w: u32, h: u32) -> (u32, u32) {
    let (wf, hf) = (w as f32, h as f32);
    let limit = DET_LIMIT_SIDE as f32;
    let longest = wf.max(hf);
    let ratio = if longest > limit {
        limit / longest
    } else {
        1.0
    };
    let round32 = |v: f32| (((v / 32.0).round() as i32).max(1) * 32) as u32;
    (round32(wf * ratio), round32(hf * ratio))
}

fn bucket_width(w: u32) -> u32 {
    for &b in &WIDTH_BUCKETS {
        if w <= b {
            return b;
        }
    }
    MAX_WIDTH
}

pub(super) fn rectify_crop(src: &RgbImage, quad: &[Pt; 4]) -> RgbImage {
    let w = dist(quad[0], quad[1])
        .max(dist(quad[3], quad[2]))
        .round()
        .clamp(1.0, 4096.0) as u32;
    let h = dist(quad[0], quad[3])
        .max(dist(quad[1], quad[2]))
        .round()
        .clamp(1.0, 4096.0) as u32;
    let mut out = RgbImage::new(w, h);
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let top = lerp_pt(quad[0], quad[1], u);
            let bottom = lerp_pt(quad[3], quad[2], u);
            let p = lerp_pt(top, bottom, v);
            let px = sample_bilinear(src, p.0 - 0.5, p.1 - 0.5, sw, sh);
            out.put_pixel(x, y, px);
        }
    }
    if h as f32 >= w as f32 * 1.5 {
        image::imageops::rotate90(&out)
    } else {
        out
    }
}

fn lerp_pt(a: Pt, b: Pt, t: f32) -> Pt {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn sample_bilinear(src: &RgbImage, x: f32, y: f32, sw: f32, sh: f32) -> Rgb<u8> {
    let x = x.clamp(0.0, (sw - 1.0).max(0.0));
    let y = y.clamp(0.0, (sh - 1.0).max(0.0));
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(src.width().saturating_sub(1));
    let y1 = (y0 + 1).min(src.height().saturating_sub(1));
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p00 = src.get_pixel(x0, y0).0;
    let p10 = src.get_pixel(x1, y0).0;
    let p01 = src.get_pixel(x0, y1).0;
    let p11 = src.get_pixel(x1, y1).0;
    let mut out = [0u8; 3];
    for c in 0..3 {
        let top = p00[c] as f32 + (p10[c] as f32 - p00[c] as f32) * fx;
        let bottom = p01[c] as f32 + (p11[c] as f32 - p01[c] as f32) * fx;
        out[c] = (top + (bottom - top) * fy).round().clamp(0.0, 255.0) as u8;
    }
    Rgb(out)
}

pub(super) fn rec_preprocess(crop: &RgbImage) -> (Vec<f32>, u32) {
    let (w, h) = (crop.width().max(1), crop.height().max(1));
    let resized_w = ((REC_HEIGHT as f32) * (w as f32) / (h as f32)).ceil() as u32;
    let resized_w = resized_w.max(1);
    let pad_w = bucket_width(resized_w);
    let content_w = resized_w.min(pad_w);
    let scaled = DynamicImage::ImageRgb8(crop.clone())
        .resize_exact(content_w, REC_HEIGHT, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let (rh, rw) = (REC_HEIGHT as usize, pad_w as usize);
    let plane = rh * rw;
    let mut data = vec![0f32; 3 * plane];
    for y in 0..rh {
        for x in 0..content_w as usize {
            let px = scaled.get_pixel(x as u32, y as u32).0;
            let idx = y * rw + x;
            let bgr = [px[2], px[1], px[0]];
            for c in 0..3 {
                data[c * plane + idx] = (bgr[c] as f32 / 255.0 - 0.5) / 0.5;
            }
        }
    }
    (data, pad_w)
}

pub(super) fn rec_tensor(data: &[f32], pad_w: u32) -> Result<Tensor, String> {
    Tensor::from_shape(&[1, 3, REC_HEIGHT as usize, pad_w as usize], data)
        .map_err(|error| format!("could not build recognizer tensor: {error}"))
}

pub(super) struct Charset {
    chars: Vec<String>,
}

impl Charset {
    pub(super) fn small() -> Self {
        Self::from_dict(include_str!("charset.txt"))
    }

    pub(super) fn from_dict(dict: &str) -> Self {
        let mut chars = Vec::with_capacity(dict.lines().count() + 2);
        chars.push(String::new());
        for line in dict.split('\n') {
            chars.push(line.to_owned());
        }
        if chars.last().is_some_and(|last| last.is_empty()) {
            chars.pop();
        }
        chars.push(" ".to_owned());
        Self { chars }
    }

    pub(super) fn num_classes(&self) -> usize {
        self.chars.len()
    }

    pub(super) fn ctc_decode(&self, probs: &[f32], t: usize, c: usize) -> (String, f32) {
        let mut text = String::new();
        let mut sum_conf = 0.0f32;
        let mut n_conf = 0u32;
        let mut last_idx = 0usize;
        for step in 0..t {
            let row = &probs[step * c..step * c + c];
            let (mut best, mut best_p) = (0usize, f32::MIN);
            for (i, &p) in row.iter().enumerate() {
                if p > best_p {
                    best_p = p;
                    best = i;
                }
            }
            if best != 0 && best != last_idx {
                if let Some(ch) = self.chars.get(best) {
                    text.push_str(ch);
                }
                sum_conf += best_p;
                n_conf += 1;
            }
            last_idx = best;
        }
        let conf = if n_conf > 0 {
            sum_conf / n_conf as f32
        } else {
            0.0
        };
        (text, conf)
    }
}
