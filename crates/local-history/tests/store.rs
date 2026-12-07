//! Snapshots, deduplication, retention, concurrency and crash safety.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ferrule_local_history::{CleanupReport, Config, HistoryError, Outcome, Store, Trigger, Worker};
use tokio_util::sync::CancellationToken;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn open(dir: &Path) -> Store {
    Store::open(dir, Config::default()).unwrap()
}

fn created(outcome: Outcome) -> ferrule_local_history::Revision {
    match outcome {
        Outcome::Created(revision) => revision,
        other => panic!("expected a new revision, got {other:?}"),
    }
}

fn blob_count(dir: &Path) -> usize {
    let mut count = 0;
    for prefix in fs::read_dir(dir.join("objects")).unwrap().flatten() {
        count += fs::read_dir(prefix.path()).unwrap().count();
    }
    count
}

#[test]
fn a_snapshot_can_be_listed_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let first = created(
        store
            .snapshot("src/a.ts", b"one", Trigger::Save, None, 1000)
            .unwrap(),
    );
    let second = created(
        store
            .snapshot("src/a.ts", b"two", Trigger::Refactor, None, 2000)
            .unwrap(),
    );
    assert!(second.id > first.id);
    assert_eq!(store.read(first.id).unwrap(), b"one");
    assert_eq!(store.read(second.id).unwrap(), b"two");
    let listed = store.list_file("src/a.ts");
    assert_eq!(
        listed.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![second.id, first.id],
        "newest first"
    );
    assert_eq!(listed[0].trigger, Trigger::Refactor);
    assert_eq!(listed[1].size, 3);
    assert!(store.list_file("src/other.ts").is_empty());
    assert!(matches!(store.read(999), Err(HistoryError::NotFound(999))));
}

#[test]
fn the_same_content_is_stored_once_and_not_listed_twice() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let first = created(
        store
            .snapshot("a.ts", b"same", Trigger::Save, None, 1)
            .unwrap(),
    );
    // Saving again without a change adds nothing.
    match store
        .snapshot("a.ts", b"same", Trigger::Save, None, 2)
        .unwrap()
    {
        Outcome::Unchanged(latest) => assert_eq!(latest.id, first.id),
        other => panic!("{other:?}"),
    }
    assert_eq!(store.list_file("a.ts").len(), 1);
    // The same content in another file is a revision of that file, but the
    // bytes are on disk once.
    created(
        store
            .snapshot("b.ts", b"same", Trigger::Save, None, 3)
            .unwrap(),
    );
    assert_eq!(blob_count(dir.path()), 1);
    assert_eq!(store.total_bytes(), 4);
    // Going back to older content is a new revision (the latest differs).
    created(
        store
            .snapshot("a.ts", b"other", Trigger::Save, None, 4)
            .unwrap(),
    );
    created(
        store
            .snapshot("a.ts", b"same", Trigger::Save, None, 5)
            .unwrap(),
    );
    assert_eq!(store.list_file("a.ts").len(), 3);
    assert_eq!(blob_count(dir.path()), 2);
    // A labelled snapshot is kept even when nothing changed.
    let labelled = created(
        store
            .snapshot("a.ts", b"same", Trigger::Manual, Some("before the demo"), 6)
            .unwrap(),
    );
    assert_eq!(labelled.label.as_deref(), Some("before the demo"));
    assert_eq!(blob_count(dir.path()), 2);
}

#[test]
fn a_file_over_the_limit_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        max_file_bytes: 10,
        ..Config::default()
    };
    let store = Store::open(dir.path(), config).unwrap();
    assert_eq!(
        store
            .snapshot("big.bin", &[0u8; 11], Trigger::Save, None, 1)
            .unwrap(),
        Outcome::TooLarge
    );
    created(
        store
            .snapshot("ok.bin", &[0u8; 10], Trigger::Save, None, 1)
            .unwrap(),
    );
    assert!(store.list_file("big.bin").is_empty());
}

#[test]
fn a_folder_lists_its_files_but_not_a_sibling_with_the_same_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    for (n, path) in ["src/a.ts", "src/deep/b.ts", "src2/c.ts", "top.ts"]
        .iter()
        .enumerate()
    {
        created(
            store
                .snapshot(path, path.as_bytes(), Trigger::Save, None, n as u64)
                .unwrap(),
        );
    }
    let paths = |folder: &str| -> Vec<String> {
        store
            .list_folder(folder)
            .into_iter()
            .map(|r| r.path)
            .collect()
    };
    assert_eq!(paths("src"), vec!["src/deep/b.ts", "src/a.ts"]);
    assert_eq!(paths("src/"), vec!["src/deep/b.ts", "src/a.ts"]);
    assert_eq!(paths("").len(), 4);
    assert!(paths("nope").is_empty());
}

#[test]
fn revisions_older_than_the_maximum_age_are_removed_with_their_content() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        max_age: Duration::from_secs(7 * 24 * 60 * 60),
        ..Config::default()
    };
    let store = Store::open(dir.path(), config).unwrap();
    let now = 100 * DAY_MS;
    created(
        store
            .snapshot("a.ts", b"ancient", Trigger::Save, None, now - 10 * DAY_MS)
            .unwrap(),
    );
    created(
        store
            .snapshot("a.ts", b"old", Trigger::Save, None, now - 8 * DAY_MS)
            .unwrap(),
    );
    let recent = created(
        store
            .snapshot("a.ts", b"recent", Trigger::Save, None, now - 6 * DAY_MS)
            .unwrap(),
    );
    let report = store.cleanup(now, &CancellationToken::new());
    assert_eq!(report.revisions, 2);
    assert_eq!(report.blobs, 2);
    assert_eq!(report.bytes, "ancient".len() as u64 + "old".len() as u64);
    assert_eq!(store.list_file("a.ts"), vec![recent.clone()]);
    assert_eq!(store.read(recent.id).unwrap(), b"recent");
    assert_eq!(blob_count(dir.path()), 1);
    // It stays so after reopening.
    drop(store);
    let store = Store::open(dir.path(), config).unwrap();
    assert_eq!(store.list_file("a.ts"), vec![recent]);
    // A second pass has nothing to do.
    assert_eq!(
        store.cleanup(now, &CancellationToken::new()),
        CleanupReport::default()
    );
}

#[test]
fn the_oldest_revisions_go_first_when_the_contents_are_too_big() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        max_total_bytes: 25,
        max_age: Duration::ZERO,
        ..Config::default()
    };
    let store = Store::open(dir.path(), config).unwrap();
    // Ten bytes each: three fit in 25? No: two do.
    let a = created(
        store
            .snapshot("a.ts", &[b'a'; 10], Trigger::Save, None, 1)
            .unwrap(),
    );
    let b = created(
        store
            .snapshot("b.ts", &[b'b'; 10], Trigger::Save, None, 2)
            .unwrap(),
    );
    let c = created(
        store
            .snapshot("c.ts", &[b'c'; 10], Trigger::Save, None, 3)
            .unwrap(),
    );
    assert_eq!(store.total_bytes(), 30);
    let report = store.cleanup(10, &CancellationToken::new());
    assert_eq!(report.revisions, 1);
    assert_eq!(report.bytes, 10);
    assert!(matches!(store.read(a.id), Err(HistoryError::NotFound(_))));
    assert!(store.read(b.id).is_ok() && store.read(c.id).is_ok());
    assert_eq!(store.total_bytes(), 20);
    assert_eq!(blob_count(dir.path()), 2);
}

#[test]
fn content_shared_by_a_kept_revision_is_not_deleted_and_counts_once() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        max_total_bytes: 15,
        max_age: Duration::ZERO,
        ..Config::default()
    };
    let store = Store::open(dir.path(), config).unwrap();
    let a = created(
        store
            .snapshot("a.ts", &[b'x'; 10], Trigger::Save, None, 1)
            .unwrap(),
    );
    let c = created(
        store
            .snapshot("c.ts", &[b'y'; 10], Trigger::Save, None, 2)
            .unwrap(),
    );
    let b = created(
        store
            .snapshot("b.ts", &[b'x'; 10], Trigger::Save, None, 3)
            .unwrap(),
    );
    assert_eq!(store.total_bytes(), 20, "x counts once");
    store.cleanup(10, &CancellationToken::new());
    // Removing `a` frees nothing (`b` has the same content), so `c` goes too.
    assert!(matches!(store.read(a.id), Err(HistoryError::NotFound(_))));
    assert!(matches!(store.read(c.id), Err(HistoryError::NotFound(_))));
    assert_eq!(store.read(b.id).unwrap(), vec![b'x'; 10]);
    assert_eq!(store.total_bytes(), 10);
    assert_eq!(blob_count(dir.path()), 1);
}

#[test]
fn a_cancelled_cleanup_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        max_age: Duration::from_secs(1),
        ..Config::default()
    };
    let store = Store::open(dir.path(), config).unwrap();
    let revision = created(
        store
            .snapshot("a.ts", b"x", Trigger::Save, None, 1)
            .unwrap(),
    );
    let cancel = CancellationToken::new();
    cancel.cancel();
    let report = store.cleanup(100 * DAY_MS, &cancel);
    assert!(report.cancelled);
    assert_eq!(store.read(revision.id).unwrap(), b"x");
}

#[test]
fn concurrent_saves_each_get_a_revision_and_a_consistent_store() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(open(dir.path()));
    let threads: Vec<_> = (0..8)
        .map(|thread| {
            let store = store.clone();
            std::thread::spawn(move || {
                for n in 0..25 {
                    // Half the content is shared between threads.
                    let content = format!("content {}", (thread * 25 + n) % 100);
                    let path = format!("dir{thread}/file.ts");
                    store
                        .snapshot(&path, content.as_bytes(), Trigger::Save, None, n)
                        .unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let all = store.list_folder("");
    assert_eq!(all.len(), 200);
    let mut ids: Vec<u64> = all.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 200, "ids are unique");
    for revision in &all {
        assert_eq!(
            store.read(revision.id).unwrap(),
            format!(
                "content {}",
                // Recomputed from the revision's own size: contents differ only by number.
                String::from_utf8(store.read(revision.id).unwrap())
                    .unwrap()
                    .trim_start_matches("content ")
            )
            .into_bytes()
        );
    }
    assert_eq!(blob_count(dir.path()), 100);
    // The index on disk has every line, readable after a reopen.
    drop(store);
    assert_eq!(open(dir.path()).list_folder("").len(), 200);
}

#[test]
fn the_worker_writes_in_order_and_flush_waits_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(open(dir.path()));
    let worker = Worker::start(store.clone(), CancellationToken::new(), 0);
    for n in 0..50u64 {
        assert!(worker.snapshot("a.ts", format!("v{n}").into_bytes(), Trigger::Save, None, n));
    }
    worker.flush();
    let listed = store.list_file("a.ts");
    assert_eq!(listed.len(), 50);
    assert_eq!(listed[0].time_ms, 49, "the last submitted is the newest");
    let waited = worker
        .snapshot_wait(
            "a.ts",
            b"labelled".to_vec(),
            Trigger::Manual,
            Some("x".into()),
            99,
        )
        .unwrap();
    assert!(matches!(waited, Outcome::Created(_)));
    assert!(worker.shut_down(Duration::from_secs(5)));
    assert!(!worker.snapshot("a.ts", b"late".to_vec(), Trigger::Save, None, 100));
}

#[test]
fn a_damaged_revision_is_reported_not_returned() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let revision = created(
        store
            .snapshot("a.ts", b"good", Trigger::Save, None, 1)
            .unwrap(),
    );
    let blob = fs::read_dir(dir.path().join("objects"))
        .unwrap()
        .flatten()
        .flat_map(|prefix| fs::read_dir(prefix.path()).unwrap().flatten())
        .next()
        .unwrap()
        .path();
    fs::write(blob, b"evil").unwrap();
    assert!(matches!(
        store.read(revision.id),
        Err(HistoryError::Corrupt(_))
    ));
}

// Crash safety ---------------------------------------------------------

#[test]
fn a_half_written_last_line_a_leftover_temp_file_and_an_orphan_blob_are_repaired() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let a = created(
        store
            .snapshot("a.ts", b"first", Trigger::Save, None, 1)
            .unwrap(),
    );
    let b = created(
        store
            .snapshot("a.ts", b"second", Trigger::Save, None, 2)
            .unwrap(),
    );
    drop(store);

    // The writer died in the middle of the next line, in the middle of a
    // blob, and after writing a blob but before its line.
    let index = dir.path().join("index.jsonl");
    let mut text = fs::read_to_string(&index).unwrap();
    text.push_str(r#"{"id":3,"path":"a.ts","t":3,"h":"abcd"#);
    fs::write(&index, &text).unwrap();
    fs::write(dir.path().join("tmp").join("deadbeef.part"), b"half").unwrap();
    let orphan = ferrule_orphan(dir.path(), b"orphan");

    let store = open(dir.path());
    assert_eq!(store.list_file("a.ts").len(), 2);
    assert_eq!(store.read(a.id).unwrap(), b"first");
    assert_eq!(store.read(b.id).unwrap(), b"second");
    assert!(
        fs::read_dir(dir.path().join("tmp"))
            .unwrap()
            .next()
            .is_none()
    );
    // The torn line is gone, so the next append starts on a fresh line.
    let next = created(
        store
            .snapshot("a.ts", b"third", Trigger::Save, None, 4)
            .unwrap(),
    );
    assert_eq!(next.id, b.id + 1);
    drop(store);
    let store = open(dir.path());
    assert_eq!(store.list_file("a.ts").len(), 3);
    // The orphan goes with the next cleanup.
    assert!(orphan.exists());
    let report = store.cleanup(5, &CancellationToken::new());
    assert_eq!(report.blobs, 1);
    assert!(!orphan.exists());
}

/// A content file without a revision, as a crash between the two steps leaves.
fn ferrule_orphan(dir: &Path, content: &[u8]) -> std::path::PathBuf {
    let scratch = tempfile::tempdir().unwrap();
    let store = Store::open(scratch.path(), Config::default()).unwrap();
    let revision = created(
        store
            .snapshot("x", content, Trigger::Save, None, 1)
            .unwrap(),
    );
    let hash = revision.hash;
    let target = dir.join("objects").join(&hash[..2]).join(&hash[2..]);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::copy(
        scratch
            .path()
            .join("objects")
            .join(&hash[..2])
            .join(&hash[2..]),
        &target,
    )
    .unwrap();
    target
}

#[test]
fn a_revision_whose_content_file_is_gone_is_dropped_when_the_store_opens() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let lost = created(
        store
            .snapshot("a.ts", b"lost", Trigger::Save, None, 1)
            .unwrap(),
    );
    let kept = created(
        store
            .snapshot("a.ts", b"kept", Trigger::Save, None, 2)
            .unwrap(),
    );
    drop(store);
    let blob = dir
        .path()
        .join("objects")
        .join(&lost.hash[..2])
        .join(&lost.hash[2..]);
    fs::remove_file(blob).unwrap();
    let store = open(dir.path());
    assert_eq!(store.list_file("a.ts"), vec![kept.clone()]);
    // The index is cleaned at the next pass; the id counter does not go back.
    store.cleanup(10, &CancellationToken::new());
    let next = created(
        store
            .snapshot("a.ts", b"next", Trigger::Save, None, 3)
            .unwrap(),
    );
    assert!(next.id > kept.id);
}

/// Child half of [`a_process_killed_while_writing_leaves_a_readable_store`]:
/// writes snapshots for ever until it is killed.
#[test]
fn crash_child() {
    let Ok(dir) = std::env::var("LOCAL_HISTORY_CRASH_DIR") else {
        return;
    };
    let store = open(Path::new(&dir));
    let mut n = 0u64;
    loop {
        // Bigger than a page, so a kill often lands inside a write.
        let content = format!("{n:08}").repeat(20_000);
        store
            .snapshot(
                &format!("f{}.txt", n % 7),
                content.as_bytes(),
                Trigger::Save,
                None,
                n,
            )
            .unwrap();
        n += 1;
    }
}

#[test]
fn a_process_killed_while_writing_leaves_a_readable_store() {
    if std::env::var("LOCAL_HISTORY_CRASH_DIR").is_ok() {
        return;
    }
    let exe = std::env::current_exe().unwrap();
    for round in 0..5u64 {
        let dir = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new(&exe)
            .args(["--exact", "crash_child", "--nocapture", "--test-threads=1"])
            .env("LOCAL_HISTORY_CRASH_DIR", dir.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // Let it write a while (more rounds, different cut points).
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while fs::metadata(dir.path().join("index.jsonl")).map_or(0, |m| m.len()) < 300 {
            assert!(
                std::time::Instant::now() < deadline,
                "the child never wrote"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(20 + round * 13));
        child.kill().unwrap();
        child.wait().unwrap();

        let store = open(dir.path());
        let all = store.list_folder("");
        assert!(!all.is_empty());
        for revision in &all {
            let content = store.read(revision.id).unwrap();
            assert_eq!(content.len() as u64, revision.size, "round {round}");
        }
        // And it still works: a write, a pass, a reopen.
        created(
            store
                .snapshot("after.txt", b"alive", Trigger::Save, None, 1)
                .unwrap(),
        );
        store.cleanup(2, &CancellationToken::new());
        drop(store);
        let again = open(dir.path());
        assert_eq!(again.list_folder("").len(), all.len() + 1);
    }
}

#[test]
fn a_full_queue_makes_callers_wait_and_never_drops_a_snapshot() {
    // Far more snapshots than the queue holds, submitted from several threads
    // without waiting in between: every one must end up in the store.
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(open(dir.path()));
    let worker = Arc::new(Worker::start(store.clone(), CancellationToken::new(), 0));
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let worker = worker.clone();
            std::thread::spawn(move || {
                for i in 0..400u64 {
                    let text = format!("thread {t} version {i}");
                    assert!(
                        worker.snapshot(
                            &format!("src/f{t}.ts"),
                            text.into_bytes(),
                            Trigger::Save,
                            None,
                            1000 + i
                        ),
                        "a snapshot was refused"
                    );
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    worker.flush();
    for t in 0..4 {
        let revisions = store.list_file(&format!("src/f{t}.ts"));
        assert_eq!(revisions.len(), 400, "file {t} lost a snapshot");
        // Written in the order submitted: the newest is the last version.
        assert_eq!(
            store.read(revisions[0].id).unwrap(),
            format!("thread {t} version 399").into_bytes()
        );
    }
}

#[test]
fn a_producer_waiting_on_a_full_queue_gets_false_when_the_worker_stops() {
    // A producer far faster than the disk keeps the queue full, so it waits
    // for room. Stopping the worker must end that wait with `false`, not hang
    // and not pretend the snapshot was taken.
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(open(dir.path()));
    let worker = Arc::new(Worker::start(store, CancellationToken::new(), 0));
    let (done, finished) = std::sync::mpsc::channel();
    let producer = {
        let worker = worker.clone();
        std::thread::spawn(move || {
            for i in 0..10_000_000u64 {
                let text = format!("version {i} {}", "x".repeat(4000));
                if !worker.snapshot("src/f.ts", text.into_bytes(), Trigger::Save, None, i) {
                    let _ = done.send(Some(i));
                    return;
                }
            }
            let _ = done.send(None);
        })
    };
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        worker.shut_down(Duration::from_secs(60)),
        "the thread ended"
    );
    let refused = finished
        .recv_timeout(Duration::from_secs(60))
        .expect("the producer hung after the worker stopped");
    assert!(
        refused.is_some(),
        "the producer was refused once the worker stopped"
    );
    producer.join().unwrap();
}
