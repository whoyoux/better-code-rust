// Use the vendored session directly, without opening a web server or logging connection data.
import {spawn} from "node:child_process";
import {once} from "node:events";
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {basename, dirname, join} from "node:path";
import {pathToFileURL} from "node:url";

const hub = process.env.HUB;
const serial = process.argv[2];
const load = name => import(pathToFileURL(join(hub, "vendor/serve-emu/dist", name)));
if (JSON.parse(readFileSync(join(hub, "package.json"))).version !== "0.26.1") {
  throw Error("Expected expo-device-hub 0.26.1");
}
// Avoid an implicit download or modification of the T3 installation.
const server = readFileSync(join(hub, "vendor/serve-emu/vendor/scrcpy-server-v4.0"));
if (createHash("sha256").update(server).digest("hex") !==
    "84924bd564a1eb6089c872c7521f968058977f91f5ff02514a8c74aff3210f3a") {
  throw Error("Expected official scrcpy-server-v4.0");
}
const {findEmulatorGrpcEndpoint} = await load("emulator-grpc.js");
const {startGrpcSession} = await load("grpc-session.js");
const ini = process.argv[3];
const endpoint = findEmulatorGrpcEndpoint(serial, {
  discoveryDirs: () => [dirname(ini)],
  readDirectory: () => [basename(ini)]
});
if (endpoint?.avdName !== "BC_PNL12A") throw Error("Wrong AVD");
const session = await startGrpcSession({
  serial, grpcImageMode: "rgb888", inputSource: "scrcpy", encoder: "software",
  maxFps: 60, maxSize: 1280, bitRate: 8000000
}, {runtime:{ensureEndpoint:async () => endpoint}});
let decoder;
try {
  if (session.meta.width !== 720 || session.meta.height !== 1280) throw Error("Wrong resolution");
  decoder = spawn("ffmpeg", ["-v","error","-threads","1","-flags","low_delay","-probesize","32",
    "-analyzeduration","0","-f","h264","-i","pipe:0","-threads","1","-fps_mode","passthrough",
    "-pix_fmt","rgb24","-f","rawvideo","pipe:1"], {stdio:["pipe","inherit","inherit"]});
  process.stdin.on("data", () => session.controls.enqueue({type:"tap",x:0.5,y:0.5},session.meta).completion
    .catch(() => session.close()));
  process.stdin.on("end", () => session.close());
  for (;;) {
    const packet = await session.readFrame();
    if (!packet) break;
    if (packet.type === "frame" && !decoder.stdin.write(packet.data)) await once(decoder.stdin,"drain");
  }
} finally {
  decoder?.stdin.end();
  await session.close();
}
