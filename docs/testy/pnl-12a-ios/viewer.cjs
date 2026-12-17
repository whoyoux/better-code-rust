// Start the probe as an application bundle. macOS keeps a window opened by a
// bare background process behind the active one, and GPUI then stops drawing.
const { execFileSync, spawn } = require("node:child_process");
const { copyFileSync, createReadStream, createWriteStream, mkdirSync, rmSync, writeFileSync } = require("node:fs");
const { BETTER_CODE_DATA_DIR: data, UDID, DEVELOPER_DIR } = process.env;

exports.viewer = mode => {
  const app = data + "/Viewer.app";
  const dir = app + "/Contents/MacOS";
  mkdirSync(dir, { recursive: true });
  copyFileSync(__dirname + "/target/debug/ios-probe", dir + "/ios-probe");
  writeFileSync(app + "/Contents/Info.plist", `<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.pnl12a.viewer</string>
<key>CFBundleExecutable</key><string>ios-probe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
`);
  const [input, output, errors] = ["in", "out", "err"].map(name => data + "/viewer." + name);
  for (const pipe of [input, output, errors]) {
    rmSync(pipe, { force: true });
    execFileSync("mkfifo", [pipe]);
  }
  const child = spawn("open", ["-n", "-W", app, "--stdin", input, "--stdout", output, "--stderr", errors,
    "--env", "UDID=" + UDID, "--env", "DEVELOPER_DIR=" + DEVELOPER_DIR, "--args", mode], { stdio: "inherit" });
  child.stdin = createWriteStream(input);
  child.stdout = createReadStream(output);
  child.errors = createReadStream(errors);
  return child;
};
