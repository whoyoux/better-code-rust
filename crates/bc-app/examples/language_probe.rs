//! Installs the pinned TypeScript server and asks it what the editor asks
//! (PNL-16). `scripts/tests/without-node.sh` runs it without Node.js; set
//! `BETTER_CODE_AGENTS_DIR` to a disposable folder.
//!
//! Optional arguments: a project, a file in it and a word in the file. Then
//! it only reports times and memory for that project.
use anyhow::{Context, Result, bail, ensure};
use bc_engine::{
    CodeDocument, CodePhase, CodeProject, EngineHandle, InstallEvent, MemoryStore,
    language::{file_uri, inside, lsp, uri_file},
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};

const ID: &str = "typescript";
const LONG: Duration = Duration::from_secs(60);

async fn install(engine: &EngineHandle) -> Result<PathBuf> {
    let plan = engine.language_plan(ID)?;
    println!("{} {} from {}", plan.version, plan.size, plan.publisher);
    for file in &plan.files {
        println!("  {} {}", file.url, file.checksum);
    }
    let folder = plan.target.clone();
    if engine.languages().await?.0[0].installed.is_none() {
        let start = Instant::now();
        let mut installation = engine.install(plan);
        loop {
            match installation.events.recv().await.context("no result")? {
                InstallEvent::Finished(result) => break result.map_err(anyhow::Error::msg)?,
                InstallEvent::Stage(_) | InstallEvent::Output(_) => {}
            }
        }
        println!("installed in {} ms", start.elapsed().as_millis());
    }
    ensure!(engine.languages().await?.0[0].installed.is_some());
    Ok(folder)
}

/// Memory in KiB of every process whose program is in `folder`.
fn processes(folder: &Path) -> Result<Vec<u64>> {
    let output = if cfg!(windows) {
        Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq tsc.exe", "/FO", "CSV", "/NH"])
            .output()?
    } else {
        Command::new("ps")
            .args(["-axo", "rss=,command="])
            .output()?
    };
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    Ok(if cfg!(windows) {
        text.lines()
            .filter(|line| line.contains("tsc.exe"))
            .map(|line| {
                let memory = line.rsplit("\",\"").next().unwrap_or_default();
                let digits: String = memory.chars().filter(char::is_ascii_digit).collect();
                digits.parse().unwrap_or(0)
            })
            .collect()
    } else {
        let folder = folder.display().to_string();
        text.lines()
            .filter_map(|line| line.trim().split_once(' '))
            .filter(|(_, command)| command.trim().starts_with(&folder))
            .map(|(memory, _)| memory.parse().unwrap_or(0))
            .collect()
    })
}

struct Project {
    root: PathBuf,
    code: CodeProject,
}

impl Project {
    fn about(&self, file: &str, text: &str, word: &str) -> Result<lsp::TextDocumentPositionParams> {
        let at = text.find(word).context("the word is missing")?;
        let before = &text[..at];
        let line = before.matches('\n').count() as u32;
        let column = before.rsplit('\n').next().unwrap_or_default();
        Ok(lsp::TextDocumentPositionParams {
            text_document: lsp::TextDocumentIdentifier {
                uri: file_uri(&self.root.join(file))?,
            },
            position: lsp::Position::new(line, column.encode_utf16().count() as u32),
        })
    }

    async fn hover(
        &self,
        document: &CodeDocument,
        file: &str,
        text: &str,
        word: &str,
    ) -> Result<String> {
        let answer = timeout(
            LONG,
            document.ask::<lsp::request::HoverRequest>(lsp::HoverParams {
                text_document_position_params: self.about(file, text, word)?,
                work_done_progress_params: Default::default(),
            }),
        )
        .await??;
        match answer.context("no type")?.contents {
            lsp::HoverContents::Markup(markup) => Ok(markup.value),
            other => bail!("{other:?}"),
        }
    }

    async fn definition(
        &self,
        document: &CodeDocument,
        file: &str,
        text: &str,
        word: &str,
    ) -> Result<(PathBuf, u32)> {
        let answer = timeout(
            LONG,
            document.ask::<lsp::request::GotoDefinition>(lsp::GotoDefinitionParams {
                text_document_position_params: self.about(file, text, word)?,
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            }),
        )
        .await??;
        let (uri, range) = match answer.context("no definition")? {
            lsp::GotoDefinitionResponse::Link(links) => {
                let link = links.into_iter().next().context("no definition")?;
                (link.target_uri, link.target_selection_range)
            }
            lsp::GotoDefinitionResponse::Array(places) => {
                let place = places.into_iter().next().context("no definition")?;
                (place.uri, place.range)
            }
            lsp::GotoDefinitionResponse::Scalar(place) => (place.uri, place.range),
        };
        Ok((uri_file(&uri).context("not a file")?, range.start.line))
    }
}

async fn gone(folder: &Path) -> Result<()> {
    let start = Instant::now();
    while !processes(folder)?.is_empty() {
        ensure!(
            start.elapsed() < Duration::from_secs(10),
            "the server is still running"
        );
        sleep(Duration::from_millis(50)).await;
    }
    println!("the process ended after {} ms", start.elapsed().as_millis());
    Ok(())
}

async fn measure(
    engine: &EngineHandle,
    folder: &Path,
    root: &str,
    file: &str,
    word: &str,
) -> Result<()> {
    let root = PathBuf::from(root);
    let text = std::fs::read_to_string(root.join(file))?;
    let start = Instant::now();
    engine.trust(root.clone()).await?;
    let code = engine.start_language(ID, root.clone())?;
    let project = Project { root, code };
    let sent = text.clone();
    let (document, mut problems) = project
        .code
        .open(project.root.join(file), Box::new(move || sent));
    let hover = project.hover(&document, file, &text, word).await?;
    println!(
        "first type after {} ms: {hover}",
        start.elapsed().as_millis()
    );
    let found = timeout(LONG, problems.recv())
        .await?
        .context("no problems")?;
    println!(
        "{} problems after {} ms",
        found.items.len(),
        start.elapsed().as_millis()
    );
    let mut times = Vec::new();
    for _ in 0..20 {
        let sent = text.clone();
        document.change(Box::new(move || sent));
        let start = Instant::now();
        project.hover(&document, file, &text, word).await?;
        times.push(start.elapsed().as_secs_f64() * 1_000.);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "type after a change: median {:.1} ms, worst {:.1} ms",
        times[10], times[19]
    );
    println!("memory: {:?} KiB", processes(folder)?);
    drop((document, project));
    gone(folder).await
}

async fn check(engine: &EngineHandle, folder: &Path) -> Result<()> {
    let dir = tempfile::tempdir()?;
    // Letters of two bytes in the path, as in a Polish user's folder.
    let root = dir.path().canonicalize()?.join("projekt żółw");
    #[cfg(windows)]
    let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
    std::fs::create_dir_all(&root)?;
    let put = |name: &str, text: &str| std::fs::write(root.join(name), text);
    put(
        "tsconfig.json",
        r#"{"compilerOptions": {"strict": true, "module": "esnext"}}"#,
    )?;
    put(
        "shapes.ts",
        "/** A circle. */\nexport interface Circle {\n  radius: number;\n}\n\nexport function area(circle: Circle): number {\n  return Math.PI * circle.radius ** 2;\n}\n",
    )?;
    put("main.ts", "export {};\n")?;
    // A package without types: the server must not download any.
    put("package.json", r#"{"dependencies": {"lodash": "4.17.21"}}"#)?;
    std::fs::create_dir_all(root.join("node_modules").join("lodash"))?;
    put(
        "node_modules/lodash/package.json",
        r#"{"name": "lodash", "version": "4.17.21", "main": "index.js"}"#,
    )?;
    put("node_modules/lodash/index.js", "module.exports = {};\n")?;

    engine.trust(root.clone()).await?;
    let code = engine.start_language(ID, root.clone())?;
    let mut phase = code.phase();
    let project = Project {
        root: root.clone(),
        code,
    };
    // Not on disk: the server sees the text of the editor.
    let text = "import { area, type Circle } from \"./shapes\";\nconst żółw = \"🦀\"; const wynik = area({ radius: 2 });\nconst zły: string = wynik;\nexport const lista = [wynik].map((x) => x.toFixed(żółw.length));\n";
    let (document, mut problems) = project
        .code
        .open(root.join("main.ts"), Box::new(move || text.to_owned()));
    let hover = project.hover(&document, "main.ts", text, "wynik").await?;
    ensure!(hover.contains("const wynik: number"), "{hover}");
    println!("the type of unsaved text: ok");
    let found = timeout(LONG, problems.recv())
        .await?
        .context("no problems")?;
    let errors: Vec<_> = found
        .items
        .iter()
        .filter(|found| found.severity == Some(lsp::DiagnosticSeverity::ERROR))
        .collect();
    ensure!(
        errors.len() == 1 && errors[0].range.start == lsp::Position::new(2, 6),
        "{errors:?}"
    );
    println!("one error in its place: {}", errors[0].message);
    let (path, line) = project
        .definition(&document, "main.ts", text, "area({")
        .await?;
    ensure!(
        inside(&root, &path).as_deref() == Some("shapes.ts") && line == 5,
        "{path:?} {line}"
    );
    let (path, _) = project
        .definition(&document, "main.ts", text, "toFixed")
        .await?;
    ensure!(
        path.canonicalize()?.starts_with(folder.canonicalize()?),
        "{path:?}"
    );
    println!("definitions in another file and in the standard library: ok");

    // Another document, not saved either, is what the first one imports.
    let shapes = "export interface Circle { radius: number }\nexport function area(circle: Circle): string { return String(circle.radius); }\n";
    let (other, _others) = project
        .code
        .open(root.join("shapes.ts"), Box::new(move || shapes.to_owned()));
    let hover = project.hover(&document, "main.ts", text, "wynik").await?;
    ensure!(hover.contains("const wynik: string"), "{hover}");
    println!("the type follows unsaved text of another file: ok");

    // A proposal with its import, and a new name in both files.
    let typed = "export const a = are";
    document.change(Box::new(move || typed.to_owned()));
    let place = project.about("main.ts", typed, "are")?;
    let question = document.ask::<lsp::request::Completion>(lsp::CompletionParams {
        text_document_position: lsp::TextDocumentPositionParams {
            position: lsp::Position::new(0, typed.len() as u32),
            ..place
        },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
        context: None,
    });
    let items = match timeout(LONG, question).await??.context("no proposals")? {
        lsp::CompletionResponse::List(list) => list.items,
        lsp::CompletionResponse::Array(items) => items,
    };
    let area = items.into_iter().find(|item| item.label == "area");
    let question = document.ask::<lsp::request::ResolveCompletionItem>(area.context("no area")?);
    let edits = timeout(LONG, question).await??.additional_text_edits;
    ensure!(
        edits
            .iter()
            .flatten()
            .any(|edit| edit.new_text.contains("from \"./shapes\"")),
        "{edits:?}"
    );
    document.change(Box::new(move || text.to_owned()));
    let question = document.ask::<lsp::request::Rename>(lsp::RenameParams {
        text_document_position: project.about("shapes.ts", shapes, "area")?,
        new_name: "pole".into(),
        work_done_progress_params: Default::default(),
    });
    let changes = timeout(LONG, question)
        .await??
        .and_then(|edit| edit.changes);
    let mut files: Vec<_> = changes
        .iter()
        .flatten()
        .filter_map(|(uri, edits)| Some((inside(&root, &uri_file(uri)?)?, edits.len())))
        .collect();
    files.sort();
    ensure!(
        files == [("main.ts".into(), 2), ("shapes.ts".into(), 1)],
        "{files:?}"
    );
    println!("a proposal with its import and a new name in two files: ok");
    ensure!(processes(folder)?.len() == 1);
    ensure!(*phase.borrow_and_update() == CodePhase::Running);
    drop((document, other, project));
    gone(folder).await
}

fn main() -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let engine = bc_app::engine(&runtime, Arc::new(MemoryStore::default()));
    runtime.block_on(async {
        let folder = install(&engine).await?;
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        match arguments.as_slice() {
            [] => check(&engine, &folder).await,
            [root, file, word] => measure(&engine, &folder, root, file, word).await,
            _ => bail!("give a project, a file and a word"),
        }
    })
}
