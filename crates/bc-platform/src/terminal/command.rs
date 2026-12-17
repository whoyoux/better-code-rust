//! ACP needs raw output and an exit status, not a rendered PTY grid.
use crate::{ChildGuard, providers};
use process_wrap::tokio::CommandWrap;
use std::{
    io,
    path::Path,
    process::{ExitStatus, Stdio},
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    sync::watch,
};

#[derive(Default)]
struct Tail {
    bytes: std::collections::VecDeque<u8>,
    truncated: bool,
}

async fn drain(mut stream: impl AsyncRead + Unpin, tail: Arc<Mutex<Tail>>, limit: usize) {
    let mut buf = [0; 8192];
    while let Ok(n) = stream.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let mut out = tail.lock().unwrap();
        out.bytes.extend(&buf[..n]);
        let excess = out.bytes.len().saturating_sub(limit);
        if excess > 0 {
            out.truncated = true;
            out.bytes.drain(..excess);
        }
    }
}

pub struct Command {
    tail: Arc<Mutex<Tail>>,
    kill: watch::Sender<bool>,
    pub exit: watch::Receiver<Option<ExitStatus>>,
}

impl Command {
    pub fn start(
        cwd: &Path,
        program: &str,
        args: &[String],
        env: impl Iterator<Item = (String, String)>,
        limit: usize,
    ) -> io::Result<Self> {
        let mut cmd = CommandWrap::with_new(program, |cmd| {
            cmd.current_dir(cwd)
                .args(args)
                .envs(env)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        });
        providers::hidden(&mut cmd);
        let mut child = ChildGuard(cmd.spawn()?);
        let stdout = child.0.stdout().take().unwrap();
        let stderr = child.0.stderr().take().unwrap();
        let tail: Arc<Mutex<Tail>> = Arc::default();
        let (kill, mut stop) = watch::channel(false);
        let (done, exit) = watch::channel(None);
        let output = tail.clone();
        tokio::spawn(async move {
            let run = async {
                let (status, _, _) = tokio::join!(
                    child.0.wait(),
                    drain(stdout, output.clone(), limit),
                    drain(stderr, output, limit)
                );
                status
            };
            let status = tokio::select! {
                result = run => result,
                _ = stop.changed() => {
                    let _ = child.0.start_kill();
                    child.0.wait().await
                }
            };
            if let Ok(status) = status {
                done.send_replace(Some(status));
            }
        });
        Ok(Self { tail, kill, exit })
    }

    pub fn kill(&self) {
        self.kill.send_replace(true);
    }

    pub fn output(&self) -> (String, bool) {
        let mut out = self.tail.lock().unwrap();
        let truncated = out.truncated;
        let mut bytes: &[u8] = out.bytes.make_contiguous();
        if truncated {
            while bytes.first().is_some_and(|b| b & 0xc0 == 0x80) {
                bytes = &bytes[1..];
            }
        }
        (String::from_utf8_lossy(bytes).into_owned(), truncated)
    }
}
