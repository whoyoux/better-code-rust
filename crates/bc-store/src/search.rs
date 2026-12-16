//! The index of questions and answers (THR-15). It holds folded words only,
//! not the text, and is filled after a turn ends. Turns from before the index
//! are added while the store has nothing else to do.
use super::{id_text, parse_id};
use anyhow::Result;
use bc_core::{RunId, ThreadId};
use bc_engine::search::{SearchHit, fold, matches, snippet, words};
use rusqlite::{Connection, OptionalExtension as _, params};
use std::collections::HashMap;

/// Hits to return, from one chat and altogether.
const PER_THREAD: usize = 3;
const HITS: usize = 40;
/// Added at once, so that other work waits a few milliseconds at most.
const BATCH: usize = 32;
const BATCH_BYTES: usize = 256 * 1024;

pub(super) fn add(connection: &Connection, run: &str) -> Result<()> {
    let Some((prompt, answer)) = connection
        .prepare_cached("SELECT prompt, answer FROM runs WHERE id = ?1")?
        .query_row([run], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?
    else {
        return Ok(());
    };
    connection
        .prepare_cached("INSERT OR IGNORE INTO indexed_runs (run_id) VALUES (?1)")?
        .execute([run])?;
    connection
        .prepare_cached(
            "INSERT OR REPLACE INTO run_words (rowid, prompt, answer)
             SELECT id, ?2, ?3 FROM indexed_runs WHERE run_id = ?1",
        )?
        .execute(params![run, fold(&prompt), fold(&answer)])?;
    Ok(())
}

pub(super) fn remove(connection: &Connection, run: &str) -> Result<()> {
    connection.execute(
        "DELETE FROM run_words WHERE rowid = (SELECT id FROM indexed_runs WHERE run_id = ?1)",
        [run],
    )?;
    connection.execute("DELETE FROM indexed_runs WHERE run_id = ?1", [run])?;
    Ok(())
}

/// Adds some ended turns that are not indexed yet, from the row after `after`.
/// `None` when there are no more.
pub(super) fn add_more(connection: &mut Connection, after: i64) -> Result<Option<i64>> {
    let tx = connection.transaction()?;
    let waiting: Vec<(i64, String, usize)> = tx
        .prepare_cached(
            "SELECT rowid, id, length(prompt) + length(answer) FROM runs
             WHERE rowid > ?1 AND status NOT IN ('running', 'cancelling')
               AND NOT EXISTS (SELECT 1 FROM indexed_runs WHERE run_id = runs.id)
             ORDER BY rowid LIMIT ?2",
        )?
        .query_map(params![after, BATCH as i64], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? as usize))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let (mut last, mut bytes) = (None, 0);
    for (row, run, length) in waiting {
        add(&tx, &run)?;
        last = Some(row);
        bytes += length;
        if bytes > BATCH_BYTES {
            break;
        }
    }
    tx.commit()?;
    Ok(last)
}

/// The latest turns with words that begin like the typed ones.
pub(super) fn search(connection: &Connection, typed: &str) -> Result<Vec<SearchHit>> {
    let words = words(typed);
    if words.iter().all(|word| word.chars().count() < 2) {
        return Ok(Vec::new());
    }
    // Quoted, so that no word is taken for an operator.
    let query: Vec<String> = words.iter().map(|word| format!("\"{word}\"*")).collect();
    let mut found = connection.prepare_cached(
        "SELECT thread_id, run_id, seq, runs.prompt, runs.answer FROM run_words
         JOIN indexed_runs ON indexed_runs.id = run_words.rowid
         JOIN runs ON runs.id = run_id
         JOIN threads ON threads.id = thread_id
         WHERE run_words MATCH ?1 AND archived_at IS NULL
         ORDER BY run_words.rowid DESC",
    )?;
    let mut before =
        connection.prepare_cached("SELECT COUNT(*) FROM runs WHERE thread_id = ?1 AND seq < ?2")?;
    let mut rows = found.query([query.join(" ")])?;
    let mut taken: HashMap<String, usize> = HashMap::new();
    let mut hits = Vec::new();
    while hits.len() < HITS
        && let Some(row) = rows.next()?
    {
        let thread: String = row.get(0)?;
        let of_thread = taken.entry(thread.clone()).or_default();
        if *of_thread == PER_THREAD {
            continue;
        }
        *of_thread += 1;
        let (prompt, answer): (String, String) = (row.get(3)?, row.get(4)?);
        // The answer, unless only the question has a match.
        let mut shown = snippet(&answer, &words);
        if shown.marks.is_empty() {
            shown = snippet(&prompt, &words);
        }
        let number: i64 =
            before.query_row(params![thread, row.get::<_, i64>(2)?], |row| row.get(0))?;
        hits.push(SearchHit {
            thread: ThreadId(parse_id(&thread)?),
            run: RunId(parse_id(&row.get::<_, String>(1)?)?),
            number: number as usize,
            snippet: shown,
        });
    }
    Ok(hits)
}

/// The numbers of the thread's turns whose question or answer has every one of
/// the folded `needles`, also inside words.
pub(super) fn find(
    connection: &Connection,
    thread: ThreadId,
    needles: &[String],
) -> Result<Vec<usize>> {
    let mut query = connection
        .prepare_cached("SELECT prompt, answer FROM runs WHERE thread_id = ?1 ORDER BY seq")?;
    let mut rows = query.query([id_text(thread.0)])?;
    let (mut number, mut found) = (0, Vec::new());
    while let Some(row) = rows.next()? {
        let text = |column| Ok::<_, rusqlite::Error>(row.get_ref(column)?.as_str()?);
        if [text(0)?, text(1)?]
            .iter()
            .any(|text| matches(text, needles))
        {
            found.push(number);
        }
        number += 1;
    }
    Ok(found)
}
