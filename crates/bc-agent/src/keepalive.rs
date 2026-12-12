//! Line-framed agent stdin. Every write reaching the child is one or more complete
//! lines, so a keepalive `\n` can never land inside a JSON-RPC message.
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    sync::{mpsc, watch},
};

pub(crate) const INTERVAL: Duration = Duration::from_millis(300);

/// Buffers until a newline, then hands whole lines to the single writer task.
pub(crate) struct LineWriter {
    pending: Vec<u8>,
    lines: mpsc::UnboundedSender<Vec<u8>>,
}

impl LineWriter {
    /// Returns the writer for the ACP transport and a handle for keepalives.
    pub(crate) fn spawn(
        mut stdin: Box<dyn AsyncWrite + Unpin + Send>,
    ) -> (Self, mpsc::UnboundedSender<Vec<u8>>) {
        let (lines, mut queue) = mpsc::unbounded_channel::<Vec<u8>>();
        tokio::spawn(async move {
            while let Some(line) = queue.recv().await {
                if stdin.write_all(&line).await.is_err() || stdin.flush().await.is_err() {
                    return;
                }
            }
        });
        (
            Self {
                pending: Vec::new(),
                lines: lines.clone(),
            },
            lines,
        )
    }
}

impl AsyncWrite for LineWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.pending.extend_from_slice(buf);
        if let Some(end) = self.pending.iter().rposition(|b| *b == b'\n') {
            let complete: Vec<u8> = self.pending.drain(..=end).collect();
            if self.lines.send(complete).is_err() {
                return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
            }
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// While `busy` is true, sends a blank line every `INTERVAL`. Ends with the writer.
pub(crate) async fn run<T>(
    lines: mpsc::UnboundedSender<Vec<u8>>,
    busy: watch::Receiver<Option<T>>,
) {
    let mut tick = tokio::time::interval(INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if lines.is_closed() {
            return;
        }
        if busy.borrow().is_some() && lines.send(b"\n".to_vec()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn keepalive_never_splits_a_message() {
        let (child, mut peer) = tokio::io::duplex(1 << 16);
        let (mut writer, lines) = LineWriter::spawn(Box::new(child));
        // A message written in fragments with a keepalive racing in between.
        writer.write_all(br#"{"jsonrpc":"2.0","#).await.unwrap();
        lines.send(b"\n".to_vec()).unwrap();
        writer.write_all(b"\"id\":1}\n{\"a\":").await.unwrap();
        lines.send(b"\n".to_vec()).unwrap();
        writer.write_all(b"2}\n").await.unwrap();
        drop((writer, lines));
        let mut out = String::new();
        peer.read_to_string(&mut out).await.unwrap();
        let messages: Vec<&str> = out.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(messages, [r#"{"jsonrpc":"2.0","id":1}"#, r#"{"a":2}"#]);
    }

    #[tokio::test(start_paused = true)]
    async fn keepalive_only_while_busy() {
        let (lines, mut queue) = mpsc::unbounded_channel();
        let (busy, rx) = watch::channel(None::<()>);
        let task = tokio::spawn(run(lines, rx));
        tokio::time::sleep(INTERVAL * 3).await;
        assert!(queue.try_recv().is_err(), "idle session must stay quiet");
        busy.send_replace(Some(()));
        tokio::time::sleep(INTERVAL * 2).await;
        assert_eq!(queue.recv().await.unwrap(), b"\n");
        task.abort();
    }
}
