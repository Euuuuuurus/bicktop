use super::*;

impl Coordinator {
    pub(super) fn run(mut self) {
        self.start_readers();
        while !self.shutdown.load(Ordering::Acquire) {
            self.take_desired();
            self.housekeeping(Instant::now());
            let timeout = self.next_wait_duration(Instant::now());
            match self.events.recv_timeout(timeout) {
                Ok(event) => self.handle_event(event),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        self.shutdown_workers();
    }

    pub(super) fn start_readers(&mut self) {
        let (read_tx, read_rx) = mpsc::sync_channel(READ_QUEUE_CAPACITY);
        let read_rx = Arc::new(Mutex::new(read_rx));
        for index in 0..READER_WORKER_COUNT {
            let receiver = Arc::clone(&read_rx);
            let events = self.event_tx.clone();
            let shutdown = Arc::clone(&self.shutdown);
            if let Ok(worker) = thread::Builder::new()
                .name(format!("bicktop-folder-reader-{index}"))
                .spawn(move || reader_worker_loop(&receiver, &events, &shutdown))
            {
                self.read_workers.push(worker);
            }
        }
        self.read_tx = Some(read_tx);
    }

    pub(super) fn shutdown_workers(&mut self) {
        for runtime in self.watch_runtimes.values() {
            runtime.stop.signal();
        }
        self.read_tx.take();
        for worker in self.read_workers.drain(..) {
            let _ = worker.join();
        }
        let runtimes: Vec<(String, WatchRuntime)> = self.watch_runtimes.drain().collect();
        for (key, runtime) in runtimes {
            runtime.stop.signal();
            let _ = runtime.handle.join();
            self.remove_watch_ready(&key);
        }
    }

    pub(super) fn take_desired(&mut self) {
        let desired = self.desired.lock().ok().and_then(|mut slot| slot.take());
        if let Some(desired) = desired {
            self.apply_desired(desired, Instant::now());
        }
    }

    pub(super) fn apply_desired(&mut self, desired: DesiredFolders, now: Instant) {
        let previous_watches: HashSet<String> = self.watches.keys().cloned().collect();
        let mut next_reads = HashMap::new();
        for spec in desired.reads {
            let key = folder_key(&spec.path);
            if !key.is_empty() {
                next_reads.insert(key, spec);
            }
        }
        let mut next_watches = HashMap::new();
        for spec in desired.watches {
            let key = folder_key(&spec.path);
            if !key.is_empty() {
                next_watches.insert(key, spec);
            }
        }

        for key in next_watches.keys() {
            if !previous_watches.contains(key) {
                self.failed_watch_until.remove(key);
            }
            if let Some(runtime) = self.watch_runtimes.get_mut(key) {
                runtime.unseen_since = None;
            }
        }
        for (key, runtime) in &mut self.watch_runtimes {
            if !next_watches.contains_key(key) && runtime.unseen_since.is_none() {
                runtime.unseen_since = Some(now);
            }
        }
        let failed_keys: Vec<String> = self.failed_watch_until.keys().cloned().collect();
        for key in failed_keys {
            if !next_watches.contains_key(&key) {
                self.failed_watch_until.remove(&key);
            }
        }
        self.reads = next_reads;
        self.watches = next_watches;
    }

    pub(super) fn handle_event(&mut self, event: ServiceEvent) {
        match event {
            ServiceEvent::Wake => {}
            ServiceEvent::ReadFinished(outcome) => {
                self.running.remove(&outcome.key);
                let result = FolderReadResult {
                    path: outcome.path,
                    sort: outcome.sort,
                    revision: outcome.revision,
                    source: outcome.source,
                    snapshot: outcome.snapshot,
                };
                if self.completion_tx.try_send(result).is_err() {
                    self.known_reads.remove(&outcome.key);
                } else {
                    notify_ui(&self.hwnd);
                }
            }
            ServiceEvent::WatchStarted { key, generation } => {
                if self.watch_generation(&key) == Some(generation)
                    && let Ok(mut ready) = self.watch_ready.lock()
                {
                    ready.insert(key);
                }
            }
            ServiceEvent::WatchChanged { key, generation } => {
                if self.watch_generation(&key) == Some(generation)
                    && !self
                        .watch_runtimes
                        .get(&key)
                        .is_some_and(|runtime| runtime.stopping)
                {
                    self.debounce_due.insert(
                        key,
                        Instant::now() + Duration::from_millis(FOLDER_CHANGE_DEBOUNCE_MS),
                    );
                }
            }
            ServiceEvent::WatchStopped {
                key,
                generation,
                failed,
            } => self.finish_watch(&key, generation, failed),
        }
    }

    pub(super) fn watch_generation(&self, key: &str) -> Option<u64> {
        self.watch_runtimes
            .get(key)
            .map(|runtime| runtime.generation)
    }

    pub(super) fn finish_watch(&mut self, key: &str, generation: u64, event_failed: bool) {
        if self.watch_generation(key) != Some(generation) {
            return;
        }
        if let Some(runtime) = self.watch_runtimes.remove(key) {
            let join_failed = runtime.handle.join().unwrap_or(true);
            self.remove_watch_ready(key);
            if (event_failed || join_failed) && self.watches.contains_key(key) {
                self.failed_watch_until.insert(
                    key.to_owned(),
                    Instant::now() + Duration::from_millis(WATCH_RETRY_BACKOFF_MS),
                );
            }
        }
    }

    pub(super) fn remove_watch_ready(&self, key: &str) {
        if let Ok(mut ready) = self.watch_ready.lock() {
            ready.remove(key);
        }
    }

    pub(super) fn housekeeping(&mut self, now: Instant) {
        self.reap_finished_watches(now);
        self.stop_expired_watches(now);
        self.start_desired_watches(now);
        self.dispatch_due_watch_reads(now);
        self.dispatch_pending_watch_reads();
        self.dispatch_desired_reads();
    }

    pub(super) fn next_wait_duration(&self, now: Instant) -> Duration {
        let mut next = now + Duration::from_millis(COORDINATOR_IDLE_POLL_MS);
        for due in self
            .debounce_due
            .values()
            .chain(self.failed_watch_until.values())
        {
            next = next.min(*due);
        }
        for runtime in self.watch_runtimes.values() {
            if let Some(unseen_since) = runtime.unseen_since {
                next =
                    next.min(unseen_since + Duration::from_millis(FOLDER_OFFSCREEN_UNSUBSCRIBE_MS));
            }
        }
        next.saturating_duration_since(now)
            .max(Duration::from_millis(1))
    }

    pub(super) fn reap_finished_watches(&mut self, _now: Instant) {
        let mut finished: Vec<(String, u64)> = self
            .watch_runtimes
            .iter()
            .filter_map(|(key, runtime)| {
                runtime
                    .handle
                    .is_finished()
                    .then_some((key.clone(), runtime.generation))
            })
            .collect();
        finished.sort();
        for (key, generation) in finished {
            self.finish_watch(&key, generation, false);
        }
    }

    pub(super) fn stop_expired_watches(&mut self, now: Instant) {
        let grace = Duration::from_millis(FOLDER_OFFSCREEN_UNSUBSCRIBE_MS);
        for runtime in self.watch_runtimes.values_mut() {
            if !runtime.stopping
                && runtime.unseen_since.is_some_and(|unseen_since| {
                    now.saturating_duration_since(unseen_since) >= grace
                })
            {
                runtime.stopping = true;
                runtime.stop.signal();
            }
        }
    }

    pub(super) fn start_desired_watches(&mut self, now: Instant) {
        let mut keys: Vec<String> = self.watches.keys().cloned().collect();
        keys.sort();
        for key in keys {
            if self.watch_runtimes.contains_key(&key)
                || self
                    .failed_watch_until
                    .get(&key)
                    .is_some_and(|until| *until > now)
            {
                continue;
            }
            let Some(spec) = self.watches.get(&key).cloned() else {
                continue;
            };
            let Some(stop) = WatchStopSignal::new() else {
                self.failed_watch_until
                    .insert(key, now + Duration::from_millis(WATCH_RETRY_BACKOFF_MS));
                continue;
            };
            let stop = Arc::new(stop);
            let generation = self.next_watch_generation;
            self.next_watch_generation = self.next_watch_generation.wrapping_add(1).max(1);
            let worker_key = key.clone();
            let worker_stop = Arc::clone(&stop);
            let events = self.event_tx.clone();
            let handle = thread::Builder::new()
                .name(format!("bicktop-folder-watch-{generation}"))
                .spawn(move || {
                    watch_worker_loop(worker_key, generation, &spec.path, worker_stop, &events)
                });
            match handle {
                Ok(handle) => {
                    self.watch_runtimes.insert(
                        key,
                        WatchRuntime {
                            generation,
                            stop,
                            handle,
                            unseen_since: None,
                            stopping: false,
                        },
                    );
                }
                Err(_) => {
                    self.failed_watch_until
                        .insert(key, now + Duration::from_millis(WATCH_RETRY_BACKOFF_MS));
                }
            }
        }
    }

    pub(super) fn dispatch_due_watch_reads(&mut self, now: Instant) {
        let mut due: Vec<String> = self
            .debounce_due
            .iter()
            .filter_map(|(key, deadline)| (*deadline <= now).then_some(key.clone()))
            .collect();
        due.sort();
        for key in due {
            self.debounce_due.remove(&key);
            let Some(spec) = self.reads.get(&key).cloned() else {
                continue;
            };
            self.dispatch_read(&key, &spec, FolderReadSource::Watch, true);
        }
    }

    pub(super) fn dispatch_pending_watch_reads(&mut self) {
        let mut pending: Vec<String> = self.pending_watch.iter().cloned().collect();
        pending.sort();
        for key in pending {
            if self.running.contains(&key) {
                continue;
            }
            let Some(spec) = self.reads.get(&key).cloned() else {
                self.pending_watch.remove(&key);
                continue;
            };
            self.dispatch_read(&key, &spec, FolderReadSource::Watch, true);
        }
    }

    pub(super) fn dispatch_desired_reads(&mut self) {
        let mut keys: Vec<String> = self.reads.keys().cloned().collect();
        keys.sort();
        for key in keys {
            let Some(spec) = self.reads.get(&key).cloned() else {
                continue;
            };
            self.dispatch_read(&key, &spec, FolderReadSource::Requested, false);
        }
    }

    pub(super) fn dispatch_read(
        &mut self,
        key: &str,
        spec: &FolderReadSpec,
        source: FolderReadSource,
        forced: bool,
    ) {
        let fingerprint = (spec.sort, spec.revision);
        if forced {
            if self.running.contains(key) {
                self.pending_watch.insert(key.to_owned());
                return;
            }
        } else if self.running.contains(key)
            || self
                .known_reads
                .get(key)
                .is_some_and(|known| *known == fingerprint)
        {
            return;
        }
        let Some(tx) = self.read_tx.as_ref() else {
            return;
        };
        let job = ReadJob {
            key: key.to_owned(),
            path: spec.path.clone(),
            sort: spec.sort,
            revision: spec.revision,
            source,
        };
        if tx.try_send(job).is_ok() {
            self.running.insert(key.to_owned());
            self.known_reads.insert(key.to_owned(), fingerprint);
            if forced {
                self.pending_watch.remove(key);
            }
        } else if forced {
            self.pending_watch.insert(key.to_owned());
        }
    }
}
