mod native;

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::{
    collections::HashMap,
    env, fs,
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    time::timeout,
};

const WIDTH: usize = 720;
const HEIGHT: usize = 1280;
const BYTES: usize = WIDTH * HEIGHT * 3;

fn endpoint(ini: &str, serial: &str) -> Result<(u16, Option<String>)> {
    let values: HashMap<_, _> = ini
        .lines()
        .filter_map(|s| s.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    ensure!(
        values.get("avd.name") == Some(&"BC_PNL12A"),
        "Expected a dedicated BC_PNL12A AVD"
    );
    let console: u16 = values
        .get("port.serial")
        .context("Missing serial")?
        .parse()?;
    ensure!(serial == format!("emulator-{console}"), "Unexpected serial");
    let port = values
        .get("grpc.port")
        .context("No gRPC endpoint")?
        .parse()?;
    Ok((
        port,
        values
            .get("grpc.token")
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string()),
    ))
}

enum Source {
    Native(Box<native::Native>),
    Expo(Child),
}
impl Source {
    async fn read(&mut self, frame: &mut [u8]) -> Result<()> {
        match self {
            Self::Native(n) => n.read(frame).await?,
            Self::Expo(child) => {
                child.stdout.as_mut().unwrap().read_exact(frame).await?;
            }
        }
        Ok(())
    }
    async fn tap(&mut self) -> Result<()> {
        match self {
            Self::Native(n) => {
                n.touch(1).await?;
                n.touch(0).await?;
            }
            Self::Expo(child) => child.stdin.as_mut().unwrap().write_all(b"T").await?,
        }
        Ok(())
    }
}

// Measure stable processes only. Include both ffmpeg processes and the Node session.
fn cpu(emulator: Pid) -> HashMap<Pid, u64> {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cpu(),
    );
    let root = Pid::from_u32(std::process::id());
    system
        .processes()
        .iter()
        .filter_map(|(&pid, p)| {
            let parent = p.parent();
            let grandparent = parent.and_then(|id| system.process(id)?.parent());
            (pid == emulator || pid == root || parent == Some(root) || grandparent == Some(root))
                .then_some((pid, p.accumulated_cpu_time()))
        })
        .collect()
}

fn decode(frame: &[u8]) -> Option<(u8, bool)> {
    let white = |x: usize, y: usize| frame[3 * (y * WIDTH + x)] > 127;
    let bar = |i: usize| white((2 * i + 1) * WIDTH / 20, HEIGHT / 4);
    if !bar(0) || bar(9) {
        return None;
    }
    let id = (0..8).fold(0, |v, i| v | ((bar(i + 1) as u8) << i));
    Some((id, white(WIDTH / 2, HEIGHT / 2)))
}

async fn measure(mode: &str, src: &mut Source, pid: Pid) -> Result<()> {
    let mut frame = vec![0; BYTES];
    src.read(&mut frame).await?;
    let warmup = Instant::now();
    while warmup.elapsed() < Duration::from_secs(3) {
        src.read(&mut frame).await?;
    }
    let before = cpu(pid);
    let start = Instant::now();
    let mut last = None;
    let mut frames = 0;
    let mut duplicates = 0;
    let mut latency = vec![];
    let mut pending = None;
    let mut next = Duration::from_millis(250);
    while start.elapsed() < Duration::from_secs(15) {
        src.read(&mut frame).await?;
        let (id, white) = decode(&frame).context("Fixture marker missing")?;
        let now = start.elapsed();
        if last == Some(id) {
            duplicates += 1;
            continue;
        }
        last = Some(id);
        frames += 1;
        if let Some((sent, old)) = pending {
            let elapsed: Duration = now - sent;
            if old != white {
                latency.push(elapsed.as_secs_f64() * 1000.);
                pending = None;
            } else {
                ensure!(elapsed < Duration::from_secs(2), "No touch response");
            }
        }
        if pending.is_none() && now >= next && now < Duration::from_millis(14500) {
            pending = Some((now, white));
            next = now + Duration::from_millis(750);
            src.tap().await?;
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let after = cpu(pid);
    ensure!(
        pending.is_none() && !latency.is_empty(),
        "Incomplete touch sample"
    );
    let mut client = 0.;
    let mut avd = None;
    let mut processes = 0;
    for (id, millis) in before {
        if let Some(end) = after.get(&id) {
            let pct = end.saturating_sub(millis) as f64 / (10. * secs);
            if id == pid {
                avd = Some(pct);
            } else {
                client += pct;
                processes += 1;
            }
        }
    }
    ensure!(mode != "expo" || processes >= 4, "Missing Expo CPU samples");
    println!(
        "{}",
        json!({"mode":mode,"seconds":secs,"fps":frames as f64/secs,"repeats":duplicates,"touch_ms":latency,"cpu":client,"emulator_cpu":avd,"processes":processes})
    );
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let [_, mode, serial, file]: [String; 4] =
        env::args().collect::<Vec<_>>().try_into().map_err(|_| {
            anyhow::anyhow!("Usage: pnl-12a-android native|expo emulator-N path/to/pid_N.ini")
        })?;
    let pid = Path::new(&file)
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("pid_"))
        .context("Expected pid_N.ini")?
        .trim_end_matches("_info")
        .parse()?;
    let (port, token) = endpoint(&fs::read_to_string(&file)?, &serial)?;
    let mut src = match mode.as_str() {
        "native" => Source::Native(Box::new(
            timeout(
                Duration::from_secs(10),
                native::Native::open(port, token.as_deref()),
            )
            .await??,
        )),
        "expo" => Source::Expo(
            Command::new("node")
                .args(["expo.mjs", &serial, &file])
                .stdout(Stdio::piped())
                .stdin(Stdio::piped())
                .kill_on_drop(true)
                .spawn()?,
        ),
        _ => bail!("Expected native or expo"),
    };
    let result = timeout(Duration::from_secs(40), measure(&mode, &mut src, pid)).await;
    if let Source::Expo(mut child) = src {
        drop(child.stdin.take());
        // Drain queued RGB frames so FFmpeg can flush before closing its pipe.
        let status = timeout(Duration::from_secs(5), async {
            tokio::io::copy(child.stdout.as_mut().unwrap(), &mut tokio::io::sink()).await?;
            child.wait().await
        })
        .await;
        result??;
        ensure!(status??.success(), "Expo session exited abnormally");
        return Ok(());
    }
    result?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_dedicated_device() {
        let ini = "avd.name=BC_PNL12A\nport.serial=5554\ngrpc.port=12345\n";
        assert_eq!(endpoint(ini, "emulator-5554").unwrap(), (12345, None));
        assert!(endpoint(ini, "emulator-5556").is_err());
        assert!(endpoint(&ini.replace("BC_PNL12A", "other"), "emulator-5554").is_err());
    }
    #[test]
    fn read_bars_and_touch() {
        let mut frame = vec![0; BYTES];
        assert_eq!(decode(&frame), None);
        for i in [0, 1, 8] {
            frame[3 * (HEIGHT / 4 * WIDTH + (2 * i + 1) * WIDTH / 20)] = 255;
        }
        assert_eq!(decode(&frame), Some((129, false)));
        frame[3 * (HEIGHT / 2 * WIDTH + WIDTH / 2)] = 239;
        assert_eq!(decode(&frame), Some((129, true)));
    }
}
