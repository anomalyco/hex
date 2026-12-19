//! Pixel-effect regions, CPU compositing helpers and the preview's cached
//! raster. The export uses the same helpers so the file matches the canvas.

use std::cell::RefCell;
use std::sync::Arc;

use super::super::effects::{self, Region};
use super::super::image_layer::composite_image;
use super::super::marks::{Ink, Mark, Rect, Tool};
use super::super::style::{Redaction, Style};
use super::super::{Editor, Shot};

/// A mark's bounds and style in each effect pass.
#[derive(Clone, Default)]
pub(crate) struct Regions {
    pub(crate) lights: Vec<Region>,
    pub(crate) highlights: Vec<Region>,
    pub(crate) redactions: Vec<Region>,
}

impl Regions {
    fn add(&mut self, mark: &Mark, scale: f32) {
        let Mark::Ink(ink) = mark else {
            return;
        };
        let region = Region {
            bounds: ink.bounds(scale),
            style: ink.style,
            scale,
        };
        match ink.tool {
            Tool::Spotlight => self.lights.push(region),
            Tool::Highlight => self.highlights.push(region),
            Tool::Redact => self.redactions.push(region),
            _ => {}
        }
    }
}

/// The pixel-effect regions of `marks` (and a live draft), in draw order.
pub(crate) fn regions_for(marks: &[Mark], draft: Option<&Mark>, scale: f32) -> Regions {
    let mut regions = Regions::default();
    for mark in marks {
        regions.add(mark, scale);
    }
    if let Some(draft) = draft {
        regions.add(draft, scale);
    }
    regions
}

/// Whether a mark is drawn as vector ink on the GPU.
pub(crate) fn is_gpu_ink(ink: &Ink) -> bool {
    matches!(
        ink.tool,
        Tool::Pen | Tool::Line | Tool::Arrow | Tool::Box | Tool::Text
    )
}

/// The screenshot pixels inside `rect`, with every image layer composited
/// in z-order. Used by both the preview's cached raster and the export.
pub(crate) fn compose_base(
    rgba: &[u8],
    size: [u32; 2],
    rect: [u32; 4],
    marks: &[Mark],
) -> anyhow::Result<Vec<u8>> {
    let [x, y, w, h] = rect;
    let expected = (size[0] as usize)
        .checked_mul(size[1] as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| anyhow::anyhow!("screenshot dimensions overflow"))?;
    anyhow::ensure!(
        rgba.len() >= expected,
        "the screenshot pixels are missing for export"
    );
    anyhow::ensure!(
        x.checked_add(w).is_some_and(|right| right <= size[0])
            && y.checked_add(h).is_some_and(|bottom| bottom <= size[1]),
        "the export rectangle lies outside the screenshot"
    );
    let mut pixels = super::super::marks::crop(rgba, size[0], rect);
    let origin = [x as f32, y as f32];
    let dst_size = [w, h];
    for mark in marks {
        if let Mark::Image(img) = mark {
            composite_image(&mut pixels, dst_size, origin, img);
        }
    }
    Ok(pixels)
}

/// Apply spotlight dimming and highlighter tints to a copy of `raw`.
pub(crate) fn apply_underlay(
    raw: &[u8],
    rect: [u32; 4],
    lights: &[Region],
    highlights: &[Region],
    dim: u8,
) -> Vec<u8> {
    let mut pixels = raw.to_vec();
    effects::underlay(&mut pixels, rect, lights, highlights, dim);
    pixels
}

/// Apply every redaction to a copy of `raw`.
///
/// Hard redactions (Black and Secure) are premasked before any sampling
/// redaction runs, so pixelation or blur can never sample content hidden
/// under them. The final pass guarantees every redacted pixel is opaque; a
/// masked pixel that was left transparent becomes opaque black.
pub(crate) fn apply_redactions(raw: &[u8], rect: [u32; 4], regions: &[Region]) -> Vec<u8> {
    let mut pixels = raw.to_vec();
    redact_buffer(&mut pixels, rect, regions);
    pixels
}

pub(super) fn redact_buffer(rgba: &mut [u8], rect: [u32; 4], regions: &[Region]) {
    if regions.is_empty() {
        return;
    }
    premask_hard(rgba, rect, regions);
    effects::redact(rgba, rect, regions);
    for region in regions {
        let Some(target) = region_target(region.bounds, rect) else {
            continue;
        };
        let width = rect[2] as usize;
        let [rx, ry, ..] = rect;
        for py in target[1]..target[1] + target[3] {
            let row = (py - ry) as usize * width;
            for px in target[0]..target[0] + target[2] {
                let at = (row + (px - rx) as usize) * 4;
                if let Some(pixel) = rgba.get_mut(at..at + 4)
                    && pixel[3] != 255
                {
                    pixel.copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
    }
}

fn premask_hard(rgba: &mut [u8], rect: [u32; 4], regions: &[Region]) {
    let soft = regions.iter().any(|region| {
        matches!(
            region.style.redaction,
            Redaction::Pixelate | Redaction::Smooth
        )
    });
    if !soft {
        return;
    }
    for region in regions {
        if matches!(region.style.redaction, Redaction::Black | Redaction::Secure)
            && let Some(target) = region_target(region.bounds, rect)
        {
            fill_target(rgba, rect, target, [0, 0, 0, 255]);
        }
    }
}

/// Fill every redaction's target pixels with opaque black before pixels leave
/// for the GPU, so the GPU never samples source content meant to stay hidden.
pub(crate) fn premask_all(rgba: &mut [u8], rect: [u32; 4], regions: &[Region]) {
    for region in regions {
        if let Some(target) = region_target(region.bounds, rect) {
            fill_target(rgba, rect, target, [0, 0, 0, 255]);
        }
    }
}

fn fill_target(rgba: &mut [u8], rect: [u32; 4], target: [u32; 4], color: [u8; 4]) {
    let width = rect[2] as usize;
    let [rx, ry, ..] = rect;
    for py in target[1]..target[1] + target[3] {
        let start = ((py - ry) as usize * width + (target[0] - rx) as usize) * 4;
        let end = start + target[2] as usize * 4;
        if let Some(slice) = rgba.get_mut(start..end) {
            for pixel in slice.as_chunks_mut::<4>().0 {
                *pixel = color;
            }
        }
    }
}

/// Overwrite every redaction target in `output` with the matching pixels
/// from the CPU redacted buffer `redacted` (same `rect`). This is the export's
/// final fail-closed pass after the GPU draws ink.
pub(crate) fn blit_redactions(
    output: &mut [u8],
    redacted: &[u8],
    rect: [u32; 4],
    regions: &[Region],
) {
    let width = rect[2] as usize;
    let [rx, ry, ..] = rect;
    for region in regions {
        let Some(target) = region_target(region.bounds, rect) else {
            continue;
        };
        for py in target[1]..target[1] + target[3] {
            let row = (py - ry) as usize * width;
            for px in target[0]..target[0] + target[2] {
                let at = (row + (px - rx) as usize) * 4;
                if at + 4 > output.len() || at + 4 > redacted.len() {
                    continue;
                }
                let source = &redacted[at..at + 4];
                if source[3] == 255 {
                    output[at..at + 4].copy_from_slice(source);
                } else {
                    output[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
    }
}

/// The whole-pixel rectangle a region covers inside `rect`, matching
/// `effects::redact`'s outward rounding and clipping.
fn region_target(bounds: [f32; 4], rect: [u32; 4]) -> Option<[u32; 4]> {
    if !bounds.iter().all(|value| value.is_finite()) {
        return None;
    }
    let left = bounds[0].min(bounds[2]).floor() as i64;
    let top = bounds[1].min(bounds[3]).floor() as i64;
    let right = bounds[0].max(bounds[2]).ceil() as i64;
    let bottom = bounds[1].max(bounds[3]).ceil() as i64;
    let rx = i64::from(rect[0]);
    let ry = i64::from(rect[1]);
    let clip_right = rx + i64::from(rect[2]);
    let clip_bottom = ry + i64::from(rect[3]);
    let x0 = left.clamp(rx, clip_right);
    let y0 = top.clamp(ry, clip_bottom);
    let x1 = right.clamp(rx, clip_right);
    let y1 = bottom.clamp(ry, clip_bottom);
    (x1 > x0 && y1 > y0).then_some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

// ─── Cached preview raster ──────────────────────────────────────────────────

/// Cached full-shot pixel passes for the live preview. Interior mutability
/// lets the view keep its `&Editor` while rebuilding only when an effect
/// input changes.
#[derive(Default)]
pub(crate) struct Raster {
    cache: RefCell<Cache>,
}

#[derive(Default)]
struct Cache {
    raw_key: Option<RawKey>,
    raw_pixels: Option<Arc<[u8]>>,
    base_image: Option<rune::Image>,
    underlay_key: Option<UnderlayKey>,
    underlay_image: Option<rune::Image>,
    patch_cache: PatchCache,
    #[cfg(test)]
    rebuilds: usize,
    #[cfg(test)]
    patch_builds: usize,
}

#[derive(Clone, PartialEq)]
struct ImageKey {
    id: u64,
    rect: Rect,
    source: usize,
    len: usize,
    source_size: [u32; 2],
}

#[derive(Clone, PartialEq)]
struct RawKey {
    shot: usize,
    shot_len: usize,
    size: [u32; 2],
    images: Vec<ImageKey>,
}

#[derive(Clone, PartialEq)]
struct RegionKey {
    bounds: [u32; 4],
    style: Style,
    scale: u32,
}

impl RegionKey {
    fn new(region: &Region) -> Self {
        Self {
            bounds: region.bounds.map(f32::to_bits),
            style: region.style,
            scale: region.scale.to_bits(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct UnderlayKey {
    raw: RawKey,
    dim: u8,
    lights: Vec<RegionKey>,
    highlights: Vec<RegionKey>,
}

#[derive(Clone, PartialEq)]
struct PatchKey {
    raw: RawKey,
    component: Vec<RegionKey>,
    region: RegionKey,
}

type PatchCache = Vec<(PatchKey, Option<Patch>)>;

#[derive(Clone)]
pub(super) struct Patch {
    pub(super) rect: [u32; 4],
    pub(super) image: rune::Image,
}

#[derive(Default)]
pub(super) struct Prepared {
    pub(super) base: Option<rune::Image>,
    pub(super) underlay: Option<rune::Image>,
    pub(super) patches: Vec<Option<Patch>>,
    pub(super) use_patches: bool,
}

fn raw_key(shot: &Shot, marks: &[Mark]) -> RawKey {
    let mut images = Vec::new();
    for mark in marks {
        if let Mark::Image(img) = mark {
            images.push(ImageKey {
                id: img.id,
                rect: img.rect,
                source: Arc::as_ptr(&img.rgba) as usize,
                len: img.rgba.len(),
                source_size: img.source_size,
            });
        }
    }
    RawKey {
        shot: Arc::as_ptr(&shot.rgba) as usize,
        shot_len: shot.rgba.len(),
        size: shot.size,
        images,
    }
}

fn upload(width: u32, height: u32, pixels: impl Into<Arc<[u8]>>) -> Option<rune::Image> {
    if width == 0 || height == 0 {
        return None;
    }
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(width, height, pixels);
    image.wait().ok()?;
    (image.pixels().size() == (width, height)).then_some(image)
}

fn rects_intersect(a: [u32; 4], b: [u32; 4]) -> bool {
    let a_right = a[0].saturating_add(a[2]);
    let a_bottom = a[1].saturating_add(a[3]);
    let b_right = b[0].saturating_add(b[2]);
    let b_bottom = b[1].saturating_add(b[3]);
    a[0] < b_right && b[0] < a_right && a[1] < b_bottom && b[1] < a_bottom
}

fn union_rect(rects: impl Iterator<Item = [u32; 4]>) -> Option<[u32; 4]> {
    let mut bounds: Option<[u32; 4]> = None;
    for [x, y, w, h] in rects {
        let right = x.saturating_add(w);
        let bottom = y.saturating_add(h);
        bounds = Some(match bounds {
            None => [x, y, right, bottom],
            Some([left, top, old_right, old_bottom]) => [
                left.min(x),
                top.min(y),
                old_right.max(right),
                old_bottom.max(bottom),
            ],
        });
    }
    bounds.map(|[left, top, right, bottom]| [left, top, right - left, bottom - top])
}

fn components(targets: &[Option<[u32; 4]>]) -> Vec<Vec<usize>> {
    let mut visited = vec![false; targets.len()];
    let mut components = Vec::new();
    for (i, target) in targets.iter().enumerate() {
        if visited[i] || target.is_none() {
            continue;
        }
        visited[i] = true;
        let mut stack = vec![i];
        let mut component = Vec::new();
        while let Some(current) = stack.pop() {
            component.push(current);
            let current_target = targets[current];
            for (j, other_target) in targets.iter().enumerate() {
                if !visited[j]
                    && let (Some(a), Some(b)) = (current_target, *other_target)
                    && rects_intersect(a, b)
                {
                    visited[j] = true;
                    stack.push(j);
                }
            }
        }
        component.sort_unstable();
        components.push(component);
    }
    components
}

fn extract_patch(redacted: &[u8], rect: [u32; 4], target: [u32; 4]) -> Option<Patch> {
    let [rx, ry, rw, _] = rect;
    let [tx, ty, tw, th] = target;
    let width = rw as usize;
    let mut pixels = Vec::with_capacity((tw as usize) * (th as usize) * 4);
    for py in ty..ty + th {
        let start = ((py - ry) as usize * width + (tx - rx) as usize) * 4;
        let end = start + tw as usize * 4;
        let slice = redacted.get(start..end)?;
        for chunk in slice.as_chunks::<4>().0 {
            pixels.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
        }
    }
    let image = upload(tw, th, pixels)?;
    Some(Patch {
        rect: target,
        image,
    })
}

/// Build preview redaction patches from the full source, one bounded
/// connected component at a time. Each component only covers the union of
/// regions whose pixel targets overlap, and unchanged components reuse their
/// cached patch images.
fn redaction_patches(
    raw: &[u8],
    size: [u32; 2],
    raw_key: &RawKey,
    regions: &[Region],
    old: PatchCache,
) -> (Vec<Option<Patch>>, PatchCache, usize) {
    let full = [0, 0, size[0], size[1]];
    let targets: Vec<Option<[u32; 4]>> = regions
        .iter()
        .map(|region| region_target(region.bounds, full))
        .collect();
    let mut patches = vec![None; regions.len()];
    let mut next_cache = Vec::with_capacity(regions.len());
    let mut computed = 0usize;
    for component in components(&targets) {
        let component_keys: Vec<RegionKey> = component
            .iter()
            .map(|&index| RegionKey::new(&regions[index]))
            .collect();
        let keys: Vec<PatchKey> = component
            .iter()
            .map(|&index| PatchKey {
                raw: raw_key.clone(),
                component: component_keys.clone(),
                region: RegionKey::new(&regions[index]),
            })
            .collect();
        let mut hits = Vec::with_capacity(component.len());
        let mut reusable = true;
        for key in &keys {
            if let Some((_, patch)) = old.iter().find(|(cached, _)| cached == key) {
                hits.push(patch.clone());
            } else {
                reusable = false;
                break;
            }
        }
        if reusable {
            for (position, &index) in component.iter().enumerate() {
                patches[index] = hits[position].clone();
                next_cache.push((keys[position].clone(), hits[position].clone()));
            }
            continue;
        }
        let Some(union) = union_rect(component.iter().filter_map(|&index| targets[index])) else {
            continue;
        };
        let mut pixels = super::super::marks::crop(raw, size[0], union);
        let members: Vec<Region> = component.iter().map(|&index| regions[index]).collect();
        redact_buffer(&mut pixels, union, &members);
        computed += 1;
        for (position, &index) in component.iter().enumerate() {
            let Some(target) = targets[index] else {
                continue;
            };
            let patch = extract_patch(&pixels, union, target);
            patches[index] = patch.clone();
            next_cache.push((keys[position].clone(), patch));
        }
    }
    (patches, next_cache, computed)
}

impl Raster {
    pub(super) fn prepare(&self, s: &Editor, regions: &Regions) -> Prepared {
        let dim = s.model.dim;
        let underlay_active =
            (!regions.lights.is_empty() && dim > 0) || !regions.highlights.is_empty();
        let use_patches = regions
            .redactions
            .iter()
            .any(|region| !matches!(region.style.redaction, Redaction::Black));
        let has_images = s.marks.iter().any(|mark| matches!(mark, Mark::Image(_)));
        if !underlay_active && !use_patches && !has_images {
            let mut cache = self.cache.borrow_mut();
            if cache.raw_key.is_some()
                || cache.raw_pixels.is_some()
                || cache.base_image.is_some()
                || cache.underlay_image.is_some()
                || !cache.patch_cache.is_empty()
                || cache.underlay_key.is_some()
            {
                *cache = Cache::default();
            }
            return Prepared::default();
        }
        let Some(shot) = s.picture() else {
            return Prepared {
                use_patches,
                ..Prepared::default()
            };
        };
        let mut cache = self.cache.borrow_mut();
        let key = raw_key(shot, &s.marks);
        if cache.raw_key.as_ref() != Some(&key) {
            let Ok(pixels) = compose_base(
                &shot.rgba,
                shot.size,
                [0, 0, shot.size[0], shot.size[1]],
                &s.marks,
            ) else {
                *cache = Cache::default();
                cache.raw_key = Some(key);
                return Prepared {
                    use_patches,
                    ..Prepared::default()
                };
            };
            cache.raw_key = Some(key);
            cache.raw_pixels = Some(Arc::from(pixels));
            cache.base_image = None;
            cache.underlay_key = None;
            cache.underlay_image = None;
            cache.patch_cache.clear();
            #[cfg(test)]
            {
                cache.rebuilds += 1;
            }
        }
        let Some(raw) = cache.raw_pixels.clone() else {
            return Prepared {
                use_patches,
                ..Prepared::default()
            };
        };
        let [w, h] = shot.size;
        let full = [0, 0, w, h];

        if underlay_active {
            let key = UnderlayKey {
                raw: cache
                    .raw_key
                    .clone()
                    .unwrap_or_else(|| raw_key(shot, &s.marks)),
                dim: if regions.lights.is_empty() { 0 } else { dim },
                lights: regions.lights.iter().map(RegionKey::new).collect(),
                highlights: regions.highlights.iter().map(RegionKey::new).collect(),
            };
            if cache.underlay_key.as_ref() != Some(&key) {
                let mut pixels = raw.as_ref().to_vec();
                effects::underlay(&mut pixels, full, &regions.lights, &regions.highlights, dim);
                cache.underlay_image = upload(w, h, pixels);
                cache.underlay_key = Some(key);
                #[cfg(test)]
                {
                    cache.rebuilds += 1;
                }
            }
        } else {
            cache.underlay_key = None;
            cache.underlay_image = None;
        }

        if !has_images {
            cache.base_image = None;
        } else if cache.base_image.is_none() && (!underlay_active || cache.underlay_image.is_none())
        {
            cache.base_image = upload(w, h, raw.clone());
        }

        let mut patches = Vec::new();
        if use_patches {
            let patch_raw_key = cache
                .raw_key
                .clone()
                .unwrap_or_else(|| raw_key(shot, &s.marks));
            let old = std::mem::take(&mut cache.patch_cache);
            let (built, cache_entries, computed) = redaction_patches(
                raw.as_ref(),
                shot.size,
                &patch_raw_key,
                &regions.redactions,
                old,
            );
            patches = built;
            cache.patch_cache = cache_entries;
            #[cfg(test)]
            {
                cache.rebuilds += computed;
                cache.patch_builds += computed;
            }
            #[cfg(not(test))]
            let _ = computed;
        } else {
            cache.patch_cache.clear();
        }

        Prepared {
            base: cache.base_image.clone(),
            underlay: cache.underlay_image.clone(),
            patches,
            use_patches,
        }
    }

    #[cfg(test)]
    pub(super) fn rebuilds(&self) -> usize {
        self.cache.borrow().rebuilds
    }

    #[cfg(test)]
    pub(super) fn patch_builds(&self) -> usize {
        self.cache.borrow().patch_builds
    }
}
