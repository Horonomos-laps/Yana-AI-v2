use super::{load, rank};

pub(super) fn cmd_list(query: Option<&str>, json: bool) -> Result<(), String> {
    let store = load()?;
    let records = query
        .map(|query| rank(&store.records, query, usize::MAX))
        .unwrap_or(store.records);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&records).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if records.is_empty() {
        println!("No research records.");
        return Ok(());
    }
    for record in records {
        println!(
            "{}  [{}] {}\n  {}",
            &record.id[..8],
            record.observed_at,
            record.claim,
            record.source
        );
    }
    Ok(())
}

pub(super) fn cmd_show(prefix: &str) -> Result<(), String> {
    let store = load()?;
    let matches: Vec<_> = store
        .records
        .iter()
        .filter(|record| record.id.starts_with(prefix))
        .collect();
    if matches.len() != 1 {
        return Err(format!(
            "expected one research record matching '{prefix}', found {}",
            matches.len()
        ));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(matches[0]).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub(super) fn cmd_brief(question: &str, limit: usize, json: bool) -> Result<(), String> {
    let records = rank(&load()?.records, question, limit);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"question": question, "sources": records})
            )
            .map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!("Research evidence for: {question}");
    if records.is_empty() {
        println!("No matching source-backed claims.");
    }
    for record in records {
        println!(
            "- [{} | {}] {}\n  Source: {}",
            record.confidence, record.observed_at, record.claim, record.source
        );
    }
    Ok(())
}
