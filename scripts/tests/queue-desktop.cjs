// CMP-07b: the message queue in the real window, with real keys and clicks.
// usage: node queue-desktop.cjs BETTER_CODE RESULTS [KILLS]   (Node 22.13+)
// The only agent is mock-acp.cjs in a disposable profile. It logs every
// message it receives and holds a turn until this script releases it.
const { spawn, execFileSync } = require("node:child_process");
const fs = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { createInterface } = require("node:readline");
const { DatabaseSync } = require("node:sqlite");

const [program, results, kills = "20"] = process.argv.slice(2);
if (!results) throw Error("usage: node queue-desktop.cjs BETTER_CODE RESULTS [KILLS]");
const out = resolve(results);
const root = fs.mkdtempSync(join(tmpdir(), "bc-queue-"));
const data = join(root, "data");
const adapter = join(root, "agents/v2/claude/node_modules/@agentclientprotocol/claude-agent-acp/dist");
for (const dir of [out, data, adapter, join(root, "home")]) fs.mkdirSync(dir, { recursive: true });
// The clicks below were measured on the Polish labels.
fs.mkdirSync(join(data, "config"));
fs.writeFileSync(join(data, "config", "settings.json"), '{"language":"pl"}');
fs.copyFileSync(join(__dirname, "mock-acp.cjs"), join(adapter, "index.js"));

const sleep = ms => new Promise(done => setTimeout(done, ms));
const fail = reason => { throw Error(reason); };
const same = (actual, expected, what) => {
  const [a, e] = [actual, expected].map(v => JSON.stringify(v));
  if (a !== e) fail(`${what}: ${a}, expected ${e}`);
};
async function until(what, test, ms = 30000) {
  const end = Date.now() + ms;
  for (;;) {
    let value;
    try { value = await test(); } catch (error) { if (Date.now() > end) throw error; }
    if (value) return value;
    if (Date.now() > end) fail(`timed out: ${what}`);
    await sleep(20);
  }
}

const helper = {
  darwin: () => {
    const binary = join(root, "input");
    execFileSync("swiftc", [join(__dirname, "desktop-input.swift"), "-o", binary], { stdio: "inherit" });
    return [binary, []];
  },
  win32: () => ["powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", join(__dirname, "desktop-input.ps1")]],
  linux: () => ["bash", [join(__dirname, "desktop-input.sh")]],
}[process.platform]();
const desk = spawn(helper[0], helper[1], { stdio: ["pipe", "pipe", "inherit"] });
const answers = createInterface({ input: desk.stdout })[Symbol.asyncIterator]();
async function ask(command) {
  desk.stdin.write(`${command}\n`);
  return (await answers.next()).value === "ok";
}
const act = async command => { if (!await ask(command)) fail(`input failed: ${command}`); };
let shots = 0;
const shot = name => act(`shot ${join(out, `${String(++shots).padStart(2, "0")}-${name}.png`)}`);

// Reads a copy, so that this script never changes the application's files.
function read(...queries) {
  const copy = fs.mkdtempSync(join(root, "read-"));
  for (const name of ["state.db", "state.db-wal"]) {
    if (fs.existsSync(join(data, name))) fs.copyFileSync(join(data, name), join(copy, name));
  }
  const db = new DatabaseSync(join(copy, "state.db"));
  try { return queries.map(sql => db.prepare(sql).all()); }
  finally { db.close(); fs.rmSync(copy, { recursive: true, force: true }); }
}
function state() {
  const [runs, queue, threads] = read(
    "SELECT prompt, status FROM runs ORDER BY rowid",
    "SELECT text FROM queued_messages ORDER BY seq",
    "SELECT queue_paused AS paused FROM threads",
  );
  return { runs, queue: queue.map(m => m.text), paused: threads[0]?.paused ?? null, threads: threads.length };
}
const log = () => {
  const path = join(data, "prompts.log");
  return fs.existsSync(path) ? fs.readFileSync(path, "utf8").split("\n").filter(Boolean).map(l => JSON.parse(l)) : [];
};
const received = () => log().filter(l => l.event === "prompt").map(l => l.text);
const release = name => fs.writeFileSync(join(data, `hold-${name}`), "");

let app, exited;
async function launch() {
  const env = { ...process.env, HOME: join(root, "home"), BETTER_CODE_DATA_DIR: data, BETTER_CODE_AGENTS_DIR: join(root, "agents") };
  for (const name of ["ANTHROPIC_API_KEY", "WAYLAND_DISPLAY"]) delete env[name];
  app = spawn(resolve(program), [], { env, stdio: ["ignore", "inherit", "inherit"] });
  exited = new Promise(done => app.on("exit", (code, signal) => done(code ?? signal)));
  await act(`pid ${app.pid}`);
  await until("window", () => ask("window"));
  await sleep(1200);
  await ask("activate");
  await sleep(300);
}
const kill = async () => { app.kill("SIGKILL"); await exited; };
async function send(text) { await act(`type ${text}`); await act("enter"); }
async function queue(text, expected) {
  await send(text);
  await until(`${text} in the queue`, () => JSON.stringify(state().queue) === JSON.stringify(expected));
}

// Positions in the 1120x750 window, in logical pixels.
const row = (i, count) => -154 - 28 * (count - i) + 14;
const edit = (i, count) => act(`click 1018 ${row(i, count)}`);
const remove = (i, count) => act(`click 1042 ${row(i, count)}`);
const resume = count => act(`click 1024 ${-154 - 28 * count - 16}`);
const stop = () => act("click 1035 -40");
const savedChat = () => act("click 120 199");

const done = async text => until(`answer to ${text}`, () => state().runs.some(r => r.prompt === text && r.status === "completed"));
const reached = text => until(`${text} at the agent`, () => received().includes(text));

async function byHand() {
  await launch();
  await send("Hold a");
  await reached("Hold a");
  await queue("b", ["b"]);
  await queue("c", ["b", "c"]);
  await queue("d", ["b", "c", "d"]);
  await shot("queued");
  await edit(1, 3);
  await sleep(400);
  await act("all");
  await act("type c poprawione");
  await shot("edit");
  await act("enter");
  await until("the edit", () => state().queue[1] === "c poprawione");
  await sleep(300);
  await remove(2, 3);
  await until("the removal", () => state().queue.length === 2);
  same(received(), ["Hold a"], "sent during the turn");
  release("a");
  await done("c poprawione");
  same(received(), ["Hold a", "b", "c poprawione"], "order");
  await shot("sent");
  console.log("ok: added, edited and removed during a turn, sent in order");

  await act("click 600 -100");
  await send("Hold e");
  await reached("Hold e");
  await queue("f", ["f"]);
  await stop();
  await until("pause after Stop", () => state().paused === "stopped");
  await queue("g", ["f", "g"]);
  await sleep(2000);
  same(state().queue, ["f", "g"], "queue after Stop");
  await act("move 213 166");
  await sleep(1200);
  await shot("stopped");
  await resume(2);
  await done("g");
  same(received().slice(3), ["Hold e", "f", "g"], "order after Stop");
  console.log("ok: Stop paused the queue, the button resumed it");

  await send("Hold h");
  await reached("Hold h");
  await queue("i", ["i"]);
  process.kill(log().at(-1).pid, "SIGKILL");
  await until("pause after the agent died", () => state().paused === "disconnected");
  await sleep(1500);
  same(state().queue, ["i"], "queue after the agent died");
  await shot("agent-killed");
  await resume(1);
  await done("i");
  same(received().slice(6), ["Hold h", "i"], "order after the agent died");
  console.log("ok: a dead agent paused the queue, resuming opened a new session");

  await send("Hold j");
  await reached("Hold j");
  await queue("k", ["k"]);
  await queue("l", ["k", "l"]);
  await kill();
  same(state().queue, ["k", "l"], "queue after the kill");
  await launch();
  same([state().paused, state().runs.at(-1)], ["restarted", { prompt: "Hold j", status: "interrupted" }], "after the restart");
  await savedChat();
  await sleep(2000);
  same(received().slice(8), ["Hold j"], "sent without the user");
  await shot("restarted");
  await resume(2);
  await done("l");
  same(received().slice(8), ["Hold j", "k", "l"], "order after the restart");
  console.log("ok: killed during a turn, the rest waited for the user");

  await act("click 600 -100");
  await send("Hold m");
  await reached("Hold m");
  await queue("n", ["n"]);
  await edit(0, 1);
  await sleep(400);
  await act("all");
  await act("type n zmienione");
  release("m");
  await done("n");
  await sleep(400);
  await shot("late-edit");
  // "Przenieś do pola wiadomości", then Enter.
  await act("click 950 -168");
  await sleep(400);
  await shot("late-edit-moved");
  await act("enter");
  await done("n zmienione");
  same(received().slice(11), ["Hold m", "n", "n zmienione"], "late edit");
  console.log("ok: an edit that came too late was kept and sent by hand");
}

// Kill the application around the moment one message makes way for the next.
async function killAtTransitions(count) {
  const found = { waiting: 0, taken: 0, unsent: 0 };
  for (let i = 0; i < count; i++) {
    const first = `Hold t${i}`;
    const waiting = ["x", "y", "z"].map(n => `${n}${i}`);
    await act("click 600 -100");
    await send(first);
    await reached(first);
    for (let n = 1; n <= 3; n++) await queue(waiting[n - 1], waiting.slice(0, n));
    release(`t${i}`);
    const delay = (i * 7) % 30;
    const end = performance.now() + delay;
    while (performance.now() < end);
    await kill();
    await sleep(300); // the adapter may still log what it was sent
    const after = state();
    const sent = received();
    for (const text of waiting) {
      const places = after.runs.filter(r => r.prompt === text).length + after.queue.filter(q => q === text).length;
      same(places, 1, `${text} in history or queue after ${delay} ms`);
      const times = sent.filter(t => t === text).length;
      if (times > 1 || (times && after.queue.includes(text))) fail(`${text} reached the agent but waits again`);
      if (after.queue.includes(text)) found.waiting++;
      else { found.taken++; if (!times) found.unsent++; }
    }
    await launch();
    const restarted = state();
    same(restarted.queue, after.queue, "queue after the restart");
    if (restarted.runs.some(r => r.status === "running")) fail("a turn is still running");
    await savedChat();
    await sleep(700);
    if (i === 0) await shot("killed-at-transition");
    if (restarted.queue.length) {
      same(restarted.paused, "restarted", "pause");
      same(received(), sent, "sent without the user");
      await resume(restarted.queue.length);
      await done(waiting[2]);
    }
    for (const text of waiting) {
      if (received().filter(t => t === text).length > 1) fail(`${text} was sent twice`);
    }
    same(state().queue, [], "queue at the end");
  }
  const total = count * 3;
  console.log(`ok: ${count} kills at a transition, ${total} messages: ${found.waiting} still waiting, `
    + `${found.taken} taken, ${found.unsent} of them never reached the agent and show as interrupted`);
}

(async () => {
  let code = 0;
  try {
    await byHand();
    await killAtTransitions(Number(kills));
    same(state().threads, 1, "conversations");
    const [[check]] = read("PRAGMA integrity_check");
    same(check.integrity_check, "ok", "integrity_check");
    await act("close");
    same(await Promise.race([exited, sleep(15000).then(() => "still running")]), 0, "exit");
    console.log("All queue checks passed.");
  } catch (error) {
    code = 1;
    console.error("FAILED:", error.message);
    try { console.error(JSON.stringify({ ...state(), received: received() })); } catch {}
    await ask(`shot ${join(out, "failed.png")}`).catch(() => {});
    app?.kill("SIGKILL");
  }
  desk.stdin.end();
  await sleep(500);
  fs.rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  process.exit(code);
})();
