use super::*;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "bicktop-folder-service-{label}-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("create temp dir");
    path
}

fn wait_for_result(
    service: &FolderService,
    predicate: impl Fn(&FolderReadResult) -> bool,
) -> FolderReadResult {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        for result in service.poll_results() {
            if predicate(&result) {
                return result;
            }
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for folder result"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_until(description: &str, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if predicate() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {description}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn background_reads_are_deduplicated_until_revision_changes() {
    let root = temp_dir("dedupe");
    fs::write(root.join("alpha.txt"), b"alpha").expect("write file");
    let service = FolderService::new(HWND::default());
    let read = || FolderReadSpec {
        path: root.clone(),
        sort: TileSortMode::FolderNatural,
        revision: 1,
    };
    service.sync_desired([read()], []);
    let first = wait_for_result(&service, |result| result.revision == 1);
    assert_eq!(first.source, FolderReadSource::Requested);
    assert_eq!(first.snapshot.entries.len(), 1);

    for _ in 0..4 {
        service.sync_desired([read()], []);
    }
    thread::sleep(Duration::from_millis(150));
    assert!(service.poll_results().is_empty());

    service.sync_desired(
        [FolderReadSpec {
            path: root.clone(),
            sort: TileSortMode::FolderNatural,
            revision: 2,
        }],
        [],
    );
    let second = wait_for_result(&service, |result| result.revision == 2);
    assert_eq!(second.source, FolderReadSource::Requested);
    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn watch_change_is_debounced_and_returns_a_watch_result() {
    let root = temp_dir("watch");
    let service = FolderService::new(HWND::default());
    let spec = FolderReadSpec {
        path: root.clone(),
        sort: TileSortMode::NameNatural,
        revision: 1,
    };
    let watch = FolderWatchSpec {
        path: root.clone(),
        sort: TileSortMode::NameNatural,
    };
    service.sync_desired([spec], [watch]);
    let _initial = wait_for_result(&service, |result| result.revision == 1);
    wait_until("watch ready", || service.watch_ready_for_test(&root));

    let changed_at = Instant::now();
    fs::write(root.join("created.txt"), b"created").expect("write watched file");
    let changed = wait_for_result(&service, |result| result.source == FolderReadSource::Watch);
    assert!(changed_at.elapsed() >= Duration::from_millis(200));
    assert!(
        changed
            .snapshot
            .entries
            .iter()
            .any(|entry| entry.name == "created.txt")
    );
    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn missing_folder_reports_not_found_without_panicking() {
    let root = temp_dir("missing");
    let missing = root.join("does-not-exist");
    let service = FolderService::new(HWND::default());
    service.sync_desired(
        [FolderReadSpec {
            path: missing,
            sort: TileSortMode::FolderNatural,
            revision: 1,
        }],
        [],
    );
    let result = wait_for_result(&service, |result| result.revision == 1);
    assert_eq!(result.snapshot.issue, Some(FolderReadIssue::NotFound));
    drop(service);
    let _ = fs::remove_dir_all(root);
}
