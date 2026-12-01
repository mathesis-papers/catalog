use super::*;

#[test]
fn file_close_retains_flock_until_duplicate_description_is_released() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("control.lock");
    let owner = fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    owner.try_lock_exclusive().unwrap();
    let duplicate = owner.try_clone().unwrap();
    let contender = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    drop(owner);
    assert!(contender.try_lock_exclusive().is_err());
    FileExt::unlock(&duplicate).unwrap();
    contender.try_lock_exclusive().unwrap();
    // Closing the old description cannot unlock a new owner's description.
    drop(duplicate);
    let other = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    assert!(other.try_lock_exclusive().is_err());
}

#[test]
fn rehearsal_owner_release_does_not_wait_for_inherited_child_descriptor() {
    use std::{
        os::fd::{BorrowedFd, RawFd},
        os::unix::fs::MetadataExt,
        time::Instant,
    };
    const CHILD: &str = "MATHESIS_REHEARSAL_LOCK_CHILD";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = PathBuf::from(root);
        // Command deliberately carries the same open file description through
        // stdin. This controls the lifetime that can occur before child exec;
        // it does not assert that a particular production spawn caused it.
        let inherited: fs::File = unsafe { BorrowedFd::borrow_raw(0 as RawFd) }
            .try_clone_to_owned()
            .unwrap()
            .into();
        let original = fs::metadata(root.join("run.lock")).unwrap();
        let metadata = inherited.metadata().unwrap();
        assert_eq!(
            (metadata.dev(), metadata.ino()),
            (original.dev(), original.ino())
        );
        assert!(matches!(Rehearsal::open(&root), Err(Error::Conflict(_))));
        fs::write(root.join("child-ready"), b"ready").unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        while !root.join("child-release").exists() {
            assert!(
                Instant::now() < deadline,
                "bounded inherited-descriptor fixture timed out"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(inherited);
        return;
    }

    // Reap only this fixture child, including if a parent assertion fails.
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = self.0.kill();
            }
            let _ = self.0.wait();
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let mut owner = Rehearsal::open(temp.path()).unwrap();
    let checkpoint = run();
    let output_path = "outputs/original.bin";
    let event_path = "events/original.jsonl";
    let output = b" \nOriginal opaque output.\n ";
    let events = b"{\"type\":\"thread.started\",\"thread_id\":\"original-thread\"}\n";
    owner.preserve(&checkpoint, output_path, output).unwrap();
    owner.preserve(&checkpoint, event_path, events).unwrap();
    let checkpoint_path = temp
        .path()
        .join(format!("jobs/{}.json", s(&checkpoint["key"])));
    let checkpoint_bytes = fs::read(&checkpoint_path).unwrap();
    assert!(matches!(
        Rehearsal::open(temp.path()),
        Err(Error::Conflict(_))
    ));
    let mut child = Child(Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "paper_pipeline::tests::lock_tests::rehearsal_owner_release_does_not_wait_for_inherited_child_descriptor", "--nocapture"])
        .env(CHILD, temp.path())
        .stdin(Stdio::from(owner._lock.try_clone().unwrap()))
        .stdout(Stdio::null())
        .spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(8);
    while !temp.path().join("child-ready").exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "descriptor child exited before readiness"
        );
        assert!(
            Instant::now() < deadline,
            "bounded descriptor child readiness timed out"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(owner);
    let mut next = Rehearsal::open(temp.path()).unwrap();
    assert!(child.0.try_wait().unwrap().is_none());
    assert!(matches!(
        Rehearsal::open(temp.path()),
        Err(Error::Conflict(_))
    ));
    fs::write(temp.path().join("child-release"), b"release").unwrap();
    assert!(child
        .0
        .wait_timeout(Duration::from_secs(8))
        .unwrap()
        .expect("bounded child exit")
        .success());
    assert!(matches!(
        Rehearsal::open(temp.path()),
        Err(Error::Conflict(_))
    ));
    assert_eq!(fs::read(&checkpoint_path).unwrap(), checkpoint_bytes);
    assert_eq!(
        next.get(s(&checkpoint["key"])).unwrap().unwrap(),
        checkpoint
    );
    assert_eq!(next.bytes(output_path).unwrap().unwrap(), output);
    assert_eq!(next.bytes(event_path).unwrap().unwrap(), events);
    drop(next);
    assert!(Rehearsal::open(temp.path()).is_ok());
}
