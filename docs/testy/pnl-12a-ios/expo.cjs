// Feed Expo's AVCC envelopes into the same renderer as the native trial.
const { viewer: launch } = require("./viewer.cjs");
const { createInterface } = require("node:readline");
const { once } = require("node:events");
const { UDID, HUB } = process.env;
const { SimCapture, SimHID } = require(HUB + "/vendor/serve-sim/dist/native/serve-sim-native.node");
const capture = new SimCapture(UDID, 60, 0.7, 0, 60, 6_000_000, 0);
const input = new SimHID(UDID);

async function run() {
  await capture.start();
  await input.setScreen(0);
  const viewer = launch("expo");
  viewer.errors.pipe(process.stderr);
  const result = once(viewer, "exit");
  viewer.stdin.on("error", err => {
    if (err.code !== "EPIPE") throw err;
  });
  const stop = await capture.subscribe(1, async (bytes, width, height) => {
    if (width !== 1206 || height !== 2622) throw Error("expected iPhone 17 portrait");
    if (!viewer.stdin.write(Buffer.from(bytes))) await once(viewer.stdin, "drain");
  });
  let baseline, start;
  for await (const command of createInterface({ input: viewer.stdout })) {
    if (command !== "tap") console.log(command);
    if (command === "start") {
      baseline = process.cpuUsage();
      start = performance.now();
    } else if (command === "tap") {
      await input.touch("begin", 0.5, 0.5, 1206, 2622, 0);
      await input.touch("end", 0.5, 0.5, 1206, 2622, 0);
    } else if (command === "stop") {
      const { user, system } = process.cpuUsage(baseline);
      console.error("node_cpu=" + ((user + system) / (10 * (performance.now() - start))).toFixed(2));
    }
  }
  await stop();
  await capture.stop();
  process.exit((await result)[0] ?? 1);
}
run().catch(error => { console.error(error); process.exit(1); });
