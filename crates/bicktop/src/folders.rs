//! Background directory snapshots and lightweight filesystem change watches.
//!
//! The UI thread never scans a directory synchronously. It publishes a bounded
//! desired read/watch set, and background readers plus per-folder overlapped
//! `ReadDirectoryChangesW` watchers return snapshots through a bounded channel
//! followed by `PostMessageW`.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bicktop_core::{FolderReadIssue, FolderSnapshot, TileSortMode, read_folder_snapshot};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, HANDLE, HWND, LPARAM, WAIT_EVENT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    ReadDirectoryChangesW,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::PCWSTR;

pub const WM_APP_FOLDERS: u32 = WM_APP + 3;
pub const FOLDER_CHANGE_DEBOUNCE_MS: u64 = 250;
pub const FOLDER_OFFSCREEN_UNSUBSCRIBE_MS: u64 = 5_000;

const READER_WORKER_COUNT: usize = 2;
const READ_QUEUE_CAPACITY: usize = 64;
const EVENT_QUEUE_CAPACITY: usize = 256;
const COMPLETION_QUEUE_CAPACITY: usize = 128;
const WATCH_RETRY_BACKOFF_MS: u64 = 5_000;
const COORDINATOR_IDLE_POLL_MS: u64 = 100;
const DIRECTORY_NOTIFY_BUFFER_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FolderReadSpec {
    pub path: PathBuf,
    pub sort: TileSortMode,
    pub revision: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FolderWatchSpec {
    pub path: PathBuf,
    pub sort: TileSortMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FolderReadSource {
    Requested,
    Watch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FolderReadResult {
    pub path: PathBuf,
    pub sort: TileSortMode,
    pub revision: u64,
    pub source: FolderReadSource,
    pub snapshot: FolderSnapshot,
}

#[derive(Default)]
struct DesiredFolders {
    reads: Vec<FolderReadSpec>,
    watches: Vec<FolderWatchSpec>,
}

enum ServiceEvent {
    Wake,
    ReadFinished(ReadOutcome),
    WatchStarted {
        key: String,
        generation: u64,
    },
    WatchChanged {
        key: String,
        generation: u64,
    },
    WatchStopped {
        key: String,
        generation: u64,
        failed: bool,
    },
}

struct ReadJob {
    key: String,
    path: PathBuf,
    sort: TileSortMode,
    revision: u64,
    source: FolderReadSource,
}

struct ReadOutcome {
    key: String,
    path: PathBuf,
    sort: TileSortMode,
    revision: u64,
    source: FolderReadSource,
    snapshot: FolderSnapshot,
}

/// UI-thread handle for the background directory service.
pub struct FolderService {
    hwnd: Arc<AtomicIsize>,
    desired: Arc<Mutex<Option<DesiredFolders>>>,
    wake_tx: Option<SyncSender<ServiceEvent>>,
    completion_rx: Receiver<FolderReadResult>,
    coordinator: Option<JoinHandle<()>>,
    shutdown: Arc<AtomicBool>,
    #[cfg(test)]
    watch_ready: Arc<Mutex<HashSet<String>>>,
}

impl FolderService {
    #[must_use]
    pub fn new(hwnd: HWND) -> Self {
        let hwnd = Arc::new(AtomicIsize::new(hwnd.0 as isize));
        let desired = Arc::new(Mutex::new(Some(DesiredFolders::default())));
        let shutdown = Arc::new(AtomicBool::new(false));
        let watch_ready = Arc::new(Mutex::new(HashSet::new()));
        let (event_tx, event_rx) = mpsc::sync_channel(EVENT_QUEUE_CAPACITY);
        let (completion_tx, completion_rx) = mpsc::sync_channel(COMPLETION_QUEUE_CAPACITY);

        let coordinator = Coordinator {
            hwnd: Arc::clone(&hwnd),
            desired: Arc::clone(&desired),
            shutdown: Arc::clone(&shutdown),
            events: event_rx,
            event_tx: event_tx.clone(),
            completion_tx,
            reads: HashMap::new(),
            watches: HashMap::new(),
            known_reads: HashMap::new(),
            running: HashSet::new(),
            pending_watch: HashSet::new(),
            watch_runtimes: HashMap::new(),
            debounce_due: HashMap::new(),
            failed_watch_until: HashMap::new(),
            watch_ready: Arc::clone(&watch_ready),
            read_tx: None,
            read_workers: Vec::new(),
            next_watch_generation: 1,
        };
        let coordinator_handle = thread::Builder::new()
            .name("bicktop-folders".to_owned())
            .spawn(move || coordinator.run())
            .ok();

        Self {
            hwnd,
            desired,
            wake_tx: Some(event_tx),
            completion_rx,
            coordinator: coordinator_handle,
            shutdown,
            #[cfg(test)]
            watch_ready,
        }
    }

    pub fn set_hwnd(&self, hwnd: HWND) {
        self.hwnd.store(hwnd.0 as isize, Ordering::Release);
    }

    /// Replaces the latest desired set. Writes are coalesced, so repeated UI
    /// scroll or resize events cannot grow a work queue.
    pub fn sync_desired(
        &self,
        reads: impl IntoIterator<Item = FolderReadSpec>,
        watches: impl IntoIterator<Item = FolderWatchSpec>,
    ) {
        let desired = DesiredFolders {
            reads: reads.into_iter().collect(),
            watches: watches.into_iter().collect(),
        };
        if let Ok(mut slot) = self.desired.lock() {
            *slot = Some(desired);
        }
        self.wake();
    }

    /// Drains snapshots completed since the previous UI-thread poll.
    #[must_use]
    pub fn poll_results(&self) -> Vec<FolderReadResult> {
        let mut results = Vec::new();
        while let Ok(result) = self.completion_rx.try_recv() {
            results.push(result);
        }
        results
    }

    fn wake(&self) {
        if let Some(tx) = self.wake_tx.as_ref() {
            let _ = tx.try_send(ServiceEvent::Wake);
        }
    }

    #[cfg(test)]
    fn watch_ready_for_test(&self, path: &Path) -> bool {
        self.watch_ready
            .lock()
            .map(|ready| ready.contains(&folder_key(path)))
            .unwrap_or(false)
    }
}

impl Drop for FolderService {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.wake();
        self.wake_tx.take();
        if let Some(coordinator) = self.coordinator.take() {
            let _ = coordinator.join();
        }
    }
}

struct WatchRuntime {
    generation: u64,
    stop: Arc<WatchStopSignal>,
    handle: JoinHandle<bool>,
    unseen_since: Option<Instant>,
    stopping: bool,
}

struct Coordinator {
    hwnd: Arc<AtomicIsize>,
    desired: Arc<Mutex<Option<DesiredFolders>>>,
    shutdown: Arc<AtomicBool>,
    events: Receiver<ServiceEvent>,
    event_tx: SyncSender<ServiceEvent>,
    completion_tx: SyncSender<FolderReadResult>,
    reads: HashMap<String, FolderReadSpec>,
    watches: HashMap<String, FolderWatchSpec>,
    known_reads: HashMap<String, (TileSortMode, u64)>,
    running: HashSet<String>,
    pending_watch: HashSet<String>,
    watch_runtimes: HashMap<String, WatchRuntime>,
    debounce_due: HashMap<String, Instant>,
    failed_watch_until: HashMap<String, Instant>,
    watch_ready: Arc<Mutex<HashSet<String>>>,
    read_tx: Option<SyncSender<ReadJob>>,
    read_workers: Vec<JoinHandle<()>>,
    next_watch_generation: u64,
}

mod coordinator;

struct WatchStopSignal {
    handle: HANDLE,
}

// SAFETY: Windows event handles may be waited on and signaled from another
// thread; the signal object never exposes the raw handle for closing twice.
unsafe impl Send for WatchStopSignal {}

// SAFETY: `SetEvent` is thread-safe, and Drop only runs after all Arc owners exit.
unsafe impl Sync for WatchStopSignal {}

impl WatchStopSignal {
    fn new() -> Option<Self> {
        // SAFETY: A manual-reset, unnamed event needs no pointer inputs.
        let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?;
        Some(Self { handle })
    }

    fn signal(&self) {
        // SAFETY: The event handle is owned by this live signal object.
        let _ = unsafe { SetEvent(self.handle) };
    }
}

impl Drop for WatchStopSignal {
    fn drop(&mut self) {
        // SAFETY: This object exclusively owns the event handle.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

struct OwnedKernelHandle(HANDLE);

impl Drop for OwnedKernelHandle {
    fn drop(&mut self) {
        // SAFETY: The wrapper exclusively owns this live kernel handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[repr(align(4))]
struct NotifyBuffer([u8; DIRECTORY_NOTIFY_BUFFER_BYTES]);

fn reader_worker_loop(
    requests: &Mutex<Receiver<ReadJob>>,
    events: &SyncSender<ServiceEvent>,
    shutdown: &AtomicBool,
) {
    loop {
        let job = match requests.lock() {
            Ok(receiver) => receiver.recv(),
            Err(_) => break,
        };
        let Ok(job) = job else {
            break;
        };
        let snapshot = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            read_folder_snapshot(&job.path, job.sort)
        }))
        .unwrap_or_else(|_| FolderSnapshot {
            path: job.path.clone(),
            entries: Vec::new(),
            total_hint: 0,
            plus_count: 0,
            issue: Some(FolderReadIssue::Io("后台目录读取线程异常".to_owned())),
        });
        let mut event = ServiceEvent::ReadFinished(ReadOutcome {
            key: job.key,
            path: job.path,
            sort: job.sort,
            revision: job.revision,
            source: job.source,
            snapshot,
        });
        loop {
            if shutdown.load(Ordering::Acquire) {
                return;
            }
            match events.try_send(event) {
                Ok(()) => break,
                Err(TrySendError::Full(returned)) => {
                    event = returned;
                    thread::sleep(Duration::from_millis(1));
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

fn watch_worker_loop(
    key: String,
    generation: u64,
    path: &Path,
    stop: Arc<WatchStopSignal>,
    events: &SyncSender<ServiceEvent>,
) -> bool {
    let failed = run_watch_loop(&key, generation, path, &stop, events);
    let _ = events.try_send(ServiceEvent::WatchStopped {
        key,
        generation,
        failed,
    });
    failed
}

fn run_watch_loop(
    key: &str,
    generation: u64,
    path: &Path,
    stop: &WatchStopSignal,
    events: &SyncSender<ServiceEvent>,
) -> bool {
    use std::os::windows::ffi::OsStrExt;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let share_mode = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED;
    // SAFETY: `wide` is a live NUL-terminated path and all optional pointer
    // arguments are intentionally absent for this directory handle.
    let directory = match unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            share_mode,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    } {
        Ok(handle) => OwnedKernelHandle(handle),
        Err(_) => return true,
    };
    // SAFETY: An unnamed auto-reset event needs no pointer inputs.
    let io_event = match unsafe { CreateEventW(None, false, false, PCWSTR::null()) } {
        Ok(handle) => OwnedKernelHandle(handle),
        Err(_) => return true,
    };
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_SIZE;
    let mut buffer = NotifyBuffer([0; DIRECTORY_NOTIFY_BUFFER_BYTES]);
    let mut announced = false;

    loop {
        // SAFETY: The event is owned by this thread and is not waited on now.
        let _ = unsafe { ResetEvent(io_event.0) };
        let mut overlapped = OVERLAPPED {
            hEvent: io_event.0,
            ..Default::default()
        };
        // SAFETY: The directory and event handles are live, the aligned buffer
        // remains on this stack frame until the overlapped I/O is collected,
        // and `overlapped` is passed exclusively to this operation.
        let read_result = unsafe {
            ReadDirectoryChangesW(
                directory.0,
                buffer.0.as_mut_ptr().cast::<c_void>(),
                u32::try_from(buffer.0.len()).unwrap_or(u32::MAX),
                false,
                filter,
                None,
                Some(&mut overlapped),
                None,
            )
        };
        match read_result {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {}
            Err(_) => return true,
        }
        if !announced {
            announced = true;
            let _ = events.try_send(ServiceEvent::WatchStarted {
                key: key.to_owned(),
                generation,
            });
        }

        // SAFETY: Both handles are live for this thread, and the slice remains
        // valid for the duration of the wait call.
        let wait = unsafe { WaitForMultipleObjects(&[stop.handle, io_event.0], false, INFINITE) };
        if wait == WAIT_OBJECT_0 {
            // SAFETY: The OVERLAPPED buffer is still live. Cancellation plus a
            // blocking completion query guarantees the kernel no longer owns it.
            unsafe {
                let _ = CancelIoEx(directory.0, Some(&overlapped));
                let mut transferred = 0_u32;
                let _ = GetOverlappedResult(directory.0, &overlapped, &mut transferred, true);
            }
            return false;
        }
        if wait != WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
            // SAFETY: Same lifetime guarantee as the stop path above.
            unsafe {
                let _ = CancelIoEx(directory.0, Some(&overlapped));
                let mut transferred = 0_u32;
                let _ = GetOverlappedResult(directory.0, &overlapped, &mut transferred, true);
            }
            return true;
        }
        let mut transferred = 0_u32;
        // SAFETY: The event signaled completion for this exact OVERLAPPED and
        // the handle remains live.
        if unsafe { GetOverlappedResult(directory.0, &overlapped, &mut transferred, false) }
            .is_err()
        {
            return true;
        }
        let _ = events.try_send(ServiceEvent::WatchChanged {
            key: key.to_owned(),
            generation,
        });
    }
}

fn notify_ui(hwnd: &AtomicIsize) {
    let raw = hwnd.load(Ordering::Acquire);
    if raw == 0 {
        return;
    }
    // SAFETY: HWND is only a numeric cross-thread handle here; PostMessageW is
    // explicitly permitted from worker threads and failure is harmless.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(raw as *mut c_void)),
            WM_APP_FOLDERS,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

fn folder_key(path: &Path) -> String {
    let mut key = path.to_string_lossy().replace('/', "\\");
    while key.len() > 3 && key.ends_with('\\') {
        key.pop();
    }
    key.to_lowercase()
}

#[cfg(test)]
mod tests;
