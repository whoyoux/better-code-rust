//! One server of one project: its process, documents and questions. A single
//! task owns all of it, so messages keep the order in which the editor made
//! them. It ends, with the process, when the project is dropped.
use super::Server;
use anyhow::{Context, Result, bail, ensure};
use bc_engine::{
    CodeCommand, CodePhase, CodeProblems, CodeProject, CodeReply, NoAnswer, Process,
    language::{file_uri, lsp},
};
use bc_i18n::platform as t;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep, sleep_until, timeout},
};
use tracing::{info, warn};

/// More than any answer about a document the editor can open.
const MESSAGE_LIMIT: usize = 64 * 1024 * 1024;

pub(super) type Launch = Arc<dyn Fn() -> Result<Process> + Send + Sync>;

#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// Starts again after this many ends within `window`, then gives up.
    pub restarts: usize,
    pub window: Duration,
    /// The first wait before a restart; each next one is twice as long.
    pub pause: Duration,
    /// A server that owes an answer for so long hangs.
    pub answer: Duration,
    /// Time for an orderly end before it is killed.
    pub farewell: Duration,
    /// Typing pauses before the problems are looked for.
    pub settle: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            restarts: 3,
            window: Duration::from_secs(300),
            pause: Duration::from_secs(1),
            answer: Duration::from_secs(60),
            farewell: Duration::from_secs(2),
            settle: Duration::from_millis(150),
        }
    }
}

pub(super) fn start(
    launch: Launch,
    server: &'static Server,
    root: PathBuf,
    limits: Limits,
) -> CodeProject {
    let (commands, receiver) = mpsc::unbounded_channel();
    let (phase, watched) = watch::channel(CodePhase::Starting);
    tokio::spawn(serve(launch, server, root, limits, receiver, phase));
    CodeProject::new(commands, watched)
}

struct Document {
    uri: lsp::Uri,
    language: &'static str,
    version: i32,
    text: Text,
    /// The version the server has; `None` before it is opened there.
    sent: Option<i32>,
    problems: mpsc::UnboundedSender<CodeProblems>,
    /// When to ask for its problems.
    due: Option<Instant>,
}

/// The text is made once, and only if the server gets it.
enum Text {
    Later(bc_engine::CodeText),
    Now(String),
}

impl Text {
    fn get(&mut self) -> &str {
        if let Text::Later(_) = self
            && let Text::Later(make) = std::mem::replace(self, Text::Now(String::new()))
        {
            *self = Text::Now(make());
        }
        match self {
            Text::Now(text) => text,
            Text::Later(_) => "",
        }
    }
}

type Documents = BTreeMap<u64, Document>;

enum End {
    /// The project is closed.
    Closed,
    /// The process ended, or hangs.
    Lost(anyhow::Error),
}

async fn serve(
    launch: Launch,
    server: &'static Server,
    root: PathBuf,
    limits: Limits,
    mut commands: mpsc::UnboundedReceiver<CodeCommand>,
    phase: watch::Sender<CodePhase>,
) {
    let mut documents = Documents::new();
    let mut ends: VecDeque<Instant> = VecDeque::new();
    loop {
        let process = launch();
        let end = match process {
            Ok(process) => {
                run(
                    process,
                    server,
                    &root,
                    limits,
                    &mut commands,
                    &mut documents,
                    &phase,
                )
                .await
            }
            Err(error) => End::Lost(error),
        };
        let error = match end {
            End::Closed => {
                info!(event = "language.closed", server = server.id);
                return;
            }
            End::Lost(error) => error,
        };
        for document in documents.values_mut() {
            document.sent = None;
        }
        let now = Instant::now();
        ends.retain(|end| now - *end < limits.window);
        ends.push_back(now);
        warn!(
            event = "language.lost",
            server = server.id,
            kind = bc_engine::error::class(&error),
            times = ends.len()
        );
        let failed = ends.len() > limits.restarts;
        let wait = limits.pause * 2u32.saturating_pow(ends.len() as u32 - 1);
        let _ = phase.send(if failed {
            CodePhase::Failed(format!("{error:#}"))
        } else {
            CodePhase::Starting
        });
        // Typing goes on: keep the documents for the next start.
        let again = sleep(wait);
        tokio::pin!(again);
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    // A question is dropped, which answers it.
                    Some(command) => { note(command, server, &mut documents, limits); }
                    None => return,
                },
                _ = &mut again, if !failed => break,
            }
        }
    }
}

/// A question to pass on.
struct Question {
    id: u64,
    document: u64,
    method: &'static str,
    params: Value,
    reply: oneshot::Sender<CodeReply>,
}

enum Next {
    Nothing,
    Closed(lsp::Uri),
    Ask(Question),
    Cancel(u64),
}

/// Keeps what a command says about the documents.
fn note(command: CodeCommand, server: &Server, documents: &mut Documents, limits: Limits) -> Next {
    match command {
        CodeCommand::Open {
            document,
            path,
            text,
            problems,
        } => {
            let extension = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let Ok(uri) = file_uri(&path) else {
                return Next::Nothing;
            };
            documents.insert(
                document,
                Document {
                    uri,
                    language: (server.language)(&extension),
                    version: 1,
                    text: Text::Later(text),
                    sent: None,
                    problems,
                    due: Some(Instant::now()),
                },
            );
            Next::Nothing
        }
        CodeCommand::Change {
            document,
            version,
            text,
        } => {
            if let Some(document) = documents.get_mut(&document) {
                document.version = version;
                document.text = Text::Later(text);
                document.due = Some(Instant::now() + limits.settle);
            }
            Next::Nothing
        }
        CodeCommand::Close { document } => match documents.remove(&document) {
            Some(document) if document.sent.is_some() => Next::Closed(document.uri),
            _ => Next::Nothing,
        },
        CodeCommand::Request {
            id,
            document,
            method,
            params,
            reply,
        } => Next::Ask(Question {
            id,
            document,
            method,
            params,
            reply,
        }),
        CodeCommand::Cancel { id } => Next::Cancel(id),
    }
}

/// Who waits for an answer of the server.
enum Asker {
    Editor {
        id: u64,
        document: u64,
        version: i32,
        /// Taken when the asker is gone.
        reply: Option<oneshot::Sender<CodeReply>>,
    },
    Problems {
        document: u64,
        version: i32,
    },
}

struct Connection {
    outgoing: mpsc::UnboundedSender<Value>,
    pending: HashMap<i64, (Asker, Instant)>,
    next: i64,
}

impl Connection {
    fn notify(&self, method: &str, params: Value) {
        let _ = self
            .outgoing
            .send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn request(&mut self, method: &str, params: Value) -> i64 {
        self.next += 1;
        let _ = self
            .outgoing
            .send(json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}));
        self.next
    }

    fn ask(&mut self, method: &str, params: Value, asker: Asker, limits: Limits) {
        let id = self.request(method, params);
        self.pending
            .insert(id, (asker, Instant::now() + limits.answer));
    }

    fn cancel(&self, id: i64) {
        self.notify("$/cancelRequest", json!({"id": id}));
    }

    /// Gives the server the text of a document, if it has an older one.
    fn sync(&self, document: &mut Document) {
        let version = document.version;
        match document.sent {
            Some(sent) if sent == version => return,
            // The whole text: the editor opens files up to 2 MB.
            Some(_) => self.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": document.uri, "version": version},
                    "contentChanges": [{"text": document.text.get()}],
                }),
            ),
            None => self.notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": document.uri,
                    "languageId": document.language,
                    "version": version,
                    "text": document.text.get(),
                }}),
            ),
        }
        document.sent = Some(version);
    }
}

async fn run(
    process: Process,
    server: &Server,
    root: &std::path::Path,
    limits: Limits,
    commands: &mut mpsc::UnboundedReceiver<CodeCommand>,
    documents: &mut Documents,
    phase: &watch::Sender<CodePhase>,
) -> End {
    let Process {
        mut input,
        output,
        exit,
        ..
    } = process;
    let (outgoing, mut to_write) = mpsc::unbounded_channel::<Value>();
    let (incoming, mut messages) = mpsc::channel::<Result<Value>>(64);
    // Both end with this function: their channels close, or the process does.
    let writer = AbortOnDrop(tokio::spawn(async move {
        while let Some(message) = to_write.recv().await {
            let body = message.to_string();
            let head = format!("Content-Length: {}\r\n\r\n", body.len());
            input.write_all(head.as_bytes()).await?;
            input.write_all(body.as_bytes()).await?;
            input.flush().await?;
        }
        std::io::Result::Ok(())
    }));
    let reader = AbortOnDrop(tokio::spawn(async move {
        let mut output = BufReader::new(output);
        loop {
            let message = read(&mut output).await;
            let last = message.is_err();
            if incoming.send(message).await.is_err() || last {
                return;
            }
        }
    }));
    let mut connection = Connection {
        outgoing,
        pending: HashMap::new(),
        next: 0,
    };
    let mut exit = exit;

    let pulls = match greet(&mut connection, &mut messages, server, root, limits).await {
        Ok(pulls) => pulls,
        Err(error) => return End::Lost(error),
    };
    for document in documents.values_mut() {
        connection.sync(document);
        document.due = Some(Instant::now());
    }
    let _ = phase.send(CodePhase::Running);
    info!(event = "language.running", server = server.id);

    let end = loop {
        let due = pulls
            .then(|| documents.values().filter_map(|document| document.due).min())
            .flatten();
        let late = connection.pending.values().map(|(_, until)| *until).min();
        tokio::select! {
            biased;
            command = commands.recv() => {
                let Some(command) = command else { break End::Closed };
                match note(command, server, documents, limits) {
                    Next::Nothing => {}
                    Next::Closed(uri) => connection.notify(
                        "textDocument/didClose",
                        json!({"textDocument": {"uri": uri}}),
                    ),
                    Next::Ask(question) => {
                        // The answer may depend on every open document.
                        for document in documents.values_mut() {
                            connection.sync(document);
                        }
                        if let Some(document) = documents.get(&question.document) {
                            let asker = Asker::Editor {
                                id: question.id,
                                document: question.document,
                                version: document.version,
                                reply: Some(question.reply),
                            };
                            connection.ask(question.method, question.params, asker, limits);
                        }
                    }
                    Next::Cancel(gone) => {
                        let found = connection.pending.iter_mut().find_map(|(key, (asker, _))| {
                            match asker {
                                Asker::Editor { id, reply, .. } if *id == gone => {
                                    reply.take().map(|_| *key)
                                }
                                _ => None,
                            }
                        });
                        if let Some(key) = found {
                            connection.cancel(key);
                        }
                    }
                }
                // Without a pull nobody would send a text that nobody asks about.
                if !pulls {
                    for document in documents.values_mut() {
                        connection.sync(document);
                    }
                }
            }
            message = messages.recv() => match message {
                Some(Ok(message)) => receive(message, server, &mut connection, documents),
                Some(Err(error)) => break End::Lost(error),
                None => break End::Lost(anyhow::anyhow!(t::server_ended(server.name))),
            },
            _ = &mut exit => {
                break End::Lost(anyhow::anyhow!(t::server_ended(server.name)));
            }
            _ = wait(due) => pull(&mut connection, documents, limits),
            _ = wait(late) => {
                break End::Lost(anyhow::anyhow!(t::server_hangs(server.name)));
            }
        }
    };
    if let End::Closed = end {
        // Without `params`: the TypeScript server refuses even an empty one.
        connection.next += 1;
        let id = connection.next;
        let bye = json!({"jsonrpc": "2.0", "id": id, "method": "shutdown"});
        let _ = connection.outgoing.send(bye);
        let orderly = async {
            while let Some(Ok(message)) = messages.recv().await {
                if message["id"] == id && message.get("method").is_none() {
                    break;
                }
            }
            let _ = connection
                .outgoing
                .send(json!({"jsonrpc": "2.0", "method": "exit"}));
            drop(connection);
            let _ = exit.await;
        };
        // Otherwise the process is killed as its guard drops here.
        let _ = timeout(limits.farewell, orderly).await;
    }
    drop((writer, reader));
    end
}

struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn wait(until: Option<Instant>) {
    match until {
        Some(until) => sleep_until(until).await,
        None => std::future::pending().await,
    }
}

/// The handshake. True: the server tells problems when it is asked.
async fn greet(
    connection: &mut Connection,
    messages: &mut mpsc::Receiver<Result<Value>>,
    server: &Server,
    root: &std::path::Path,
    limits: Limits,
) -> Result<bool> {
    let uri = file_uri(root)?;
    let id = connection.request(
        "initialize",
        json!({
            // The server ends by itself when this process is gone.
            "processId": std::process::id(),
            "clientInfo": {"name": "Better Code"},
            // The messages about problems, where the server has them.
            "locale": match bc_i18n::lang() {
                bc_i18n::Lang::English => "en",
                bc_i18n::Lang::Polish => "pl",
            },
            "rootUri": uri,
            "workspaceFolders": [{"uri": uri, "name": root.file_name().map(|n| n.to_string_lossy())}],
            "initializationOptions": {"userPreferences": (server.settings)()},
            "capabilities": {
                "general": {"positionEncodings": ["utf-16"]},
                "workspace": {
                    "configuration": true,
                    "workspaceFolders": true,
                    "diagnostics": {"refreshSupport": true},
                    // Text only. Files are not created or moved by a server.
                    "workspaceEdit": {"documentChanges": true},
                },
                "textDocument": {
                    "synchronization": {},
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "definition": {"linkSupport": true},
                    "diagnostic": {},
                    "publishDiagnostics": {"versionSupport": true, "tagSupport": {"valueSet": [1, 2]}},
                    "completion": {
                        "contextSupport": true,
                        "completionItem": {
                            "snippetSupport": false,
                            "insertReplaceSupport": false,
                            "deprecatedSupport": true,
                            "tagSupport": {"valueSet": [1]},
                            "labelDetailsSupport": true,
                            "documentationFormat": ["markdown", "plaintext"],
                            "resolveSupport": {
                                "properties": ["documentation", "detail", "additionalTextEdits"],
                            },
                        },
                    },
                    "signatureHelp": {
                        "contextSupport": true,
                        "signatureInformation": {
                            "documentationFormat": ["plaintext", "markdown"],
                            "parameterInformation": {"labelOffsetSupport": true},
                            "activeParameterSupport": true,
                        },
                    },
                    "references": {},
                    "codeAction": {
                        "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix", "source"]}},
                        "dataSupport": true,
                        "resolveSupport": {"properties": ["edit"]},
                    },
                    "rename": {"prepareSupport": true},
                },
            },
        }),
    );
    let answer = timeout(limits.answer, async {
        loop {
            let message = messages.recv().await;
            let message = message.with_context(|| t::server_ended(server.name))??;
            if message.get("method").is_some() {
                reply(&message, server, connection);
            } else if message["id"] == id {
                return Result::<_>::Ok(message);
            }
        }
    })
    .await
    .with_context(|| t::server_hangs(server.name))??;
    if answer.get("error").is_some() {
        bail!(t::server_refused(server.name));
    }
    let capabilities = &answer["result"]["capabilities"];
    let encoding = capabilities["positionEncoding"].as_str();
    ensure!(
        encoding.is_none_or(|encoding| encoding == "utf-16"),
        t::server_refused(server.name)
    );
    connection.notify("initialized", json!({}));
    Ok(capabilities["diagnosticProvider"].is_object())
}

/// Asks for the problems of documents that rested for a moment.
fn pull(connection: &mut Connection, documents: &mut Documents, limits: Limits) {
    let now = Instant::now();
    for (id, document) in documents {
        if document.due.is_none_or(|due| due > now) {
            continue;
        }
        document.due = None;
        // The answer about an older text is of no use.
        for (key, (asker, _)) in &connection.pending {
            if matches!(asker, Asker::Problems { document, .. } if document == id) {
                connection.cancel(*key);
            }
        }
        connection.sync(document);
        let asker = Asker::Problems {
            document: *id,
            version: document.version,
        };
        let params = json!({"textDocument": {"uri": document.uri}});
        connection.ask("textDocument/diagnostic", params, asker, limits);
    }
}

fn receive(
    mut message: Value,
    server: &Server,
    connection: &mut Connection,
    documents: &mut Documents,
) {
    match message["method"].as_str() {
        Some("workspace/diagnostic/refresh") => {
            for document in documents.values_mut() {
                document.due = Some(Instant::now());
            }
            return reply(&message, server, connection);
        }
        // Servers that send problems by themselves.
        Some("textDocument/publishDiagnostics") => {
            let mut params = message["params"].take();
            let Some(document) = documents
                .values()
                .find(|document| params["uri"].as_str() == Some(document.uri.as_str()))
            else {
                return;
            };
            let about = params["version"].as_i64();
            if about.is_none_or(|version| version == i64::from(document.version))
                && let Ok(items) = serde_json::from_value(params["diagnostics"].take())
            {
                let version = document.version;
                let _ = document.problems.send(CodeProblems { version, items });
            }
            return;
        }
        Some(_) => return reply(&message, server, connection),
        None => {}
    }
    let Some((asker, _)) = message["id"]
        .as_i64()
        .and_then(|id| connection.pending.remove(&id))
    else {
        return;
    };
    let failed = message.get("error").is_some();
    let mut result = message["result"].take();
    let current = |document: &u64, version: i32| {
        documents
            .get(document)
            .filter(|document| document.version == version)
    };
    match asker {
        Asker::Editor {
            document,
            version,
            reply,
            ..
        } => {
            if let Some(reply) = reply {
                let fresh = !failed && current(&document, version).is_some();
                let _ = reply.send(if fresh { Ok(result) } else { Err(NoAnswer) });
            }
        }
        Asker::Problems { document, version } => {
            if let Some(document) = current(&document, version)
                && !failed
                && result["kind"] != "unchanged"
                && let Ok(items) = serde_json::from_value(result["items"].take())
            {
                let _ = document.problems.send(CodeProblems { version, items });
            }
        }
    }
}

/// Answers what the server asks us. Notifications need no answer.
fn reply(message: &Value, server: &Server, connection: &Connection) {
    let Some(id) = message.get("id") else { return };
    let result = match message["method"].as_str().unwrap_or_default() {
        "workspace/configuration" => {
            let count = message["params"]["items"].as_array().map_or(0, Vec::len);
            Ok(json!(vec![(server.settings)(); count]))
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create"
        | "window/showMessageRequest"
        | "workspace/diagnostic/refresh" => Ok(Value::Null),
        // Files change only through the editor, after the user's choice.
        "workspace/applyEdit" => Ok(json!({"applied": false})),
        _ => Err(json!({"code": -32601, "message": "not supported"})),
    };
    let _ = connection.outgoing.send(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
    });
}

/// One message. The end of the stream is an error.
pub(super) async fn read(output: &mut BufReader<impl AsyncRead + Unpin>) -> Result<Value> {
    let mut length = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        // A header of a working server is short.
        let read = (&mut *output)
            .take(1024)
            .read_until(b'\n', &mut line)
            .await?;
        ensure!(read > 0 && line.ends_with(b"\n"), "the stream ended");
        let text = std::str::from_utf8(&line)?.trim();
        if text.is_empty() {
            break;
        }
        if let Some((name, value)) = text.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    let length = length.context("no length of the message")?;
    ensure!(length <= MESSAGE_LIMIT, "the message is too long");
    let mut body = vec![0; length];
    output.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}
