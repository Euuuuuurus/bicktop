//! Asynchronous Windows Shell icon loading with a bounded main-thread LRU cache.
//!
//! All GDI/Shell work happens on two background workers. Workers never touch a
//! Direct2D render target; they send validated premultiplied BGRA pixels back to
//! the UI thread through a bounded channel and wake it with `PostMessageW`.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bicktop_core::{TileSourceKind, extract_tile_accent, normalize_target_key};
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HDC, HGDIOBJ, RGBQUAD,
    SelectObject,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IBindCtx,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGFI_SYSICONINDEX, SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE,
    SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DI_NORMAL, DestroyIcon, DrawIconEx, HICON, PostMessageW, WM_APP,
};
use windows::core::PCWSTR;

use crate::gfx::d2d::BGRA_BYTES_PER_PIXEL;

pub const WM_APP_ICONS: u32 = WM_APP + 2;
pub const ICON_SIZE_BUCKETS: [u16; 6] = [32, 48, 64, 96, 128, 256];
pub const ICON_CACHE_CAPACITY: usize = 512;
pub const ICON_CACHE_BYTE_LIMIT: usize = 64 * 1024 * 1024;
pub use bicktop_core::tile_style::{
    FOLDER_LIST_ITEM_ICON_DIP as LARGE_FOLDER_ITEM_ICON_DIP,
    FOLDER_LIST_ITEM_ICON_DIP as LARGE_HEADER_ICON_DIP,
    FOLDER_MEDIUM_ITEM_ICON_DIP as MEDIUM_FOLDER_ITEM_ICON_DIP, LARGE_ICON_DIP, MEDIUM_ICON_DIP,
    SMALL_ICON_DIP, WIDE_ICON_DIP,
};
pub const MEDIUM_FOLDER_PREVIEW_COUNT: usize = 4;
const ICON_WORKER_COUNT: usize = 2;
const REQUEST_QUEUE_CAPACITY: usize = 128;
const COMPLETION_QUEUE_CAPACITY: usize = 256;
const MODIFIED_PROBE_TTL_MS: u64 = 1_500;
const MODIFIED_PROBE_LIMIT: usize = 1024;
const PLACEHOLDER_FALLBACK_ACCENT: [u8; 3] = [38, 116, 172];
const ICON_EXTRACTOR_VERSION: u16 = 5;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct IconLookupKey {
    target_key: String,
    kind: TileSourceKind,
    pixel_size: u16,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct IconCacheKey {
    target_key: String,
    kind: TileSourceKind,
    pixel_size: u16,
    modified_key: Option<u128>,
    extractor_version: u16,
}

#[derive(Clone, Debug)]
pub struct IconRequestSpec {
    pub target: String,
    pub kind: TileSourceKind,
    pub pixel_size: u16,
}

impl IconRequestSpec {
    #[must_use]
    pub fn new(target: impl Into<String>, kind: TileSourceKind, pixel_size: u16) -> Self {
        Self {
            target: target.into(),
            kind,
            pixel_size: icon_bucket_for_pixels(pixel_size),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconPixels {
    pub cache_id: u64,
    pub width: u32,
    pub height: u32,
    /// Top-down premultiplied BGRA pixels.
    pub pixels: Vec<u8>,
    /// Readable tile background color derived from opaque icon pixels.
    pub accent: [u8; 3],
}

static NEXT_ICON_CACHE_ID: AtomicU64 = AtomicU64::new(1);

impl IconPixels {
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.pixels.len()
    }
}

enum CachedPayload {
    Ready(IconPixels),
    Failed,
}

struct CacheEntry {
    payload: CachedPayload,
    bytes: usize,
    last_used: u64,
}

#[derive(Clone)]
struct ActiveIcon {
    key: IconCacheKey,
    target: String,
}

struct IconRequest {
    id: u64,
    key: IconCacheKey,
    target: String,
    kind: TileSourceKind,
    pixel_size: u16,
}

struct IconCompletion {
    id: u64,
    key: IconCacheKey,
    result: Option<IconPixels>,
}

/// Main-thread owner of the Shell icon workers and bounded LRU cache.
pub struct IconService {
    hwnd: Arc<AtomicIsize>,
    request_tx: Option<SyncSender<IconRequest>>,
    completion_rx: Receiver<IconCompletion>,
    workers: Vec<JoinHandle<()>>,
    cache: HashMap<IconCacheKey, CacheEntry>,
    cache_bytes: usize,
    active: HashMap<IconLookupKey, ActiveIcon>,
    pending: HashMap<u64, IconCacheKey>,
    cancelled: Arc<Mutex<HashSet<u64>>>,
    modified_probes: HashMap<String, (Option<u128>, Instant)>,
    next_request_id: u64,
    lru_clock: u64,
    started_at: Instant,
    animations_enabled: bool,
}

impl IconService {
    #[must_use]
    pub fn new(hwnd: HWND, animations_enabled: bool) -> Self {
        let hwnd = Arc::new(AtomicIsize::new(hwnd.0 as isize));
        let cancelled = Arc::new(Mutex::new(HashSet::new()));
        let (request_tx, request_rx) = mpsc::sync_channel(REQUEST_QUEUE_CAPACITY);
        let request_rx = Arc::new(Mutex::new(request_rx));
        let (completion_tx, completion_rx) = mpsc::sync_channel(COMPLETION_QUEUE_CAPACITY);
        let mut workers = Vec::with_capacity(ICON_WORKER_COUNT);
        for index in 0..ICON_WORKER_COUNT {
            let rx = Arc::clone(&request_rx);
            let tx = completion_tx.clone();
            let hwnd = Arc::clone(&hwnd);
            let cancelled = Arc::clone(&cancelled);
            workers.push(thread::spawn(move || {
                icon_worker_loop(index, &rx, &tx, &hwnd, &cancelled);
            }));
        }
        drop(completion_tx);
        Self {
            hwnd,
            request_tx: Some(request_tx),
            completion_rx,
            workers,
            cache: HashMap::new(),
            cache_bytes: 0,
            active: HashMap::new(),
            pending: HashMap::new(),
            cancelled,
            modified_probes: HashMap::new(),
            next_request_id: 1,
            lru_clock: 1,
            started_at: Instant::now(),
            animations_enabled,
        }
    }

    pub fn set_hwnd(&self, hwnd: HWND) {
        self.hwnd.store(hwnd.0 as isize, Ordering::Release);
    }

    pub fn set_animations_enabled(&mut self, enabled: bool) {
        self.animations_enabled = enabled;
    }

    #[must_use]
    pub const fn animations_enabled(&self) -> bool {
        self.animations_enabled
    }

    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Returns a 0.0-1.0 shimmer wave for loading placeholders. Reduced-motion
    /// mode returns a stable value so no frames need to be scheduled.
    #[must_use]
    pub fn placeholder_wave(&self) -> f32 {
        if !self.animations_enabled {
            return 0.5;
        }
        let phase = (self.started_at.elapsed().as_millis() % 800) as f32 / 800.0;
        0.5 - 0.5 * (phase * std::f32::consts::TAU).cos()
    }

    /// Reconciles the current visible icon set with the cache and workers.
    /// Requests outside the new visible set are cancelled immediately.
    pub fn sync_visible(&mut self, requests: impl IntoIterator<Item = IconRequestSpec>) {
        let mut next_active = HashMap::new();
        let mut desired_keys = HashSet::new();
        for spec in requests {
            let target_key = normalize_target_key(&spec.target);
            if target_key.is_empty() {
                continue;
            }
            let pixel_size = icon_bucket_for_pixels(spec.pixel_size);
            let lookup = IconLookupKey {
                target_key: target_key.clone(),
                kind: spec.kind,
                pixel_size,
            };
            if next_active.contains_key(&lookup) {
                continue;
            }
            let modified_key = self.modified_key(&target_key, &spec.target);
            let key = IconCacheKey {
                target_key,
                kind: spec.kind,
                pixel_size,
                modified_key,
                extractor_version: ICON_EXTRACTOR_VERSION,
            };
            desired_keys.insert(key.clone());
            next_active.insert(
                lookup,
                ActiveIcon {
                    key,
                    target: spec.target,
                },
            );
        }
        self.active = next_active;

        let stale_pending: Vec<u64> = self
            .pending
            .iter()
            .filter_map(|(id, key)| (!desired_keys.contains(key)).then_some(*id))
            .collect();
        for id in stale_pending {
            self.pending.remove(&id);
            if let Ok(mut cancelled) = self.cancelled.lock() {
                cancelled.insert(id);
            }
        }

        let mut pending_keys: HashSet<IconCacheKey> = self.pending.values().cloned().collect();
        let active_entries: Vec<(IconLookupKey, ActiveIcon)> = self
            .active
            .iter()
            .map(|(lookup, entry)| (lookup.clone(), entry.clone()))
            .collect();
        for (lookup, entry) in active_entries {
            if self.cache.contains_key(&entry.key) {
                self.touch_cache(&entry.key);
                continue;
            }
            if pending_keys.contains(&entry.key) {
                continue;
            }
            let Some(tx) = self.request_tx.as_ref() else {
                continue;
            };
            let id = self.next_request_id;
            self.next_request_id = self.next_request_id.saturating_add(1).max(1);
            let request = IconRequest {
                id,
                key: entry.key.clone(),
                target: entry.target.clone(),
                kind: lookup.kind,
                pixel_size: lookup.pixel_size,
            };
            if tx.try_send(request).is_ok() {
                self.pending.insert(id, entry.key.clone());
                pending_keys.insert(entry.key.clone());
            }
        }
    }

    /// Drains completed worker items onto the LRU cache. Returns the number of
    /// accepted completions so the window can repaint when state changed.
    pub fn poll_results(&mut self) -> usize {
        let mut accepted = 0usize;
        while let Ok(completion) = self.completion_rx.try_recv() {
            if self.pending.remove(&completion.id).is_none() {
                continue;
            }
            if !self
                .active
                .values()
                .any(|active| active.key == completion.key)
            {
                continue;
            }
            let payload = match completion.result {
                Some(image) => CachedPayload::Ready(image),
                None => CachedPayload::Failed,
            };
            self.insert_cache(completion.key, payload);
            accepted += 1;
        }
        accepted
    }

    #[must_use]
    pub fn lookup(
        &self,
        target: &str,
        kind: TileSourceKind,
        pixel_size: u16,
    ) -> Option<&IconPixels> {
        let lookup = IconLookupKey {
            target_key: normalize_target_key(target),
            kind,
            pixel_size: icon_bucket_for_pixels(pixel_size),
        };
        let active = self.active.get(&lookup)?;
        let entry = self.cache.get(&active.key)?;
        match &entry.payload {
            CachedPayload::Ready(image) => Some(image),
            CachedPayload::Failed => None,
        }
    }

    /// Returns the exact cached icon bucket when available, otherwise the
    /// closest cached bucket for the same `(target, kind)` so transitional
    /// sizes do not flicker back to placeholders.
    #[must_use]
    pub fn get_nearest(
        &self,
        target: &str,
        kind: TileSourceKind,
        pixel_size: u16,
    ) -> Option<&IconPixels> {
        if let Some(exact) = self.lookup(target, kind, pixel_size) {
            return Some(exact);
        }
        let target_key = normalize_target_key(target);
        let desired = i32::from(icon_bucket_for_pixels(pixel_size));
        self.cache
            .iter()
            .filter_map(|(key, entry)| {
                if key.target_key != target_key
                    || key.kind != kind
                    || key.extractor_version != ICON_EXTRACTOR_VERSION
                {
                    return None;
                }
                let CachedPayload::Ready(image) = &entry.payload else {
                    return None;
                };
                let delta = (i32::from(key.pixel_size) - desired).abs();
                let prefer_larger = i32::from(key.pixel_size) < desired;
                Some(((delta, prefer_larger), image))
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, image)| image)
    }

    #[must_use]
    pub fn is_loading(&self, target: &str, kind: TileSourceKind, pixel_size: u16) -> bool {
        let lookup = IconLookupKey {
            target_key: normalize_target_key(target),
            kind,
            pixel_size: icon_bucket_for_pixels(pixel_size),
        };
        let Some(active) = self.active.get(&lookup) else {
            return false;
        };
        self.pending.values().any(|key| key == &active.key)
    }

    fn modified_key(&mut self, target_key: &str, target: &str) -> Option<u128> {
        if let Some((key, checked_at)) = self.modified_probes.get(target_key)
            && checked_at.elapsed().as_millis() < u128::from(MODIFIED_PROBE_TTL_MS)
        {
            return *key;
        }
        if self.modified_probes.len() >= MODIFIED_PROBE_LIMIT {
            let oldest = self
                .modified_probes
                .iter()
                .min_by_key(|(_, (_, checked_at))| *checked_at)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.modified_probes.remove(&oldest);
            }
        }
        let key = if target_key.starts_with("shell:") {
            None
        } else {
            fs::metadata(target)
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .map(system_time_key)
        };
        self.modified_probes
            .insert(target_key.to_owned(), (key, Instant::now()));
        key
    }

    fn touch_cache(&mut self, key: &IconCacheKey) {
        self.lru_clock = self.lru_clock.saturating_add(1);
        if let Some(entry) = self.cache.get_mut(key) {
            entry.last_used = self.lru_clock;
        }
    }

    fn insert_cache(&mut self, key: IconCacheKey, payload: CachedPayload) {
        let bytes = match &payload {
            CachedPayload::Ready(image) => {
                image.byte_len().saturating_add(size_of::<IconCacheKey>())
            }
            CachedPayload::Failed => size_of::<IconCacheKey>(),
        };
        if bytes > ICON_CACHE_BYTE_LIMIT {
            return;
        }
        self.lru_clock = self.lru_clock.saturating_add(1);
        if let Some(previous) = self.cache.remove(&key) {
            self.cache_bytes = self.cache_bytes.saturating_sub(previous.bytes);
        }
        self.cache_bytes = self.cache_bytes.saturating_add(bytes);
        self.cache.insert(
            key.clone(),
            CacheEntry {
                payload,
                bytes,
                last_used: self.lru_clock,
            },
        );
        while self.cache.len() > ICON_CACHE_CAPACITY || self.cache_bytes > ICON_CACHE_BYTE_LIMIT {
            let oldest = self
                .cache
                .iter()
                .filter(|(candidate, _)| *candidate != &key)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(candidate, _)| candidate.clone());
            let Some(oldest) = oldest else {
                break;
            };
            if let Some(removed) = self.cache.remove(&oldest) {
                self.cache_bytes = self.cache_bytes.saturating_sub(removed.bytes);
            }
        }
    }
}

impl Drop for IconService {
    fn drop(&mut self) {
        self.request_tx.take();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

#[must_use]
pub fn icon_pixel_bucket(display_dip: f32, scale: f32) -> u16 {
    let requested = (display_dip.max(1.0) * scale.max(1.0)).ceil();
    ICON_SIZE_BUCKETS
        .iter()
        .copied()
        .find(|bucket| f32::from(*bucket) >= requested)
        .unwrap_or(*ICON_SIZE_BUCKETS.last().expect("bucket list is non-empty"))
}

#[must_use]
pub fn icon_bucket_for_pixels(requested: u16) -> u16 {
    ICON_SIZE_BUCKETS
        .iter()
        .copied()
        .find(|bucket| *bucket >= requested)
        .unwrap_or(*ICON_SIZE_BUCKETS.last().expect("bucket list is non-empty"))
}

fn system_time_key(time: SystemTime) -> u128 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos(),
        Err(error) => u128::MAX - error.duration().as_nanos(),
    }
}

fn icon_worker_loop(
    _index: usize,
    requests: &Mutex<Receiver<IconRequest>>,
    completions: &SyncSender<IconCompletion>,
    hwnd: &AtomicIsize,
    cancelled: &Mutex<HashSet<u64>>,
) {
    // SAFETY: Each worker initializes and balances its own COM apartment.
    let com_initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    loop {
        let request = match requests.lock() {
            Ok(receiver) => receiver.recv(),
            Err(_) => break,
        };
        let Ok(request) = request else {
            break;
        };
        if take_cancelled(cancelled, request.id) {
            continue;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            load_icon(&request.target, request.kind, request.pixel_size)
        }))
        .unwrap_or(None);
        if take_cancelled(cancelled, request.id) {
            continue;
        }
        let completion = IconCompletion {
            id: request.id,
            key: request.key,
            result,
        };
        if completions.try_send(completion).is_ok() {
            let target = hwnd.load(Ordering::Acquire);
            if target != 0 {
                // SAFETY: HWND is only a numeric cross-thread handle here;
                // PostMessageW is explicitly permitted for worker notifications.
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(target as *mut c_void)),
                        WM_APP_ICONS,
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
            }
        }
    }
    if com_initialized {
        // SAFETY: Balances the successful CoInitializeEx in this worker.
        unsafe {
            CoUninitialize();
        }
    }
}

fn take_cancelled(cancelled: &Mutex<HashSet<u64>>, id: u64) -> bool {
    cancelled
        .lock()
        .map(|mut ids| ids.remove(&id))
        .unwrap_or(false)
}

mod image;
mod shortcut;
use image::{load_icon, validate_icon_dimensions};

fn finalize_icon_pixels(
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    max_side: u16,
) -> Option<IconPixels> {
    let (width, height, mut pixels) = normalize_jumbo_corner_icon(width, height, pixels);
    validate_icon_dimensions(width, height, max_side)?;
    let expected = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(BGRA_BYTES_PER_PIXEL)?;
    if pixels.len() != expected {
        return None;
    }

    let max_alpha = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[3])
        .max()
        .unwrap_or(0);
    if max_alpha == 0 {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    let opaque_count = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 16)
        .count();
    if opaque_count == 0 {
        return None;
    }

    let accent = extract_tile_accent(&pixels, PLACEHOLDER_FALLBACK_ACCENT).rgb;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha < 255 {
            pixel[0] = ((u16::from(pixel[0]) * alpha + 127) / 255) as u8;
            pixel[1] = ((u16::from(pixel[1]) * alpha + 127) / 255) as u8;
            pixel[2] = ((u16::from(pixel[2]) * alpha + 127) / 255) as u8;
        }
    }
    Some(IconPixels {
        cache_id: NEXT_ICON_CACHE_ID.fetch_add(1, Ordering::Relaxed),
        width,
        height,
        pixels,
        accent,
    })
}

/// Detects Windows `SHIL_JUMBO` artifacts where legacy apps (e.g. Magpie)
/// draw a tiny 16–64 px icon in the top-left corner of a 256×256 canvas,
/// crops tightly with symmetric padding, and bilinearly rescales centered.
pub(super) fn normalize_jumbo_corner_icon(
    width: u32,
    height: u32,
    pixels: Vec<u8>,
) -> (u32, u32, Vec<u8>) {
    let expected = match (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(BGRA_BYTES_PER_PIXEL))
    {
        Some(n) if pixels.len() == n && width >= 64 && height >= 64 => n,
        _ => return (width, height, pixels),
    };
    let _ = expected;
    let (mut min_x, mut min_y) = (width, height);
    let (mut max_x, mut max_y) = (0_u32, 0_u32);
    let mut found = false;
    for y in 0..height {
        let row = y as usize * width as usize;
        for x in 0..width {
            let a = pixels[(row + x as usize) * 4 + 3];
            if a > 16 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                found = true;
            }
        }
    }
    if !found {
        return (width, height, pixels);
    }
    let content_w = max_x - min_x + 1;
    let content_h = max_y - min_y + 1;
    let is_tiny_top_left = content_w <= width * 45 / 100
        && content_h <= height * 45 / 100
        && max_x < width * 60 / 100
        && max_y < height * 60 / 100;
    if !is_tiny_top_left {
        return (width, height, pixels);
    }
    let side = content_w.max(content_h) as f32;
    let pad = (side * 0.08).max(1.0);
    let src_side = side + pad * 2.0;
    let cx = (min_x as f32 + max_x as f32 + 1.0) * 0.5;
    let cy = (min_y as f32 + max_y as f32 + 1.0) * 0.5;
    let src_left = cx - src_side * 0.5;
    let src_top = cy - src_side * 0.5;
    let mut out = vec![0_u8; pixels.len()];
    let wf = width as f32;
    let hf = height as f32;
    for dy in 0..height {
        let sy = src_top + ((dy as f32 + 0.5) / hf) * src_side - 0.5;
        let y0 = sy.floor() as i32;
        let y1 = y0 + 1;
        let fy = sy - y0 as f32;
        for dx in 0..width {
            let sx = src_left + ((dx as f32 + 0.5) / wf) * src_side - 0.5;
            let x0 = sx.floor() as i32;
            let x1 = x0 + 1;
            let fx = sx - x0 as f32;
            let sample = |px: i32, py: i32| -> [f32; 4] {
                if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                    return [0.0; 4];
                }
                let off = (py as usize * width as usize + px as usize) * 4;
                [
                    f32::from(pixels[off]),
                    f32::from(pixels[off + 1]),
                    f32::from(pixels[off + 2]),
                    f32::from(pixels[off + 3]),
                ]
            };
            let c00 = sample(x0, y0);
            let c10 = sample(x1, y0);
            let c01 = sample(x0, y1);
            let c11 = sample(x1, y1);
            let out_off = (dy as usize * width as usize + dx as usize) * 4;
            for ch in 0..4 {
                let top = c00[ch] + (c10[ch] - c00[ch]) * fx;
                let bot = c01[ch] + (c11[ch] - c01[ch]) * fx;
                out[out_off + ch] = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (width, height, out)
}

#[cfg(test)]
mod jumbo_tests {
    use super::*;

    #[test]
    fn normalizes_tiny_top_left_jumbo_icon_to_centered_canvas() {
        let (w, h) = (256_u32, 256_u32);
        let mut pixels = vec![0_u8; (w * h * 4) as usize];
        for y in 4..36 {
            for x in 4..36 {
                let off = (y as usize * w as usize + x as usize) * 4;
                pixels[off..off + 4].copy_from_slice(&[240, 120, 40, 255]);
            }
        }
        let (nw, nh, out) = normalize_jumbo_corner_icon(w, h, pixels);
        assert_eq!((nw, nh), (256, 256));
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (w, 0, h, 0);
        for y in 0..h {
            for x in 0..w {
                if out[(y as usize * w as usize + x as usize) * 4 + 3] > 128 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(max_x - min_x > 180, "width span {}", max_x - min_x);
        assert!(max_y - min_y > 180, "height span {}", max_y - min_y);
        let cx = (min_x + max_x) / 2;
        let cy = (min_y + max_y) / 2;
        assert!((cx as i32 - 128).abs() <= 4);
        assert!((cy as i32 - 128).abs() <= 4);
    }
}

struct BitmapGuard(windows::Win32::Graphics::Gdi::HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        // SAFETY: The guard owns this live GDI bitmap exactly once.
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0.0));
        }
    }
}

struct IconGuard(HICON);

impl Drop for IconGuard {
    fn drop(&mut self) {
        // SAFETY: The guard owns this live icon exactly once.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}

struct DcGuard(HDC);

impl Drop for DcGuard {
    fn drop(&mut self) {
        // SAFETY: The guard owns this private compatible DC exactly once.
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

struct SelectionGuard {
    dc: HDC,
    previous: HGDIOBJ,
}

impl Drop for SelectionGuard {
    fn drop(&mut self) {
        // SAFETY: Restores the object that was selected out of the live DC.
        unsafe {
            let _ = SelectObject(self.dc, self.previous);
        }
    }
}

#[cfg(test)]
mod tests;
