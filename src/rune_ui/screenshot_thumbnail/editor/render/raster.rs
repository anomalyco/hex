//! Pixel-effect regions, CPU compositing helpers and the preview's cached
//! raster. The live preview never replaces the shot image: only redactions
//! need a cumulative CPU buffer, built lazily and cached by layer prefix.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::super::effects::{self, Region};
use super::super::image_layer::{ImageMark, composite_image};
use super::super::marks::{Ink, Mark, Rect, Tool};
use super::super::stack::{self, LayerKind, StackItem};
use super::super::style::{Redaction, Shape, Style};
use super::super::{Editor, Shot};

/// Whether a mark is drawn as vector ink on the GPU.
pub(crate) fn is_gpu_ink(ink: &Ink) -> bool {
    matches!(
        ink.tool,
        Tool::Pen | Tool::Line | Tool::Arrow | Tool::Box | Tool::Text | Tool::Step
    )
}

/// Apply every redaction to a copy of `raw`; hard masks premask soft sampling.
#[cfg(test)]
pub(crate) fn apply_redactions(raw: &[u8], rect: [u32; 4], regions: &[Region]) -> Vec<u8> {
    let mut pixels = raw.to_vec();
    redact_buffer(&mut pixels, rect, regions);
    pixels
}

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

/// The outward-rounded whole-pixel rectangle a region covers inside `rect`.
pub(super) fn region_target(bounds: [f32; 4], rect: [u32; 4]) -> Option<[u32; 4]> {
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

// ─── Uploads and GPU residency ──────────────────────────────────────────────

/// Rune's shelf atlas handles images `<= 256` synchronously; larger textures
/// upload off-thread and need residency first.
const SHELF_MAX: u32 = 256;

/// Upload straight-alpha RGBA8 pixels and warm the image so Rune starts its
/// off-thread GPU upload immediately and wakes the cache waker when resident.
pub(super) fn upload(
    cache: Option<&rune::ImageCache>,
    width: u32,
    height: u32,
    pixels: impl Into<Arc<[u8]>>,
) -> Option<rune::Image> {
    if width == 0 || height == 0 {
        return None;
    }
    let own;
    let cache = match cache {
        Some(cache) => cache,
        None => {
            own = rune::ImageCache::new(Arc::new(|| {}));
            &own
        }
    };
    let image = cache.rgba(width, height, pixels);
    image.wait().ok()?;
    if image.pixels().size() != (width, height) {
        return None;
    }
    image.warm();
    Some(image)
}

/// Whether `image` can be bound without Rune deferring a standalone upload.
pub(super) fn is_drawable(image: &rune::Image, gpu_live: bool) -> bool {
    #[cfg(test)]
    let resident = TEST_RESIDENCY
        .with(|cell| cell.get())
        .unwrap_or_else(|| image.is_resident());
    #[cfg(not(test))]
    let resident = image.is_resident();
    is_drawable_with(image, gpu_live, resident)
}

#[cfg(test)]
thread_local! {
    static TEST_RESIDENCY: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) struct ResidencyGuard;

#[cfg(test)]
impl Drop for ResidencyGuard {
    fn drop(&mut self) {
        TEST_RESIDENCY.with(|cell| cell.set(None));
    }
}

/// Forces the residency fact for one test thread without a live GPU.
#[cfg(test)]
pub(super) fn assume_residency(resident: bool) -> ResidencyGuard {
    TEST_RESIDENCY.with(|cell| cell.set(Some(resident)));
    ResidencyGuard
}

/// Residency-gate predicate with the device residency fact passed in.
pub(super) fn is_drawable_with(image: &rune::Image, gpu_live: bool, resident: bool) -> bool {
    let (width, height) = image.pixels().size();
    if width == 0 || height == 0 {
        return false;
    }
    if !gpu_live || (width <= SHELF_MAX && height <= SHELF_MAX) {
        return true;
    }
    resident
}

// ─── Cached preview raster ──────────────────────────────────────────────────

/// Cached per-slot effect artifacts and cumulative CPU redaction state.
#[derive(Default)]
pub(crate) struct Raster {
    cache: RefCell<Cache>,
}

#[derive(Default)]
struct Cache {
    spotlights: BTreeMap<SlotId, SpotlightSlot>,
    redactions: BTreeMap<SlotId, RedactionSlot>,
    snapshot: Option<Snapshot>,
    #[cfg(test)]
    rebuilds: usize,
    #[cfg(test)]
    patch_builds: usize,
    #[cfg(test)]
    plate_builds: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SlotId {
    Mark(usize),
    Draft,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct ShotKey {
    source: usize,
    len: usize,
    size: [u32; 2],
}
#[derive(Clone, PartialEq)]
struct ImageKey {
    id: u64,
    rect: Rect,
    source: usize,
    len: usize,
    source_size: [u32; 2],
}
#[derive(Clone, PartialEq, Eq)]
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
enum LayerKey {
    Image(ImageKey),
    Highlight(RegionKey),
    Spotlight { region: RegionKey, dim: u8 },
    Redact(RegionKey),
}
#[derive(Clone, PartialEq)]
struct PrefixKey {
    shot: ShotKey,
    layers: Vec<LayerKey>,
}
#[derive(Clone)]
enum Effect {
    Image(ImageMark),
    Highlight(Region),
    Spotlight { region: Region, dim: u8 },
    Redact(Region),
}
#[derive(Clone)]
struct PixelLayer {
    key: LayerKey,
    effect: Effect,
}
struct Snapshot {
    prefix: PrefixKey,
    pixels: Arc<[u8]>,
}
#[derive(Clone, PartialEq)]
struct PlateKey {
    size: [u32; 2],
    region: RegionKey,
    dim: u8,
}
#[derive(Default)]
struct SpotlightSlot {
    key: Option<PlateKey>,
    current: Option<rune::Image>,
    shown: Option<rune::Image>,
}
#[derive(Default)]
struct RedactionSlot {
    key: Option<PrefixKey>,
    current: Option<Patch>,
    shown: Option<Patch>,
}
#[derive(Clone)]
pub(super) struct Patch {
    pub(super) rect: [u32; 4],
    pub(super) image: rune::Image,
}
#[derive(Default)]
pub(super) struct Prepared {
    pub(super) slots: Vec<SlotArt>,
}
#[derive(Clone, Default)]
pub(super) enum SlotArt {
    #[default]
    None,
    Plate(rune::Image),
    Patch(Patch),
}
fn shot_key(shot: &Shot) -> ShotKey {
    ShotKey {
        source: Arc::as_ptr(&shot.rgba) as usize,
        len: shot.rgba.len(),
        size: shot.size,
    }
}

fn ink_region(ink: &Ink, scale: f32) -> Region {
    Region {
        bounds: ink.bounds(scale),
        style: ink.style,
        scale,
    }
}

fn pixel_layer(mark: &Mark, scale: f32, dim: u8) -> Option<PixelLayer> {
    match mark {
        Mark::Image(img) => Some(PixelLayer {
            key: LayerKey::Image(ImageKey {
                id: img.id,
                rect: img.rect,
                source: Arc::as_ptr(&img.rgba) as usize,
                len: img.rgba.len(),
                source_size: img.source_size,
            }),
            effect: Effect::Image(img.clone()),
        }),
        Mark::Ink(ink) if ink.tool == Tool::Redact => {
            let region = ink_region(ink, scale);
            Some(PixelLayer {
                key: LayerKey::Redact(RegionKey::new(&region)),
                effect: Effect::Redact(region),
            })
        }
        Mark::Ink(ink) if ink.tool == Tool::Highlight => {
            let region = ink_region(ink, scale);
            Some(PixelLayer {
                key: LayerKey::Highlight(RegionKey::new(&region)),
                effect: Effect::Highlight(region),
            })
        }
        Mark::Ink(ink) if ink.tool == Tool::Spotlight && dim > 0 => {
            let region = ink_region(ink, scale);
            Some(PixelLayer {
                key: LayerKey::Spotlight {
                    region: RegionKey::new(&region),
                    dim,
                },
                effect: Effect::Spotlight { region, dim },
            })
        }
        _ => None,
    }
}

fn apply_layer(rgba: &mut [u8], size: [u32; 2], effect: &Effect) {
    match effect {
        Effect::Image(img) => composite_image(rgba, size, [0.0, 0.0], img),
        Effect::Highlight(region) => effects::apply_highlight(rgba, size, region),
        Effect::Spotlight { region, dim } => effects::apply_spotlight(rgba, size, region, *dim),
        Effect::Redact(region) => effects::redact_region(rgba, size, region),
    }
}

/// Lazily materializes the cumulative CPU raster, resuming from the cached
/// committed-prefix snapshot when the prefix still matches.
struct Cum<'a> {
    shot: &'a Shot,
    shot_key: ShotKey,
    old: Option<Snapshot>,
    value: Option<Vec<u8>>,
    applied: usize,
    pending: Vec<PixelLayer>,
    committed_len: Option<usize>,
    snapshot_needed: bool,
    captured: Option<Arc<[u8]>>,
    rebuilds: usize,
}

impl<'a> Cum<'a> {
    fn new(shot: &'a Shot, shot_key: ShotKey, old: Option<Snapshot>) -> Self {
        Self {
            shot,
            shot_key,
            old,
            value: None,
            applied: 0,
            pending: Vec::new(),
            committed_len: None,
            snapshot_needed: false,
            captured: None,
            rebuilds: 0,
        }
    }
    fn prefix_with(&self, extra: &LayerKey) -> PrefixKey {
        let mut layers = Vec::with_capacity(self.pending.len() + 1);
        layers.extend(self.pending.iter().map(|layer| layer.key.clone()));
        layers.push(extra.clone());
        PrefixKey {
            shot: self.shot_key,
            layers,
        }
    }
    fn push(&mut self, layer: PixelLayer) {
        self.pending.push(layer);
        if self.value.is_some() {
            self.apply_next();
        }
    }
    fn ensure(&mut self) {
        let target = self.pending.len();
        if self.value.is_none() {
            let mut start = 0;
            let mut base = None;
            if let Some(old) = &self.old {
                let len = old.prefix.layers.len();
                if len <= target && self.old_matches(&self.pending[..len]) {
                    base = Some(old.pixels.to_vec());
                    start = len;
                }
            }
            self.value = Some(base.unwrap_or_else(|| (*self.shot.rgba).clone()));
            self.applied = start;
            self.rebuilds += 1;
        }
        while self.applied < target {
            self.apply_next();
        }
    }
    fn apply_next(&mut self) {
        let index = self.applied;
        if self.committed_len == Some(index) {
            self.capture();
        }
        let layer = self.pending[index].clone();
        apply_layer(
            self.value.as_mut().expect("raster ready"),
            self.shot.size,
            &layer.effect,
        );
        self.applied += 1;
        self.rebuilds += 1;
    }
    fn old_matches(&self, prefix: &[PixelLayer]) -> bool {
        self.old.as_ref().is_some_and(|old| {
            old.prefix.shot == self.shot_key
                && old.prefix.layers.len() == prefix.len()
                && prefix
                    .iter()
                    .zip(&old.prefix.layers)
                    .all(|(layer, key)| &layer.key == key)
        })
    }
    fn mark_committed(&mut self) {
        if self.committed_len.is_some() {
            return;
        }
        let committed = self.pending.len();
        self.committed_len = Some(committed);
        self.snapshot_needed = !self.old_matches(&self.pending);
        self.capture();
    }
    fn capture(&mut self) {
        if !self.snapshot_needed || self.captured.is_some() {
            return;
        }
        if let Some(value) = &self.value {
            self.captured = Some(Arc::from(value.as_slice()));
        }
    }
    fn finish(mut self) -> Option<Snapshot> {
        if self.committed_len.is_none() {
            self.mark_committed();
        }
        let committed = self.committed_len.unwrap_or(self.pending.len());
        let prefix = PrefixKey {
            shot: self.shot_key,
            layers: self.pending[..committed]
                .iter()
                .map(|layer| layer.key.clone())
                .collect(),
        };
        if self.old.as_ref().is_some_and(|old| old.prefix == prefix) {
            return self.old;
        }
        self.captured.map(|pixels| Snapshot { prefix, pixels })
    }
}

fn extract_patch(
    redacted: &[u8],
    rect: [u32; 4],
    target: [u32; 4],
    cache: Option<&rune::ImageCache>,
) -> Option<Patch> {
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
    let image = upload(cache, tw, th, pixels)?;
    Some(Patch {
        rect: target,
        image,
    })
}

fn stack_has_soft_redaction(s: &Editor, items: &[StackItem]) -> bool {
    items.iter().any(|item| {
        let mark = match *item {
            StackItem::Mark { index } => s.marks.get(index),
            StackItem::Draft => s.draft.as_ref(),
            StackItem::Typing { .. } => None,
        };
        matches!(
            mark,
            Some(Mark::Ink(ink))
                if ink.tool == Tool::Redact && ink.style.redaction != Redaction::Black
        )
    })
}

impl Raster {
    pub(super) fn prepare(&self, s: &Editor, gpu_live: bool) -> Prepared {
        let Some(shot) = s.picture() else {
            return Prepared::default();
        };
        let size = shot.size;
        let scale = shot.scale;
        let dim = s.model.dim;
        let key = shot_key(shot);
        let items = stack::build(s);
        let image_cache = s.image_cache();
        let mut cache = self.cache.borrow_mut();
        let soft = stack_has_soft_redaction(s, &items);
        let old_snapshot = cache.snapshot.take();
        let mut cum = soft.then(|| Cum::new(shot, key, old_snapshot));
        let mut slots = vec![SlotArt::None; items.len()];
        let mut seen_spotlights = Vec::new();
        let mut seen_redactions = Vec::new();
        let mut patch_work = 0usize;
        let mut plate_work = 0usize;
        for (slot_index, item) in items.iter().enumerate() {
            let (slot_id, mark, draft) = match *item {
                StackItem::Typing { .. } => continue,
                StackItem::Mark { index } => {
                    let Some(mark) = s.marks.get(index) else {
                        continue;
                    };
                    (SlotId::Mark(index), mark, false)
                }
                StackItem::Draft => {
                    let Some(mark) = s.draft.as_ref() else {
                        continue;
                    };
                    (SlotId::Draft, mark, true)
                }
            };
            if draft && let Some(cum) = &mut cum {
                cum.mark_committed();
            }
            match stack::layer_kind(mark) {
                LayerKind::Vector => {}
                LayerKind::Highlight | LayerKind::Image => {
                    if let Some(cum) = &mut cum
                        && let Some(layer) = pixel_layer(mark, scale, dim)
                    {
                        cum.push(layer);
                    }
                }
                LayerKind::Spotlight => {
                    let Mark::Ink(ink) = mark else {
                        continue;
                    };
                    if let Some(cum) = &mut cum
                        && let Some(layer) = pixel_layer(mark, scale, dim)
                    {
                        cum.push(layer);
                    }
                    if ink.style.shape == Shape::Rectangle {
                        continue;
                    }
                    seen_spotlights.push(slot_id);
                    let region = ink_region(ink, scale);
                    let plate_key = PlateKey {
                        size,
                        region: RegionKey::new(&region),
                        dim,
                    };
                    let entry = cache.spotlights.entry(slot_id).or_default();
                    if dim == 0 {
                        entry.key = Some(plate_key);
                        entry.current = None;
                        entry.shown = None;
                        continue;
                    }
                    if entry.key.as_ref() != Some(&plate_key) {
                        let plate = effects::spotlight_plate(size, &region, dim);
                        entry.key = Some(plate_key);
                        entry.current = upload(image_cache, size[0], size[1], plate);
                        plate_work += 1;
                    }
                    let chosen = match &entry.current {
                        Some(image) if is_drawable(image, gpu_live) => {
                            entry.shown = Some(image.clone());
                            Some(image.clone())
                        }
                        _ => entry.shown.clone(),
                    };
                    if let Some(image) = chosen {
                        slots[slot_index] = SlotArt::Plate(image);
                    }
                }
                LayerKind::Redact => {
                    let Mark::Ink(ink) = mark else {
                        continue;
                    };
                    let region = ink_region(ink, scale);
                    let layer = PixelLayer {
                        key: LayerKey::Redact(RegionKey::new(&region)),
                        effect: Effect::Redact(region),
                    };
                    if ink.style.redaction == Redaction::Black {
                        if let Some(cum) = &mut cum {
                            cum.push(layer);
                        }
                        continue;
                    }
                    let Some(cum) = cum.as_mut() else {
                        continue;
                    };
                    seen_redactions.push(slot_id);
                    let patch_key = cum.prefix_with(&layer.key);
                    let hit = cache
                        .redactions
                        .get(&slot_id)
                        .is_some_and(|entry| entry.key.as_ref() == Some(&patch_key));
                    cum.push(layer);
                    if !hit {
                        cum.ensure();
                        let full = [0, 0, size[0], size[1]];
                        let patch = cum.value.as_ref().and_then(|pixels| {
                            let target = region_target(region.bounds, full)?;
                            patch_work += 1;
                            extract_patch(pixels, full, target, image_cache)
                        });
                        let entry = cache.redactions.entry(slot_id).or_default();
                        entry.key = Some(patch_key);
                        entry.current = patch;
                    }
                    let entry = cache.redactions.entry(slot_id).or_default();
                    let chosen = match &entry.current {
                        Some(current) if is_drawable(&current.image, gpu_live) => {
                            entry.shown = Some(current.clone());
                            Some(current.clone())
                        }
                        Some(current) => entry
                            .shown
                            .as_ref()
                            .filter(|shown| shown.rect == current.rect)
                            .cloned(),
                        None => None,
                    };
                    if let Some(patch) = chosen {
                        slots[slot_index] = SlotArt::Patch(patch);
                    }
                }
            }
        }
        let rebuild_work = if let Some(cum) = cum {
            let work = cum.rebuilds;
            cache.snapshot = cum.finish();
            cache
                .redactions
                .retain(|id, _| seen_redactions.contains(id));
            work
        } else {
            cache.snapshot = None;
            cache.redactions.clear();
            0
        };
        cache
            .spotlights
            .retain(|id, _| seen_spotlights.contains(id));
        #[cfg(test)]
        {
            cache.rebuilds += rebuild_work;
            cache.patch_builds += patch_work;
            cache.plate_builds += plate_work;
        }
        #[cfg(not(test))]
        let _ = (rebuild_work, patch_work, plate_work);

        Prepared { slots }
    }

    #[cfg(test)]
    pub(super) fn rebuilds(&self) -> usize {
        self.cache.borrow().rebuilds
    }

    #[cfg(test)]
    pub(super) fn patch_builds(&self) -> usize {
        self.cache.borrow().patch_builds
    }

    #[cfg(test)]
    pub(super) fn plate_builds(&self) -> usize {
        self.cache.borrow().plate_builds
    }
}
