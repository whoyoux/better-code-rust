// Offline ACP fixture for the desktop smoke test. Never contacts a provider.
const { createInterface } = require("node:readline");
const { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } = require("node:fs");
const { createHash, randomUUID } = require("node:crypto");
const { dirname, join } = require("node:path");
if (process.argv.slice(2).join(" ") === "auth list") {
  console.log("└  1 credentials");
  process.exit(0);
}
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
let sessionId, word, pending, asked, form, subagents, turns = 0;
// Subagents of this conversation by session, and what they still have to do.
let children = {}, stopChild;
const childUpdate = (session, update) => send({ method: "session/update", params: { sessionId: session, update } });
// "Commands" in a prompt brings the second list, "No commands" an empty one.
const commands = (list = [
  { name: "review", description: "Review the changes in the project", input: { hint: "branch or file" } },
  { name: "compact", description: "Shorten the conversation so far" },
]) => send({ method: "session/update", params: { sessionId, update: { sessionUpdate: "available_commands_update", availableCommands: list } } });
// Every session by id, so that each chat can be resumed after a restart.
const sessions = () => existsSync(memory) ? JSON.parse(readFileSync(memory, "utf8")) : {};
const save = () => writeFileSync(memory, JSON.stringify({ ...sessions(), [sessionId]: { word, turns, children } }));
// What reached the agent, for queue-desktop.cjs.
const note = (event, text) => appendFileSync(join(process.env.BETTER_CODE_DATA_DIR, "prompts.log"),
  JSON.stringify({ event, text, pid: process.pid }) + "\n");
createInterface({ input: process.stdin }).on("line", line => {
  if (!line.trim()) return;
  const { id, method, params, result } = JSON.parse(line);
  if (!method) return asked?.(result);
  switch (method) {
    case "initialize":
      form = params.clientCapabilities?.elicitation?.form;
      subagents = params.clientCapabilities?.subagents;
      return reply(id, { protocolVersion: 1, agentCapabilities: {
        loadSession: true, quota: {}, promptCapabilities: { image: !process.env.BC_MOCK_NO_IMAGES },
      } });
    case "quota/status":
      return reply(id, quota());
    case "session/new":
      sessionId = randomUUID();
      save();
      reply(id, { sessionId, ...options() });
      return commands();
    case "session/load":
      sessionId = params.sessionId;
      if (!sessions()[sessionId]) throw Error("Unknown session");
      ({ word, turns, children = {} } = sessions()[sessionId]);
      // The saved subagents again, with what they answered.
      for (const [child, { parent, title, said }] of subagents ? Object.entries(children) : []) {
        childUpdate(parent ?? sessionId, { sessionUpdate: "subagent_update", sessionId: child, title });
        if (said) childUpdate(child, { sessionUpdate: "agent_message_chunk", content: { type: "text", text: said } });
      }
      reply(id, options());
      return commands();
    case "session/set_config_option":
      current[params.configId] = params.value;
      return reply(id, options());
    case "session/prompt": {
      const prompt = params.prompt.find(block => block.type === "text")?.text ?? "";
      note("prompt", prompt);
      for (const block of params.prompt) {
        if (block.type === "resource_link") note("file", block.uri);
        if (block.type === "image") note("image", `${block.mimeType} ${createHash("sha256").update(Buffer.from(block.data, "base64")).digest("hex")}`);
      }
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
      // "Hold NAME" answers once the file hold-NAME exists.
      const hold = prompt.match(/^Hold (\w+)$/);
      if (hold) {
        pending = id;
        const timer = setInterval(() => {
          if (pending !== id) return clearInterval(timer);
          if (!existsSync(join(process.env.BETTER_CODE_DATA_DIR, `hold-${hold[1]}`))) return;
          clearInterval(timer);
          pending = undefined;
          note("end", prompt);
          reply(id, { stopReason: "end_turn" });
        }, 5);
        return;
      }
      const tell = (sessionUpdate, rest) => send({ method: "session/update", params: { sessionId, update: { sessionUpdate, ...rest } } });
      const say = (kind, text) => tell(`agent_${kind}_chunk`, { content: { type: "text", text } });
      // "Think" shows reasoning around a tool; "Think on" does not finish it.
      if (prompt.startsWith("Think")) {
        say("thought", "");
        say("thought", "**Looking for the cause**\n\nThe test expects `5`, ");
        say("thought", "but `add(2, 3)` returns `-1`. The function subtracts instead of adding.");
        if (prompt === "Think on") {
          pending = id;
          return;
        }
        say("message", "The function subtracts. I will fix it and run the tests.");
        tell("tool_call", { toolCallId: "t1", title: "cargo test", kind: "execute", status: "completed" });
        say("thought", "Both tests pass, so nothing else depends on the old result.");
        say("message", "Fixed: `add` now returns the sum.");
        return reply(id, { stopReason: "end_turn" });
      }
      // "Change" edits files in the folder and names only some of them.
      // "Change and wait" never ends the turn.
      if (prompt.startsWith("Change")) {
        const edit = (id, path, change) => {
          const old = existsSync(path) ? readFileSync(path, "utf8") : undefined;
          const text = change(old ?? "");
          mkdirSync(dirname(path), { recursive: true });
          writeFileSync(path, text);
          tell("tool_call", { toolCallId: id, title: `Edit ${path}`, kind: "edit", status: "completed",
            content: [{ type: "diff", path: join(process.cwd(), path), oldText: old ?? null, newText: text }] });
        };
        edit("e1", "src/order.rs", text => text.replace("in grosze", "in grosze, with VAT"));
        edit("e2", "src/vat.rs", () => "pub const VAT: u64 = 23;\n");
        appendFileSync("README.md", "Prices include VAT.\n");
        tell("tool_call", { toolCallId: "e3", title: "echo 'Prices include VAT.' >> README.md", kind: "execute", status: "completed" });
        if (prompt === "Change and wait") return;
        say("message", "Orders now count VAT.");
        return reply(id, { stopReason: "end_turn" });
      }
      // "Delegate" starts three subagents at once: one tells what it does, one
      // asks for permission and one finishes; the first has a subagent of its
      // own. The turn ends with the answer. In "Delegate and fail" one fails
      // and one is stopped, in "Delegate and wait" nobody asks and the turn
      // goes on. The call of the first is shown, as the Codex adapter does;
      // the others have none, as with the Claude one. A client without
      // subagents sees one tool call, as with Kilo Code.
      if (prompt.startsWith("Delegate")) {
        say("message", "I will split the work.");
        if (!subagents) {
          tell("tool_call", { toolCallId: "d1", title: "Task: Find the cause", kind: "other", status: "completed",
            content: [{ type: "content", content: { type: "text", text: "The sum is computed twice." } }] });
          say("message", "The sum is computed twice.");
          return reply(id, { stopReason: "end_turn" });
        }
        const turn = Object.keys(children).length;
        const start = (title, description, parent) => {
          const child = `child-${Object.keys(children).length + 1}`;
          children[child] = { parent, title, said: "" };
          const report = rest => childUpdate(parent ?? sessionId, { sessionUpdate: "subagent_update", sessionId: child, ...rest });
          report({ title, description, capabilities: { cancel: {} }, state: { state: "running" } });
          return {
            child,
            did: (title, status = "in_progress") => childUpdate(child, { sessionUpdate: "tool_call", toolCallId: "t1", title, kind: "execute", status }),
            say: text => {
              children[child].said += text;
              childUpdate(child, { sessionUpdate: "agent_message_chunk", content: { type: "text", text } });
            },
            end: (stopReason, error) => {
              children[child].ended = true;
              report({ state: { state: "idle", stopReason, ...(error && { error: { code: -32603, message: error } }) } });
            },
          };
        };
        const cause = start("/root/find_the_cause", "Looks for the cause of the wrong sum.");
        tell("tool_call", { toolCallId: `d${turn}`, title: "spawn_agent", kind: "other", status: "completed",
          content: [{ type: "session", sessionId: cause.child }] });
        const tests = start("Write the tests", "Adds tests for the sum.");
        const docs = start("Subagent: Check the docs", "Reads the documentation.");
        const all = [cause, tests, docs];
        childUpdate(cause.child, { sessionUpdate: "session_message", messageId: "task", senderSessionId: sessionId,
          recipientSessionId: cause.child, content: [{ type: "text", text: "Find out why the sum is wrong." }] });
        // The same tool id in every session, interleaved.
        for (const one of all) one.did("rg -n total src");
        for (const one of all) one.did("rg -n total src", "completed");
        const deep = start("Read the history", "Looks through the commits.", cause.child);
        deep.say("Nothing changed there lately.");
        deep.end("end_turn");
        cause.did("cargo test --package orders totals");
        docs.say("I read both files.\n\nThe documentation is **up to date**.");
        docs.end("end_turn");
        const close = stopReason => {
          asked = stopChild = pending = undefined;
          for (const one of all) if (!children[one.child].ended) one.end(stopReason);
          save();
        };
        if (prompt === "Delegate and fail") {
          cause.say("I stopped halfway.");
          cause.end("cancelled");
          tests.end("error", "The model is overloaded. Try again later.");
          close("end_turn");
          say("message", "Two of them did not finish.");
          return reply(id, { stopReason: "end_turn" });
        }
        pending = id;
        // `session/cancel` of one subagent, or of the whole turn.
        stopChild = session => {
          const one = all.find(one => one.child === session);
          if (one) return children[session].ended || one.end("cancelled");
          close("cancelled");
        };
        tests.did("cargo test", "pending");
        save();
        if (prompt === "Delegate and wait") return;
        asked = answer => {
          // Stop: `session/cancel` ends the turn.
          if (answer.outcome.outcome === "cancelled") return;
          note("answer", answer.outcome.optionId);
          tests.say("Added two tests. Both pass.");
          cause.say("The sum is computed twice in `total`.");
          close("end_turn");
          say("message", "The sum was computed twice. There are tests for it now.");
          reply(id, { stopReason: "end_turn" });
        };
        send({ id: "ask", method: "session/request_permission", params: {
          sessionId: tests.child, toolCall: { toolCallId: "t1", title: "cargo test", kind: "execute", status: "pending" },
          options: [{ optionId: "yes", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "Reject", kind: "reject_once" }],
        } });
        return;
      }
      // "Stream" answers for about two seconds, then asks before it finishes.
      if (prompt.startsWith("Stream")) {
        say("thought", "The answer will be long.");
        tell("tool_call", { toolCallId: "s1", title: "cargo test", kind: "execute", status: "completed" });
        let part = 0;
        const timer = setInterval(() => {
          say("message", `Paragraph ${++part} of the answer, written while the user reads something else.\n\n`);
          if (part < 200) return;
          clearInterval(timer);
          asked = answer => {
            asked = undefined;
            note("answer", answer.outcome.optionId);
            say("message", "The end.");
            reply(id, { stopReason: "end_turn" });
          };
          send({ id: "ask", method: "session/request_permission", params: {
            sessionId, toolCall: { toolCallId: "s2", title: "cargo fmt", kind: "execute", status: "pending" },
            options: [{ optionId: "yes", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "Reject", kind: "reject_once" }],
          } });
        }, 10);
        return;
      }
      // "Ask" asks two questions the way the Claude adapter does, "Ask for a
      // key" wants a secret the way the Codex one does. Without the capability
      // the agent goes on without an answer.
      if (prompt.startsWith("Ask")) {
        say("message", "Before I start, I need to know more.");
        const done = answer => {
          asked = undefined;
          note("answer", JSON.stringify(answer));
          // Stop: `session/cancel` ends the turn.
          if (answer.action === "cancel") return;
          pending = undefined;
          say("message", answer.action === "accept" ? "Thanks, I will do it that way." : "I will choose myself.");
          reply(id, { stopReason: "end_turn" });
        };
        if (!form) return done({ action: "unsupported" });
        pending = id;
        asked = done;
        const option = (name, description) => ({ const: name, title: name, description });
        const other = { type: "string", title: "Other", description: "Type your own answer (optional)." };
        send({ id: "ask", method: "elicitation/create", params: { mode: "form", sessionId, ...(prompt === "Ask for a key" ? {
          message: "Codex needs your input to continue.",
          requestedSchema: { type: "object", required: ["key"], properties: {
            key: { type: "string", title: "What is the API key of the test server?", _meta: { codex: { isSecret: true } } },
          } },
        } : {
          message: "Please answer the following questions.",
          requestedSchema: { type: "object", properties: {
            question_0: { type: "string", title: "Cache", description: "Where should the cache live?", oneOf: [
              option("Redis", "A server of its own. Survives a restart and can be shared."),
              option("Memory", "The fastest, gone after a restart."),
              option("SQLite", "A file next to the data."),
            ] },
            question_0_custom: other,
            question_1: { type: "array", title: "Tests", description: "Which tests should I add?", items: { anyOf: [
              option("Unit tests", "Only the cache itself."),
              option("Integration tests", "The cache with a running server."),
            ] } },
            question_1_custom: other,
          } },
        }) } });
        return;
      }
      if (prompt === "Commands") commands([{ name: "deploy", description: "Only in the second list" }]);
      if (prompt === "No commands") commands([]);
      turns++;
      const match = prompt.match(/Remember the code word ([\w-]+)/);
      if (match) {
        word = match[1];
        save();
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
      if (params.sessionId !== sessionId) return stopChild?.(params.sessionId);
      if (pending === undefined) throw Error("No pending prompt");
      {
        // Ends the subagents first, then the turn.
        const turn = pending;
        stopChild?.(sessionId);
        pending = turn;
      }
      reply(pending, { stopReason: "cancelled" });
      pending = undefined;
      return;
    default:
      if (id !== undefined) send({ id, error: { code: -32601, message: "Unsupported" } });
  }
});
