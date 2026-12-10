use crate::image::decode::{DecodedImage, decode_image_file};
use crate::image::scaler::resize_lanczos3;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

/// Notification sent to the winit event loop when a background decode finishes.
#[derive(Debug, Clone)]
pub struct DecodeReady {
    pub path: PathBuf,
    #[allow(dead_code)]
    pub generation: u64,
    pub error: Option<String>,
}

struct CacheEntry {
    image: Arc<DecodedImage>,
    last_used: u64,
    /// If true, this entry was downsampled to save memory while unfocused.
    is_downsampled_background: bool,
}

struct CacheState {
    entries: HashMap<PathBuf, CacheEntry>,
    in_flight: HashSet<PathBuf>,
    total_bytes: usize,
    max_bytes: usize,
    max_animation_bytes: usize,
    tick: u64,
    /// Active window's current image (P0 - never evicted).
    pinned_active: HashSet<PathBuf>,
    /// Unfocused windows' current images (P1 - kept, downsampled if needed).
    pinned_unfocused: HashMap<PathBuf, (u32, u32)>,
}

impl CacheState {
    fn evict_if_needed(&mut self) {
        if self.total_bytes <= self.max_bytes {
            return;
        }

        // First pass: evict unpinned lookahead entries in LRU order (P2/P3)
        let mut candidates: Vec<(PathBuf, u64)> = self
            .entries
            .iter()
            .filter(|(p, _)| !self.pinned_active.contains(*p) && !self.pinned_unfocused.contains_key(*p))
            .map(|(p, e)| (p.clone(), e.last_used))
            .collect();
        candidates.sort_by_key(|(_, ts)| *ts);

        for (path, _) in candidates {
            if self.total_bytes <= self.max_bytes {
                return;
            }
            if let Some(removed) = self.entries.remove(&path) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.image.byte_size);
            }
        }

        // Second pass: if still over cap, downsample unfocused pinned images to their window size
        if self.total_bytes > self.max_bytes {
            let unfocused_paths: Vec<(PathBuf, (u32, u32))> = self
                .pinned_unfocused
                .iter()
                .map(|(p, dims)| (p.clone(), *dims))
                .collect();

            for (path, (win_w, win_h)) in unfocused_paths {
                if self.total_bytes <= self.max_bytes {
                    break;
                }
                if self.pinned_active.contains(&path) {
                    continue;
                }
                if let Some(entry) = self.entries.get_mut(&path) {
                    if !entry.is_downsampled_background
                        && !entry.image.is_animated()
                        && (entry.image.width > win_w || entry.image.height > win_h)
                        && win_w > 0
                        && win_h > 0
                    {
                        let scale = (win_w as f64 / entry.image.width as f64)
                            .min(win_h as f64 / entry.image.height as f64)
                            .min(1.0);
                        let dst_w = ((entry.image.width as f64 * scale).round() as u32).max(1);
                        let dst_h = ((entry.image.height as f64 * scale).round() as u32).max(1);
                        if let Some(resized) = resize_lanczos3(
                            &entry.image.frames[0].rgba,
                            entry.image.width,
                            entry.image.height,
                            dst_w,
                            dst_h,
                        ) {
                            let old_bytes = entry.image.byte_size;
                            let new_img = Arc::new(DecodedImage::from_single_rgba(dst_w, dst_h, resized));
                            let new_bytes = new_img.byte_size;
                            entry.image = new_img;
                            entry.is_downsampled_background = true;
                            self.total_bytes = self
                                .total_bytes
                                .saturating_sub(old_bytes)
                                .saturating_add(new_bytes);
                        }
                    }
                }
            }
        }
    }
}

struct DecodeJob {
    path: PathBuf,
    generation: u64,
    window_gen: Arc<AtomicU64>,
    is_urgent: bool,
}

/// Shared global bounded LRU image cache + multi-threaded async decoder pool.
pub struct GlobalImageCache {
    state: Arc<Mutex<CacheState>>,
    job_tx: Sender<DecodeJob>,
    notify_cb: Arc<dyn Fn(DecodeReady) + Send + Sync>,
}

impl GlobalImageCache {
    pub fn new(
        max_bytes: usize,
        max_animation_bytes: usize,
        on_ready: impl Fn(DecodeReady) + Send + Sync + 'static,
    ) -> Self {
        let state = Arc::new(Mutex::new(CacheState {
            entries: HashMap::new(),
            in_flight: HashSet::new(),
            total_bytes: 0,
            max_bytes,
            max_animation_bytes,
            tick: 0,
            pinned_active: HashSet::new(),
            pinned_unfocused: HashMap::new(),
        }));

        let (job_tx, job_rx): (Sender<DecodeJob>, Receiver<DecodeJob>) = unbounded();
        let notify_cb: Arc<dyn Fn(DecodeReady) + Send + Sync> = Arc::new(on_ready);

        let worker_count = thread::available_parallelism()
            .map(|n| n.get().clamp(2, 6))
            .unwrap_or(4);

        for idx in 0..worker_count {
            let rx = job_rx.clone();
            let state = Arc::clone(&state);
            let cb = Arc::clone(&notify_cb);
            let _ = thread::Builder::new()
                .name(format!("pp-decode-{idx}"))
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        // Cancel stale lookahead jobs when user stepped rapidly
                        if !job.is_urgent && job.window_gen.load(Ordering::Relaxed) != job.generation {
                            if let Ok(mut st) = state.lock() {
                                st.in_flight.remove(&job.path);
                            }
                            continue;
                        }

                        let max_anim = {
                            state
                                .lock()
                                .map(|st| st.max_animation_bytes)
                                .unwrap_or(128 * 1024 * 1024)
                        };

                        match decode_image_file(&job.path, max_anim) {
                            Ok(decoded) => {
                                let arc_img = Arc::new(decoded);
                                if let Ok(mut st) = state.lock() {
                                    st.in_flight.remove(&job.path);
                                    st.tick += 1;
                                    let ts = st.tick;
                                    if let Some(old) = st.entries.remove(&job.path) {
                                        st.total_bytes =
                                            st.total_bytes.saturating_sub(old.image.byte_size);
                                    }
                                    st.total_bytes = st.total_bytes.saturating_add(arc_img.byte_size);
                                    st.entries.insert(
                                        job.path.clone(),
                                        CacheEntry {
                                            image: arc_img,
                                            last_used: ts,
                                            is_downsampled_background: false,
                                        },
                                    );
                                    st.evict_if_needed();
                                }
                                cb(DecodeReady {
                                    path: job.path,
                                    generation: job.generation,
                                    error: None,
                                });
                            }
                            Err(err) => {
                                if let Ok(mut st) = state.lock() {
                                    st.in_flight.remove(&job.path);
                                }
                                cb(DecodeReady {
                                    path: job.path,
                                    generation: job.generation,
                                    error: Some(err),
                                });
                            }
                        }
                    }
                });
        }

        Self {
            state,
            job_tx,
            notify_cb,
        }
    }

    /// Returns cached full-res image if present, updating LRU timestamp.
    pub fn get(&self, path: &Path) -> Option<Arc<DecodedImage>> {
        let mut st = self.state.lock().ok()?;
        st.tick += 1;
        let ts = st.tick;
        let entry = st.entries.get_mut(path)?;
        entry.last_used = ts;
        Some(Arc::clone(&entry.image))
    }

    /// Returns true if the cached entry is a downsampled background copy that should be
    /// re-decoded at full resolution when focused/zoomed.
    pub fn needs_full_res(&self, path: &Path) -> bool {
        self.state
            .lock()
            .ok()
            .and_then(|st| st.entries.get(path).map(|e| e.is_downsampled_background))
            .unwrap_or(true)
    }

    /// Updates pinned paths across all open windows and enforces the global memory cap.
    pub fn update_pins(
        &self,
        active: HashSet<PathBuf>,
        unfocused: HashMap<PathBuf, (u32, u32)>,
    ) {
        if let Ok(mut st) = self.state.lock() {
            st.pinned_active = active;
            st.pinned_unfocused = unfocused;
            st.evict_if_needed();
        }
    }

    /// Schedules an image for asynchronous decoding if not already cached at full-res or in-flight.
    pub fn request_decode(
        &self,
        path: PathBuf,
        generation: u64,
        window_gen: Arc<AtomicU64>,
        is_urgent: bool,
    ) {
        let should_queue = if let Ok(mut st) = self.state.lock() {
            let already_full = st
                .entries
                .get(&path)
                .map(|e| !e.is_downsampled_background)
                .unwrap_or(false);
            if already_full {
                false
            } else if st.in_flight.contains(&path) {
                false
            } else {
                st.in_flight.insert(path.clone());
                true
            }
        } else {
            false
        };

        if should_queue {
            let _ = self.job_tx.send(DecodeJob {
                path,
                generation,
                window_gen,
                is_urgent,
            });
        } else if is_urgent {
            // Already cached; notify immediately
            (self.notify_cb)(DecodeReady {
                path,
                generation,
                error: None,
            });
        }
    }

    /// Current total decoded memory footprint in bytes.
    #[allow(dead_code)]
    pub fn total_bytes(&self) -> usize {
        self.state.lock().map(|st| st.total_bytes).unwrap_or(0)
    }
}
