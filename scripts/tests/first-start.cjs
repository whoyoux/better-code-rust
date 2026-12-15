// Exercise the welcome screen and first message with an offline Kilo fixture.
const { mkdtempSync, mkdirSync, copyFileSync, writeFileSync, rmSync, statSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { execFileSync } = require("node:child_process");
const root = mkdtempSync(join(tmpdir(), "bc-setup-"));
try {
  const data = join(root, "data");
  const home = join(root, "home");
  const agents = join(root, "agents");
  const cli = join(agents, "v2/kilo/node_modules/@kilocode/cli");
  for (const dir of [home, data, agents]) mkdirSync(dir);
  const output = join(root, "setup.png");
  const env = {
    HOME: home, USERPROFILE: home, PATH: process.env.PATH,
    BETTER_CODE_DATA_DIR: data, BETTER_CODE_AGENTS_DIR: agents,
    BC_UI_CAPTURE: output, BC_UI_QUEUE: "setup", BC_UI_TIMEOUT_SECS: "45",
  };
  for (const key of ["SystemRoot", "TEMP", "TMP", "TMPDIR", "PATHEXT", "ComSpec"]) {
    if (process.env[key]) env[key] = process.env[key];
  }
  execFileSync(resolve(process.argv[2]), {
    env: { ...env, BC_UI_QUEUE: "review", BC_UI_CAPTURE: join(root, "review.png") },
    stdio: "inherit", timeout: 60000,
  });
  if (require("node:fs").readdirSync(agents).length) throw Error("Installation started before consent");
  mkdirSync(join(cli, "bin"), { recursive: true });
  copyFileSync(join(__dirname, "mock-acp.cjs"), join(cli, "bin/kilo"));
  writeFileSync(join(cli, "package.json"), '{"version":"7.8.32"}');
  execFileSync(resolve(process.argv[2]), { env, stdio: "inherit", timeout: 60000 });
  if (!statSync(output).size || !statSync(join(data, "prompts.log")).size) {
    throw Error("Missing frame or first message");
  }
} finally {
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
