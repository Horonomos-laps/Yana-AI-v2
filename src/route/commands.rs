use super::{classify, Route, Sensitivity, COMPLEX, EXTERNAL, SIMPLE};
use std::io::{self, Read};

// ── Commands ──────────────────────────────────────────────────────────────────

pub(super) fn cmd_classify(task: Option<String>, plain: bool) {
    let text = match task {
        Some(t) => t,
        None => {
            let mut buf = String::new();
            io::stdin()
                .read_to_string(&mut buf)
                .expect("failed to read stdin");
            buf.trim().to_string()
        }
    };

    if text.is_empty() {
        eprintln!("error: no task provided (pass as argument or via stdin)");
        std::process::exit(1);
    }

    let decision = classify(&text);

    if plain {
        let gate_icon = match decision.route {
            Route::Simple => "✓",
            Route::Complex => "⚙",
            Route::External => "⚠",
        };
        println!(
            "{} {} [{:.0}%] — {}",
            gate_icon,
            match decision.route {
                Route::Simple => "SIMPLE",
                Route::Complex => "COMPLEX",
                Route::External => "EXTERNAL",
            },
            decision.confidence * 100.0,
            decision.reason,
        );
        if !decision.matched_signals.is_empty() {
            println!("  signals: {}", decision.matched_signals.join(", "));
        }
        if !decision.suggested_agents.is_empty() {
            println!("  agents:  {}", decision.suggested_agents.join(", "));
        }
        if decision.sensitivity != Sensitivity::Internal
            && decision.sensitivity != Sensitivity::Public
        {
            println!(
                "  🔒 {:?} — persist={} scope={} ({})",
                decision.sensitivity,
                decision.allow_persist,
                decision.model_scope,
                decision.sensitivity_signals.join(", "),
            );
        }
    } else {
        println!("{}", serde_json::to_string_pretty(&decision).unwrap());
    }
}

pub(super) fn cmd_patterns() {
    println!("=== EXTERNAL (gate: confirm) ===");
    for p in EXTERNAL {
        println!("  [{:.1}] {:30} — {}", p.weight, p.keyword, p.label);
    }
    println!("\n=== COMPLEX (gate: harness) ===");
    for p in COMPLEX {
        println!("  [{:.1}] {:30} — {}", p.weight, p.keyword, p.label);
    }
    println!("\n=== SIMPLE (gate: auto) ===");
    for p in SIMPLE {
        println!("  [{:.1}] {:30} — {}", p.weight, p.keyword, p.label);
    }
}
