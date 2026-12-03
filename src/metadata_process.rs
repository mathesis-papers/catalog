//! Bounded capture for the publisher's local, metadata-only template commands.
//! Rendering, runtime compilation, models and Lean do not use this boundary.
use crate::common::{Error, Result};
use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

const DEADLINE: Duration = Duration::from_secs(180);
const STDOUT_LIMIT: usize = 8 * 1024 * 1024;
const STDERR_LIMIT: usize = 256 * 1024;

struct Process {
    child: Child,
    cleaned: bool,
}

impl Process {
    fn cleanup(&mut self) -> io::Result<()> {
        if self.cleaned {
            return Ok(());
        }
        // Always kill the group, including after its leader exits. Descendants
        // may otherwise keep a captured pipe open, or survive a failed command.
        let killed = unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
        let error = (killed == -1).then(io::Error::last_os_error);
        // Also stop the direct child if it changed its own process group.
        self.child.kill()?;
        // Reap our direct child on every exit path, including capture failures.
        // wait() also returns the cached status if try_wait() already reaped it.
        let waited = self.child.wait_timeout(Duration::from_secs(5))?;
        self.cleaned = waited.is_some();
        if let Some(error) = error {
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error);
            }
        }
        waited.map(|_| ()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::TimedOut, "child did not exit after SIGKILL")
        })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !self.cleaned {
            unsafe {
                libc::kill(-(self.child.id() as i32), libc::SIGKILL);
            }
            let _ = self.child.kill();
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
        cleaned: false,
    };
    let result = (|| {
        let mut stdout = Capture::new(child.child.stdout.take().unwrap(), stdout_limit)?;
        let mut stderr = Capture::new(child.child.stderr.take().unwrap(), stderr_limit)?;
        let mut status = None;
        loop {
            stdout.drain("stdout", context)?;
            stderr.drain("stderr", context)?;
            if status.is_none() {
                status = child.child.try_wait()?;
            }
            if let Some(status) = status.filter(|_| stdout.eof && stderr.eof) {
                return Ok(Output {
                    status,
                    stdout: stdout.bytes,
                    stderr: stderr.bytes,
                });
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
    child
        .cleanup()
        .map_err(|error| Error::Command(format!("{context}: process cleanup failed: {error}")))?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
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
            let status = Command::new("ps")
                .args(["-o", "stat=", "-p", &pid.to_string()])
                .output()
                .unwrap();
            let status = String::from_utf8(status.stdout).unwrap();
            assert!(
                status.trim().is_empty() || status.trim().starts_with('Z'),
                "{name} {pid} remains running: {status}"
            );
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
        let started = Instant::now();
        let error = capture(
            &mut shell("sleep 30 & exit 0"),
            "fixture: inventory",
            Duration::from_millis(150),
            1024,
            1024,
        )
        .unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn both_capture_limits_fail_without_waiting_for_deadline() {
        for (script, stream) in [
            ("while :; do printf '0123456789'; done", "stdout"),
            ("while :; do printf '0123456789' >&2; done", "stderr"),
        ] {
            let started = Instant::now();
            let error = capture(
                &mut shell(script),
                "fixture: update",
                Duration::from_secs(5),
                1024,
                1024,
            )
            .unwrap_err();
            assert!(error
                .to_string()
                .contains(&format!("{stream} exceeds 1024 bytes")));
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }
}
