//! Bounded capture for the publisher's local, metadata-only template commands.
//! Rendering, runtime compilation, models and Lean do not use this boundary.
use crate::common::{Error, Result};
use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Child, Command, ExitStatus, Output, Stdio},
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

const DEADLINE: Duration = Duration::from_secs(180);
const CLEANUP_BUDGET: Duration = Duration::from_secs(5);
const STDOUT_LIMIT: usize = 8 * 1024 * 1024;
const STDERR_LIMIT: usize = 256 * 1024;

struct Process {
    child: Child,
    group_owned: bool,
    reaped: Option<ExitStatus>,
}

impl Process {
    fn exited(&self) -> io::Result<bool> {
        // Keep the leader waitable. Reaping it here could free its PID/PGID
        // before cleanup and let a later killpg target an unrelated process.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                self.child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.si_signo != 0)
    }

    #[cfg(target_os = "macos")]
    fn zombie_only_group(&self) -> bool {
        // Darwin can refuse killpg with EPERM when the only member is an
        // unreaped zombie. Accept that case only after checking the entire
        // group: two slots distinguish a sole leader from a truncated list.
        let mut members = [0 as libc::pid_t; 2];
        let count = unsafe {
            libc::proc_listpgrppids(
                self.child.id() as libc::pid_t,
                members.as_mut_ptr().cast(),
                std::mem::size_of_val(&members) as i32,
            )
        };
        count == 1 && members[0] == self.child.id() as libc::pid_t && self.exited().unwrap_or(false)
    }

    #[cfg(any(target_os = "macos", test))]
    fn await_terminal(&self, deadline: Instant) -> bool {
        loop {
            match self.exited() {
                Ok(true) => return true,
                Ok(false) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(1)));
        }
    }

    fn settled_zombie_only_group(&self, deadline: Instant) -> bool {
        #[cfg(target_os = "macos")]
        {
            // Closing an overflowing pipe can leave the leader dying before
            // WNOWAIT can observe it. Keep its PID reserved until exit settles,
            // then require the same complete sole-member proof before reaping.
            self.await_terminal(deadline) && self.zombie_only_group()
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = deadline;
            false
        }
    }

    fn cleanup(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.reaped {
            return Ok(status);
        }
        let deadline = Instant::now() + CLEANUP_BUDGET;
        // Always kill the group, including after its leader exits. Descendants
        // may otherwise keep a captured pipe open, or survive a failed command.
        let group_error = if self.group_owned {
            let killed = unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
            (killed == -1).then(io::Error::last_os_error)
        } else {
            None
        };
        // Also stop the direct child if it changed its own process group.
        let child_error = if self.exited().unwrap_or(false) {
            None
        } else {
            self.child.kill().err()
        };
        let group_error = group_error.filter(|error| {
            error.raw_os_error() != Some(libc::EPERM) || !self.settled_zombie_only_group(deadline)
        });
        // No path may signal this PGID after the following reap attempt,
        // including Drop following a signalling error or wait failure.
        self.group_owned = false;
        // Reap our direct child on every exit path, including capture failures.
        let waited = self
            .child
            .wait_timeout(deadline.saturating_duration_since(Instant::now()))?;
        self.reaped = waited;
        if let Some(error) = group_error {
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(io::Error::new(
                    error.kind(),
                    format!("process-group signal failed: {error}"),
                ));
            }
        }
        // The child may exit between the observation and redundant signal
        // (for example when closing an overflowing pipe delivers SIGPIPE).
        // A completed reap proves it is gone even if that signal was refused.
        waited.ok_or_else(|| {
            if let Some(error) = child_error {
                io::Error::new(
                    error.kind(),
                    format!(
                        "direct-child signal failed: {error}; child did not exit after SIGKILL"
                    ),
                )
            } else {
                io::Error::new(io::ErrorKind::TimedOut, "child did not exit after SIGKILL")
            }
        })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.group_owned {
            let _ = self.cleanup();
        } else if self.reaped.is_none() {
            let _ = self.child.try_wait();
        }
    }
}

struct Capture<R> {
    pipe: R,
    bytes: Vec<u8>,
    eof: bool,
    limit: usize,
}

impl<R: Read + AsRawFd> Capture<R> {
    fn new(pipe: R, limit: usize) -> io::Result<Self> {
        let fd = pipe.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            pipe,
            bytes: Vec::new(),
            eof: false,
            limit,
        })
    }

    fn drain(&mut self, stream: &str, context: &str) -> Result<()> {
        // A continuously writing child must not starve the other stream, its
        // status check or the deadline. Each pass reads at most 128 KiB.
        let mut buffer = [0; 8192];
        for _ in 0..16 {
            if self.eof {
                break;
            }
            match self.pipe.read(&mut buffer) {
                Ok(0) => self.eof = true,
                Ok(n) => {
                    if self.bytes.len() + n > self.limit {
                        return Err(Error::Command(format!(
                            "{context}: {stream} exceeds {} bytes; no transaction applied",
                            self.limit
                        )));
                    }
                    self.bytes.extend_from_slice(&buffer[..n]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(Error::Command(format!("{context}: {stream}: {error}"))),
            }
        }
        Ok(())
    }

    fn poll(&self) -> libc::pollfd {
        libc::pollfd {
            fd: if self.eof { -1 } else { self.pipe.as_raw_fd() },
            events: libc::POLLIN,
            revents: 0,
        }
    }
}

pub(crate) fn output(command: &mut Command, context: &str) -> Result<Output> {
    capture(command, context, DEADLINE, STDOUT_LIMIT, STDERR_LIMIT)
}

fn capture(
    command: &mut Command,
    context: &str,
    deadline: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Output> {
    let started = Instant::now();
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| Error::Command(format!("{context}: could not start: {error}")))?;
    let mut child = Process {
        child,
        group_owned: true,
        reaped: None,
    };
    let result = (|| {
        let mut stdout = Capture::new(child.child.stdout.take().unwrap(), stdout_limit)?;
        let mut stderr = Capture::new(child.child.stderr.take().unwrap(), stderr_limit)?;
        loop {
            stdout.drain("stdout", context)?;
            stderr.drain("stderr", context)?;
            if stdout.eof && stderr.eof && child.exited()? {
                return Ok((stdout.bytes, stderr.bytes));
            }
            let Some(remaining) = deadline.checked_sub(started.elapsed()) else {
                return Err(Error::Command(format!(
                    "{context}: timed out after {} seconds; no transaction applied",
                    deadline.as_secs_f64()
                )));
            };
            let mut pipes = [stdout.poll(), stderr.poll()];
            let millis = remaining.as_millis().clamp(1, 50) as i32;
            if unsafe { libc::poll(pipes.as_mut_ptr(), pipes.len() as _, millis) } == -1 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(Error::Command(format!(
                        "{context}: capture failed: {error}"
                    )));
                }
            }
        }
    })();
    let status = child
        .cleanup()
        .map_err(|error| Error::Command(format!("{context}: process cleanup failed: {error}")))?;
    result.map(|(stdout, stderr)| Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn assert_stopped(pid: i32, name: &str) {
        let started = Instant::now();
        loop {
            let status = Command::new("ps")
                .args(["-o", "stat=", "-p", &pid.to_string()])
                .output()
                .unwrap();
            let status = String::from_utf8(status.stdout).unwrap();
            if status.trim().is_empty() || status.trim().starts_with('Z') {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "{name} {pid} remains running: {status}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn terminal_wait_is_bounded_and_does_not_reap_a_delayed_exit() {
        let mut child = shell("read gate; exit 7")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut process = Process {
            child,
            group_owned: true,
            reaped: None,
        };
        let started = Instant::now();
        assert!(!process.await_terminal(started + Duration::from_millis(20)));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(
            !process.exited().unwrap(),
            "the unreleased input still owns a live leader"
        );

        let started = Instant::now();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            input.write_all(b"go\n").unwrap();
        });
        assert!(process.await_terminal(started + Duration::from_secs(1)));
        writer.join().unwrap();
        assert!(started.elapsed() >= Duration::from_millis(20));
        assert!(process.group_owned && process.reaped.is_none());
        assert!(
            process.exited().unwrap(),
            "terminal observation leaves the leader waitable"
        );
        assert_eq!(process.cleanup().unwrap().code(), Some(7));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn deferred_darwin_proof_requires_terminal_leader_and_complete_sole_membership() {
        for (script, has_descendant) in [
            ("read gate; exit 7", false),
            ("read gate; sleep 30 & echo $! > descendant; exit 7", true),
        ] {
            let root = tempfile::tempdir().unwrap();
            let mut child = shell(script)
                .current_dir(root.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .unwrap();
            let mut input = child.stdin.take().unwrap();
            let mut process = Process {
                child,
                group_owned: true,
                reaped: None,
            };
            assert!(!process.exited().unwrap());
            let writer = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                input.write_all(b"go\n").unwrap();
            });
            assert_eq!(
                process.settled_zombie_only_group(Instant::now() + Duration::from_secs(1)),
                !has_descendant
            );
            writer.join().unwrap();
            assert!(process.group_owned && process.reaped.is_none());
            assert!(process.exited().unwrap());
            assert_eq!(process.cleanup().unwrap().code(), Some(7));
            if has_descendant {
                let pid = fs::read_to_string(root.path().join("descendant"))
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                assert_stopped(pid, "deferred proof's live descendant");
            }
        }
    }

    #[test]
    fn exit_observation_keeps_leader_owned_until_group_cleanup_and_single_reap() {
        let child = shell("exit 7")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut process = Process {
            child,
            group_owned: true,
            reaped: None,
        };
        let started = Instant::now();
        while !process.exited().unwrap() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        // A second WNOWAIT observation must still find the leader. Its PID
        // remains allocated while cleanup owns and signals the process group.
        assert!(process.exited().unwrap());
        assert!(process.group_owned);
        assert!(process.reaped.is_none());
        assert_eq!(process.cleanup().unwrap().code(), Some(7));
        assert!(!process.group_owned);
        assert!(process.reaped.is_some());
        // Repeated cleanup returns the saved status without another killpg.
        assert_eq!(process.cleanup().unwrap().code(), Some(7));
        assert_eq!(
            unsafe { libc::waitpid(pid as i32, std::ptr::null_mut(), libc::WNOHANG) },
            -1
        );
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn darwin_zombie_only_exception_refuses_an_exited_leader_with_a_descendant() {
        for (script, sole_leader) in [
            ("exit 7", true),
            ("sleep 30 & echo $! > descendant; exit 7", false),
        ] {
            let root = tempfile::tempdir().unwrap();
            let child = shell(script)
                .current_dir(root.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .unwrap();
            let mut process = Process {
                child,
                group_owned: true,
                reaped: None,
            };
            let started = Instant::now();
            while !process.exited().unwrap() {
                assert!(started.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(process.zombie_only_group(), sole_leader);
            assert_eq!(process.cleanup().unwrap().code(), Some(7));
            if !sole_leader {
                let pid = fs::read_to_string(root.path().join("descendant"))
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                assert_stopped(pid, "exited leader's descendant");
            }
        }
    }

    #[test]
    fn preserves_success_bytes_cwd_environment_and_nonzero_diagnostics() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("marker"), b"source\n").unwrap();
        for exit in [0, 7] {
            let output = output(
                shell("printf '%s\\000' \"$METADATA_VALUE\"; cat marker; printf 'diagnostic\\000' >&2; exit \"$1\"")
                    .arg("fixture")
                    .arg(exit.to_string())
                    .current_dir(root.path())
                    .env("METADATA_VALUE", "exact"),
                "fixture: inventory",
            );
            let output = output.unwrap();
            assert_eq!(output.status.code(), Some(exit));
            assert_eq!(output.stdout, b"exact\0source\n");
            assert_eq!(output.stderr, b"diagnostic\0");
        }
    }

    #[test]
    fn drains_both_streams_past_pipe_capacity_without_losing_bytes() {
        let output = output(
            &mut shell("i=0; while [ \"$i\" -lt 12000 ]; do printf abcdefgh; printf ijklmnop >&2; i=$((i+1)); done"),
            "fixture: inventory",
        ).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"abcdefgh".repeat(12000));
        assert_eq!(output.stderr, b"ijklmnop".repeat(12000));
    }

    #[test]
    fn hanging_child_and_descendant_are_terminated_and_child_reaped() {
        let root = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let error = capture(
            shell("trap '' TERM; echo $$ > parent; sleep 30 & echo $! > descendant; wait")
                .current_dir(root.path()),
            "fixture: ownership preview",
            Duration::from_millis(300),
            1024,
            1024,
        )
        .unwrap_err();
        assert!(error
            .to_string()
            .contains("fixture: ownership preview: timed out"));
        assert!(started.elapsed() < Duration::from_secs(5));
        for name in ["parent", "descendant"] {
            let pid: i32 = fs::read_to_string(root.path().join(name))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            assert_stopped(pid, name);
            if name == "parent" {
                assert_eq!(
                    unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) },
                    -1
                );
                assert_eq!(
                    io::Error::last_os_error().raw_os_error(),
                    Some(libc::ECHILD)
                );
            }
        }
    }

    #[test]
    fn exited_parent_cannot_leave_descendant_holding_capture_open() {
        let root = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let error = capture(
            shell("sleep 30 & echo $! > descendant; exit 0").current_dir(root.path()),
            "fixture: inventory",
            Duration::from_millis(150),
            1024,
            1024,
        )
        .unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid = fs::read_to_string(root.path().join("descendant"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert_stopped(pid, "pipe holder");
    }

    #[test]
    fn both_capture_limits_fail_without_waiting_for_deadline() {
        for (script, stream) in [
            ("while :; do printf '0123456789'; done", "stdout"),
            ("while :; do printf '0123456789' >&2; done", "stderr"),
        ] {
            // Closing an overflowing stream can make the child exit between
            // WNOWAIT observation and the redundant direct signal. Exercise
            // both stream races repeatedly, retaining the original cap error.
            for repetition in 0..8 {
                let started = Instant::now();
                let error = capture(
                    &mut shell(script),
                    "fixture: update",
                    Duration::from_secs(5),
                    1024,
                    1024,
                )
                .unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains(&format!("{stream} exceeds 1024 bytes")),
                    "{stream}, repetition {}: {error}",
                    repetition + 1
                );
                assert!(started.elapsed() < Duration::from_secs(5));
            }
        }
    }
}
