// Alternate idle, native and Expo trials and print one JSON line for each.
// Usage: node bench.cjs [rounds]. Environment: see ../pnl-12a-ios.md.
const { execFileSync, spawn } = require("node:child_process");
const { createInterface } = require("node:readline");
const os = require("node:os");
const { viewer } = require("./viewer.cjs");

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const run = (command, ...args) => execFileSync(command, args, { encoding: "utf8", maxBuffer: 1 << 26 });

// Busy time of every core in milliseconds.
const busy = () => os.cpus().reduce((sum, { times }) => sum + times.user + times.sys + times.nice, 0);

// CPU time by process, grouped by the role that matters for the comparison.
const roles = [
  ["probe", /\/ios-probe$/], ["node", /\/node$/], ["encoder", /VTEncoderXPCService$/],
  ["decoder", /VTDecoderXPCService$/], ["windowserver", /\/WindowServer$/],
  ["simulator", /CoreSimulator|simruntime|SimRender|SimMetal|Probe\.app/],
  ["compiler", /\/(rustc|clippy-driver|cargo|clang|ld)$/],
];
function processes() {
  const seen = new Map();
  for (const line of run("ps", "-Axo", "pid=,time=,comm=").split("\n")) {
    const match = /^\s*(\d+)\s+(?:(\d+):)?(\d+):([\d.]+)\s+(.*)$/.exec(line);
    if (!match) continue;
    const seconds = Number(match[2] ?? 0) * 3600 + Number(match[3]) * 60 + Number(match[4]);
    seen.set(match[1], { seconds, role: roles.find(([, pattern]) => pattern.test(match[5]))?.[0] });
  }
  return seen;
}

const gpu = () => Number(/"Device Utilization %"=(\d+)/.exec(run("ioreg", "-r", "-d1", "-c", "IOAccelerator"))?.[1]);
const compiling = () => [...processes().values()].some(({ role }) => role === "compiler");

// Start only after six quiet seconds without a compiler.
async function quiet() {
  for (let calm = 0; calm < 3;) {
    const [before, start] = [busy(), performance.now()];
    await sleep(2000);
    const cores = (busy() - before) / (performance.now() - start);
    calm = cores < 2.5 && !compiling() ? calm + 1 : 0;
  }
}

async function measure(stopped) {
  const [cpu, start, gpus] = [busy(), performance.now(), []];
  // VideoToolbox services and both programs exit right after "stop", so compare
  // the first and last process snapshots taken while everything still runs
  // (the last one falls about a second before the end).
  const snapshots = [[start, processes()]];
  let done = false;
  stopped.then(() => { done = true; });
  while (!done) {
    await Promise.race([sleep(2200), stopped]);
    if (done) break;
    gpus.push(gpu());
    snapshots.push([performance.now(), processes()]);
  }
  const ms = performance.now() - start;
  const result = { seconds: ms / 1000, system: (busy() - cpu) / ms * 100,
    gpu: gpus.reduce((a, b) => a + b, 0) / gpus.length,
    compiled: snapshots.some(([, all]) => [...all.values()].some(({ role }) => role === "compiler")) };
  const [[from, before], [to, after]] = [snapshots[0], snapshots.at(-1)];
  for (const [name] of roles) result[name] = 0;
  for (const [pid, { seconds, role }] of after) {
    if (role) result[role] += (seconds - (before.get(pid)?.seconds ?? 0)) / (to - from) * 1e5;
  }
  return result;
}

async function trial(mode) {
  await quiet();
  const load = os.loadavg()[0];
  if (mode === "idle") return { mode, load, ...await measure(sleep(15000)) };
  const child = mode === "native" ? viewer("native")
    : spawn(process.execPath, ["expo.cjs"], { cwd: __dirname, stdio: ["ignore", "pipe", "pipe"] });
  // A covered window never finishes, so end our own viewer instead of waiting.
  const timeout = setTimeout(() => {
    const binary = process.env.BETTER_CODE_DATA_DIR + "/Viewer.app/Contents/MacOS/ios-probe";
    for (const line of run("ps", "-Axo", "pid=,comm=").split("\n")) {
      const match = /^\s*(\d+)\s+(.*)$/.exec(line);
      if (match?.[2] === binary) {
        try { process.kill(Number(match[1])); } catch {}
      }
    }
  }, 40000);
  const closed = new Promise(resolve => child.once("exit", resolve));
  let log = "";
  for (const stream of [child.stderr, child.errors]) stream?.on("data", text => { log += text; });
  let stop, result;
  const stopped = new Promise(resolve => { stop = resolve; });
  closed.then(() => stop());
  createInterface({ input: child.stdout }).on("line", line => {
    if (line === "start") result = measure(stopped);
    if (line === "stop") stop();
  });
  await closed;
  clearTimeout(timeout);
  await sleep(200);
  const match = /fps=([\d.]+) cpu=([\d.]+) sent=(\d+) ms=(\[.*\])/.exec(log);
  if (!match) return { mode, load, failed: log };
  return { mode, load, fps: +match[1], own: +match[2], sent: +match[3], latency: JSON.parse(match[4]),
    node_own: Number(/node_cpu=([\d.]+)/.exec(log)?.[1] ?? 0), ...await result };
}

(async () => {
  for (let round = 0; round < Number(process.argv[2] ?? 6); ++round) {
    const order = ["idle", "native", "expo"];
    for (const mode of round % 2 ? order.reverse() : order) {
      // Keep disturbed trials in the log, and repeat them.
      for (let disturbed = true; disturbed;) {
        const result = await trial(mode);
        console.log(JSON.stringify({ round, ...result }));
        disturbed = result.failed !== undefined || result.compiled;
      }
    }
  }
})();
