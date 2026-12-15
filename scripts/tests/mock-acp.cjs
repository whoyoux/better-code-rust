// Offline ACP fixture for the desktop smoke test. Never contacts a provider.
const { createInterface } = require("node:readline");
const { readFileSync, writeFileSync } = require("node:fs");
const { randomUUID } = require("node:crypto");
const { join } = require("node:path");
const memory = join(process.env.BETTER_CODE_DATA_DIR, "fixture.json");
const send = msg => console.log(JSON.stringify({ jsonrpc: "2.0", ...msg }));
const reply = (id, result) => send({ id, result });
// Installed as the Claude adapter it lists models and efforts the way that one does.
const claude = __filename.includes("claude-agent-acp");
const models = claude ? [
  { value: "default", name: "Default (recommended)", description: "Opus 5.5" },
  { value: "opus", name: "Opus 5.5", description: "For complex work and everyday tasks" },
  { value: "haiku", name: "Haiku 5.5", description: "Fastest for quick answers" },
] : [{ value: "fast", name: "Fast" }, { value: "deep", name: "Deep" }];
const current = { model: models[0].value, effort: "high" };
const options = () => ({
  configOptions: [
    { id: "model", category: "model", name: "Model", type: "select", currentValue: current.model, options: models },
    ...(claude ? [{
      id: "effort", category: "thought_level", name: "Effort", type: "select", currentValue: current.effort,
      options: [["default", "Default"], ["medium", "Medium"], ["high", "High"]].map(([value, name]) => ({ value, name })),
    }] : []),
  ],
});
const quota = () => ({ pools: [{ poolId: "mock", meters: [
  { meterId: "short", window: "PT5H", usedPercent: 68, resetsAt: "2030-01-02T18:45:00Z" },
  { meterId: "week", window: "P7D", usedPercent: 34, resetsAt: "2030-01-05T07:30:00Z" },
] }] });
let sessionId, word, pending, turns = 0;
createInterface({ input: process.stdin }).on("line", line => {
  if (!line.trim()) return;
  const { id, method, params } = JSON.parse(line);
  switch (method) {
    case "initialize":
      return reply(id, { protocolVersion: 1, agentCapabilities: { loadSession: true, quota: {} } });
    case "quota/status":
      return reply(id, quota());
    case "session/new":
      sessionId = randomUUID();
      return reply(id, { sessionId, ...options() });
    case "session/load":
      ({ sessionId, word, turns } = JSON.parse(readFileSync(memory, "utf8")));
      if (params.sessionId !== sessionId) throw Error("Session mismatch");
      return reply(id, options());
    case "session/set_config_option":
      current[params.configId] = params.value;
      return reply(id, options());
    case "session/prompt": {
      const prompt = params.prompt[0].text;
      // The second turn of acp_probe --live must be interrupted by session/cancel.
      if (prompt.startsWith("Count from")) {
        pending = id;
        return;
      }
      // Long enough to queue more messages and open another chat.
      if (prompt.startsWith("Fail after")) {
        setTimeout(() => send({ id, error: { code: -32603, message: "Mock failure" } }), 3000);
        return;
      }
      turns++;
      const match = prompt.match(/Remember the code word ([\w-]+)/);
      if (match) {
        word = match[1];
        writeFileSync(memory, JSON.stringify({ sessionId, word, turns }));
      }
      const text = !match && word ? word : "OK";
      send({ method: "session/update", params: { sessionId, update: {
        sessionUpdate: "agent_message_chunk", content: { type: "text", text },
      } } });
      const usage = { sessionUpdate: "usage_update", size: 200000, used: 52000 + 500 * turns };
      send({ method: "session/update", params: { sessionId, update: usage } });
      send({ method: "session/update", params: { sessionId, update: {
        ...usage, cost: { amount: 0.125 * turns, currency: "USD" },
      } } });
      send({ method: "quota/status_update", params: quota() });
      return reply(id, { stopReason: "end_turn", usage: {
        inputTokens: 1150, outputTokens: 350, totalTokens: 1500, cachedReadTokens: 400,
      } });
    }
    case "session/cancel":
      if (pending === undefined) throw Error("No pending prompt");
      return reply(pending, { stopReason: "cancelled" });
    default:
      if (id !== undefined) send({ id, error: { code: -32601, message: "Unsupported" } });
  }
});
