//! Against a server made here: the test reads every message and answers it.
use super::{SERVERS, server as client};
use bc_engine::{
    CodeDocument, CodePhase, CodeProblems, CodeProject, Process,
    language::{file_uri, lsp},
};
use client::Limits;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf},
    sync::{mpsc, oneshot},
    time::timeout,
};

const SOON: Duration = Duration::from_secs(5);

/// One process of the fake server.
struct Fake {
    input: BufReader<ReadHalf<DuplexStream>>,
    output: WriteHalf<DuplexStream>,
    /// Sending ends the process.
    end: Option<oneshot::Sender<()>>,
    /// Resolves when our side let the process go.
    gone: oneshot::Receiver<()>,
}

impl Fake {
    async fn read(&mut self) -> Value {
        timeout(SOON, client::read(&mut self.input))
            .await
            .expect("a message")
            .unwrap()
    }

    /// The next message with this method; answers to us are skipped.
    async fn expect(&mut self, method: &str) -> Value {
        let message = self.read().await;
        assert_eq!(message["method"], method, "{message}");
        message
    }

    async fn send(&mut self, message: Value) {
        let body = message.to_string();
        let head = format!("Content-Length: {}\r\n\r\n", body.len());
        self.output.write_all(head.as_bytes()).await.unwrap();
        // In two parts, as a pipe may deliver it.
        let (a, b) = body.as_bytes().split_at(body.len() / 2);
        self.output.write_all(a).await.unwrap();
        tokio::task::yield_now().await;
        self.output.write_all(b).await.unwrap();
    }

    async fn answer(&mut self, request: &Value, result: Value) {
        let id = request["id"].clone();
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}))
            .await;
    }

    async fn greet(&mut self) {
        let request = self.expect("initialize").await;
        let encodings = &request["params"]["capabilities"]["general"]["positionEncodings"];
        assert_eq!(encodings, &json!(["utf-16"]));
        assert_eq!(request["params"]["processId"], std::process::id());
        let capabilities = json!({"capabilities": {
            "positionEncoding": "utf-16",
            "diagnosticProvider": {"interFileDependencies": true},
        }});
        self.answer(&request, capabilities).await;
        self.expect("initialized").await;
    }
}

struct Trial {
    project: Option<CodeProject>,
    processes: mpsc::UnboundedReceiver<Fake>,
    launches: Arc<AtomicUsize>,
}

fn limits() -> Limits {
    Limits {
        restarts: 2,
        window: Duration::from_secs(60),
        pause: Duration::from_millis(5),
        answer: Duration::from_secs(30),
        farewell: Duration::from_millis(300),
        settle: Duration::from_millis(5),
    }
}

impl Trial {
    fn new(limits: Limits) -> Self {
        let (sender, processes) = mpsc::unbounded_channel();
        let launches = Arc::new(AtomicUsize::new(0));
        let counter = launches.clone();
        let launch = move || {
            counter.fetch_add(1, Ordering::SeqCst);
            let (ours, theirs) = tokio::io::duplex(64 * 1024);
            let (output, input) = tokio::io::split(ours);
            let (read, write) = tokio::io::split(theirs);
            let (end, ended) = oneshot::channel::<()>();
            let (held, gone) = oneshot::channel::<()>();
            sender
                .send(Fake {
                    input: BufReader::new(read),
                    output: write,
                    end: Some(end),
                    gone,
                })
                .unwrap();
            Ok(Process {
                directory: PathBuf::new(),
                input: Box::new(input),
                output: Box::new(output),
                exit: Box::pin(async move {
                    let _held = held;
                    let _ = ended.await;
                    Err(std::io::Error::other("ended"))
                }),
            })
        };
        Self {
            project: Some(client::start(Arc::new(launch), &SERVERS[0], root(), limits)),
            processes,
            launches,
        }
    }

    async fn process(&mut self) -> Fake {
        timeout(SOON, self.processes.recv()).await.unwrap().unwrap()
    }

    fn open(
        &self,
        name: &str,
        text: &str,
    ) -> (CodeDocument, mpsc::UnboundedReceiver<CodeProblems>) {
        let text = text.to_owned();
        let project = self.project.as_ref().unwrap();
        project.open(root().join(name), Box::new(move || text))
    }

    async fn phase(&self, wanted: impl Fn(&CodePhase) -> bool) -> CodePhase {
        let mut phase = self.project.as_ref().unwrap().phase();
        let found = timeout(SOON, phase.wait_for(wanted)).await;
        found.expect("the phase").unwrap().clone()
    }
}

fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\projekt żółw"
    } else {
        "/projekt żółw"
    })
}

fn change(document: &CodeDocument, text: &'static str) {
    document.change(Box::new(move || text.to_owned()));
}

fn hover(character: u32) -> lsp::HoverParams {
    lsp::HoverParams {
        text_document_position_params: lsp::TextDocumentPositionParams {
            text_document: lsp::TextDocumentIdentifier {
                uri: file_uri(&root().join("a.ts")).unwrap(),
            },
            position: lsp::Position::new(0, character),
        },
        work_done_progress_params: Default::default(),
    }
}

fn typed(text: &str) -> Value {
    json!({"contents": {"kind": "markdown", "value": text}})
}

#[tokio::test]
async fn messages_keep_the_order_of_the_editor() {
    let mut trial = Trial::new(limits());
    let mut server = trial.process().await;
    let (document, mut problems) = trial.open("a.ts", "const ż = '🦀';");
    server.greet().await;
    let open = server.expect("textDocument/didOpen").await;
    let sent = &open["params"]["textDocument"];
    assert_eq!(sent["text"], "const ż = '🦀';");
    assert_eq!(sent["languageId"], "typescript");
    assert!(
        sent["uri"]
            .as_str()
            .unwrap()
            .ends_with("projekt%20%C5%BC%C3%B3%C5%82w/a.ts")
    );
    let pull = server.expect("textDocument/diagnostic").await;
    server
        .answer(
            &pull,
            json!({"kind": "full", "items": [{
                "range": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 7}},
                "severity": 1, "message": "błąd 🦀",
            }]}),
        )
        .await;
    let found = timeout(SOON, problems.recv()).await.unwrap().unwrap();
    assert_eq!(
        (found.version, found.items[0].message.as_str()),
        (1, "błąd 🦀")
    );

    // The text goes before the question about it, and only the last text.
    for text in ["x", "xy", "const w = 1;"] {
        change(&document, text);
    }
    let answer = tokio::spawn(document.ask::<lsp::request::HoverRequest>(hover(6)));
    // A pull may come first when the pauses are so short.
    let mut asked = loop {
        let message = server.read().await;
        match message["method"].as_str().unwrap() {
            "textDocument/didChange" => {
                assert_eq!(message["params"]["textDocument"]["version"], 4);
                let changes = &message["params"]["contentChanges"];
                assert_eq!(changes, &json!([{"text": "const w = 1;"}]));
            }
            "textDocument/hover" => break message,
            "textDocument/diagnostic" => {}
            other => panic!("{other}"),
        }
    };
    assert_eq!(
        asked["params"]["position"].take(),
        json!({"line": 0, "character": 6})
    );
    server.answer(&asked, typed("const w: number")).await;
    let hover = answer.await.unwrap().unwrap().unwrap();
    let lsp::HoverContents::Markup(markup) = hover.contents else {
        panic!()
    };
    assert_eq!(markup.value, "const w: number");
}

#[tokio::test]
async fn a_late_answer_is_not_about_the_new_text() {
    let mut trial = Trial::new(Limits {
        settle: Duration::from_secs(60),
        ..limits()
    });
    let mut server = trial.process().await;
    let (document, mut problems) = trial.open("a.ts", "one");
    server.greet().await;
    server.expect("textDocument/didOpen").await;
    let pull = server.expect("textDocument/diagnostic").await;
    let answer = tokio::spawn(document.ask::<lsp::request::HoverRequest>(hover(0)));
    let asked = server.expect("textDocument/hover").await;
    change(&document, "two");
    // The new question proves that the change has arrived.
    let newer = tokio::spawn(document.ask::<lsp::request::HoverRequest>(hover(0)));
    server.expect("textDocument/didChange").await;
    let second = server.expect("textDocument/hover").await;
    server
        .answer(&pull, json!({"kind": "full", "items": []}))
        .await;
    server.answer(&asked, typed("one")).await;
    server.answer(&second, typed("two")).await;
    assert!(answer.await.unwrap().is_err());
    assert!(newer.await.unwrap().unwrap().is_some());
    assert!(problems.try_recv().is_err());

    // A question about one document follows the text of every other.
    let (_other, _) = trial.open("b.ts", "unsaved");
    let question = tokio::spawn(document.ask::<lsp::request::HoverRequest>(hover(0)));
    let open = server.expect("textDocument/didOpen").await;
    assert_eq!(open["params"]["textDocument"]["text"], "unsaved");
    let asked = server.expect("textDocument/hover").await;
    server.answer(&asked, Value::Null).await;
    assert!(question.await.unwrap().unwrap().is_none());
    server.expect("textDocument/diagnostic").await;

    // Nobody waits any more: the server may stop looking.
    let dropped = document.ask::<lsp::request::HoverRequest>(hover(0));
    let asked = server.expect("textDocument/hover").await;
    drop(dropped);
    let cancel = server.expect("$/cancelRequest").await;
    assert_eq!(cancel["params"]["id"], asked["id"]);
}

#[tokio::test]
async fn proposals_and_names_are_about_one_text() {
    let mut trial = Trial::new(Limits {
        settle: Duration::from_secs(60),
        ..limits()
    });
    let mut server = trial.process().await;
    let (document, _problems) = trial.open("a.ts", "ar");
    server.greet().await;
    server.expect("textDocument/didOpen").await;
    server.expect("textDocument/diagnostic").await;
    let place = |character| hover(character).text_document_position_params;
    let complete = |character| lsp::CompletionParams {
        text_document_position: place(character),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
        context: None,
    };
    let list = |label: &str| json!({"isIncomplete": false, "items": [{"label": label, "data": {"żółw": "🦀"}}]});

    // A letter typed before the answer makes the proposals old.
    let old = tokio::spawn(document.ask::<lsp::request::Completion>(complete(2)));
    let asked = server.expect("textDocument/completion").await;
    change(&document, "are");
    let new = tokio::spawn(document.ask::<lsp::request::Completion>(complete(3)));
    let sent = server.expect("textDocument/didChange").await;
    assert_eq!(sent["params"]["contentChanges"][0]["text"], "are");
    let again = server.expect("textDocument/completion").await;
    server.answer(&asked, list("arc")).await;
    server.answer(&again, list("area")).await;
    assert!(old.await.unwrap().is_err());
    let Some(lsp::CompletionResponse::List(found)) = new.await.unwrap().unwrap() else {
        panic!()
    };
    assert_eq!(found.items[0].label, "area");

    // What the server put in an item comes back to it.
    let item = found.items[0].clone();
    let resolved = tokio::spawn(document.ask::<lsp::request::ResolveCompletionItem>(item));
    let asked = server.expect("completionItem/resolve").await;
    assert_eq!(asked["params"]["data"], json!({"żółw": "🦀"}));
    let edit = json!({"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "newText": "import"});
    server
        .answer(
            &asked,
            json!({"label": "area", "additionalTextEdits": [edit]}),
        )
        .await;
    let resolved = resolved.await.unwrap().unwrap();
    assert_eq!(
        resolved.additional_text_edits.unwrap()[0].new_text,
        "import"
    );

    // The server refuses to rename here.
    let refused = tokio::spawn(document.ask::<lsp::request::PrepareRenameRequest>(place(0)));
    let asked = server.expect("textDocument/prepareRename").await;
    server
        .send(json!({"jsonrpc": "2.0", "id": asked["id"], "error": {"code": -32803, "message": "no"}}))
        .await;
    assert!(refused.await.unwrap().is_err());
}

#[tokio::test]
async fn the_server_gets_its_answers() {
    let mut trial = Trial::new(limits());
    let mut server = trial.process().await;
    let (_document, mut problems) = trial.open("a.ts", "one");
    server.greet().await;
    server.expect("textDocument/didOpen").await;
    server.expect("textDocument/diagnostic").await;
    let ask = |id: &str, method: &str, params: Value| json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    let items = json!({"items": [{"section": "typescript"}, {"section": "editor"}]});
    server
        .send(ask("c", "workspace/configuration", items))
        .await;
    let settings = server.read().await;
    assert_eq!(settings["id"], "c");
    assert_eq!(settings["result"].as_array().unwrap().len(), 2);
    assert_eq!(
        settings["result"][0]["disableAutomaticTypeAcquisition"],
        true
    );
    server
        .send(ask("e", "workspace/applyEdit", json!({})))
        .await;
    assert_eq!(server.read().await["result"]["applied"], false);
    server.send(ask("x", "unknown/method", json!({}))).await;
    assert_eq!(server.read().await["error"]["code"], -32601);

    // Another file changed: the problems are looked for again.
    server
        .send(ask("r", "workspace/diagnostic/refresh", Value::Null))
        .await;
    let seen = [
        server.read().await,
        server.read().await,
        server.read().await,
    ];
    assert!(
        seen.iter()
            .any(|message| message["method"] == "textDocument/diagnostic")
    );

    // Problems sent without being asked, about this version and an old one.
    let uri = file_uri(&root().join("a.ts")).unwrap();
    for (version, message) in [(0, "old"), (1, "new")] {
        let range =
            json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}});
        let params = json!({"uri": uri, "version": version, "diagnostics": [{"range": range, "message": message}]});
        server
            .send(json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params}))
            .await;
    }
    let found = timeout(SOON, problems.recv()).await.unwrap().unwrap();
    assert_eq!(found.items[0].message, "new");
}

#[tokio::test]
async fn it_starts_again_with_the_new_text_but_not_forever() {
    let mut trial = Trial::new(limits());
    let (document, _problems) = trial.open("a.ts", "one");
    let mut server = trial.process().await;
    server.greet().await;
    server.expect("textDocument/didOpen").await;
    server.expect("textDocument/diagnostic").await;
    let lost = tokio::spawn(document.ask::<lsp::request::HoverRequest>(hover(0)));
    server.expect("textDocument/hover").await;
    drop(server);
    assert!(timeout(SOON, lost).await.unwrap().unwrap().is_err());

    change(&document, "two");
    let mut server = trial.process().await;
    server.greet().await;
    let open = server.expect("textDocument/didOpen").await;
    assert_eq!(open["params"]["textDocument"]["text"], "two");
    assert_eq!(open["params"]["textDocument"]["version"], 2);
    trial.phase(|phase| *phase == CodePhase::Running).await;

    server.end.take().unwrap().send(()).unwrap();
    // The third one does not even greet.
    drop(trial.process().await);
    let failed = trial
        .phase(|phase| matches!(phase, CodePhase::Failed(_)))
        .await;
    assert!(matches!(failed, CodePhase::Failed(reason) if !reason.is_empty()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(trial.launches.load(Ordering::SeqCst), 3);
    // Questions are answered at once, and typing has nothing to wait for.
    change(&document, "three");
    let refused = document.ask::<lsp::request::HoverRequest>(hover(0));
    assert!(timeout(SOON, refused).await.unwrap().is_err());
}

#[tokio::test]
async fn a_hanging_server_is_replaced() {
    let mut trial = Trial::new(Limits {
        answer: Duration::from_millis(100),
        ..limits()
    });
    let (_document, _problems) = trial.open("a.ts", "one");
    let mut server = trial.process().await;
    server.greet().await;
    server.expect("textDocument/didOpen").await;
    server.expect("textDocument/diagnostic").await;
    timeout(SOON, &mut server.gone).await.unwrap().unwrap_err();
    trial.process().await.greet().await;
}

#[tokio::test]
async fn closing_the_project_ends_the_process() {
    // Orderly.
    let mut trial = Trial::new(limits());
    let (document, problems) = trial.open("a.ts", "one");
    let mut server = trial.process().await;
    server.greet().await;
    server.expect("textDocument/didOpen").await;
    server.expect("textDocument/diagnostic").await;
    drop((document, problems));
    server.expect("textDocument/didClose").await;
    trial.project = None;
    let shutdown = server.expect("shutdown").await;
    assert!(shutdown.get("params").is_none());
    server.answer(&shutdown, Value::Null).await;
    server.expect("exit").await;
    server.end.take().unwrap().send(()).unwrap();
    timeout(SOON, server.gone).await.unwrap().unwrap_err();

    // A server that does not listen is killed.
    let mut trial = Trial::new(limits());
    let mut server = trial.process().await;
    server.greet().await;
    trial.project = None;
    timeout(SOON, server.gone).await.unwrap().unwrap_err();
    assert_eq!(trial.launches.load(Ordering::SeqCst), 1);
}

#[test]
fn every_server_says_the_language_of_its_files() {
    let language = SERVERS[0].language;
    for (extension, name) in [
        ("ts", "typescript"),
        ("mts", "typescript"),
        ("tsx", "typescriptreact"),
        ("js", "javascript"),
        ("jsx", "javascriptreact"),
    ] {
        assert!(SERVERS[0].extensions.contains(&extension));
        assert_eq!(language(extension), name);
    }
}
