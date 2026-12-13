// Offline ACP fixture for the desktop smoke test. Never contacts a provider.
const { createInterface } = require("node:readline");
const { readFileSync, writeFileSync } = require("node:fs");
const { randomUUID } = require("node:crypto");
const { join } = require("node:path");
const memory = join(process.env.BETTER_CODE_DATA_DIR, "fixture.json");
const send = msg => console.log(JSON.stringify({ jsonrpc: "2.0", ...msg }));
const reply = (id, result) => send({ id, result });
const options = currentValue => ({
  configOptions: [{
    id: "model", category: "model", name: "Model", type: "select", currentValue,
    options: [{ value: "fast", name: "Fast" }, { value: "deep", name: "Deep" }],
  }],
});
let sessionId, word, pending;
createInterface({ input: process.stdin }).on("line", line => {
  if (!line.trim()) return;
  const { id, method, params } = JSON.parse(line);
  switch (method) {
    case "initialize":
      return reply(id, { protocolVersion: 1, agentCapabilities: { loadSession: true } });
    case "session/new":
      sessionId = randomUUID();
      return reply(id, { sessionId, ...options("fast") });
    case "session/load":
      ({ sessionId, word } = JSON.parse(readFileSync(memory, "utf8")));
      if (params.sessionId !== sessionId) throw Error("Session mismatch");
      return reply(id, options("fast"));
    case "session/set_config_option":
      return reply(id, options(params.value));
    case "session/prompt": {
      const prompt = params.prompt[0].text;
      // The second turn of acp_probe --live must be interrupted by session/cancel.
      if (prompt.startsWith("Count from")) {
        pending = id;
        return;
      }
      const match = prompt.match(/Remember the code word ([\w-]+)/);
      if (match) {
        word = match[1];
        writeFileSync(memory, JSON.stringify({ sessionId, word }));
      }
      const text = !match && word ? word : "OK";
      send({ method: "session/update", params: { sessionId, update: {
        sessionUpdate: "agent_message_chunk", content: { type: "text", text },
      } } });
      return reply(id, { stopReason: "end_turn" });
    }
    case "session/cancel":
      if (pending === undefined) throw Error("No pending prompt");
      return reply(pending, { stopReason: "cancelled" });
    default:
      if (id !== undefined) send({ id, error: { code: -32601, message: "Unsupported" } });
  }
});
