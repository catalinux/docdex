//! Warm, instrumented selection benchmark. Run explicitly with --ignored.

use super::*;
use sha2::{Digest, Sha256};
use std::hint::black_box;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn percentile(sorted: &[u64], percent: usize) -> u64 {
    sorted[(sorted.len() * percent).div_ceil(100) - 1]
}

fn fixture(hits: usize, lines: usize) -> Vec<Hit> {
    (0..hits)
        .map(|i| {
            let path = format!("p{i:03}.rs");
            serde_json::from_value(serde_json::json!({
                "doc_id":path,"path":path,"rel_path":path,"kind":"code",
                "score":1.0,"summary":"","snippet":"x\n".repeat(lines),"token_estimate":0,
                "line_start":1,"line_end":lines
            }))
            .expect("benchmark hit")
        })
        .collect()
}

#[test]
#[ignore = "explicit microbenchmark; no latency acceptance threshold"]
fn bpe_selection_benchmark() {
    let samples: usize = std::env::var("DOCDEX_T13_BENCH_SAMPLES")
        .unwrap_or_else(|_| "25".into())
        .parse()
        .expect("sample count");
    assert!((3..=1000).contains(&samples));
    let source_hash = format!("{:x}", Sha256::digest(include_bytes!("budget.rs")));
    let benchmark_hash = format!("{:x}", Sha256::digest(include_bytes!("budget_bench.rs")));
    for counter in [Counter::Utf8Bytes, Counter::Cl100kBase, Counter::O200kBase] {
        // Tokenizer construction is outside the measurement.
        black_box(counter.count("warmup"));
        for hits in [1, 8] {
            for lines in [16, 64, 200] {
                let input = fixture(hits, lines);
                let input_hash =
                    format!("{:x}", Sha256::digest(serde_json::to_vec(&input).unwrap()));
                for limit in [64, 256, 2000] {
                    let expected = pack_context(&input, limit, counter);
                    black_box(pack_context(&input, limit, counter));
                    let started = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_millis();
                    let mut raw_ns = Vec::with_capacity(samples);
                    let mut measured_metrics = Vec::with_capacity(samples);
                    for _ in 0..samples {
                        SELECTION_METRICS.with(|cell| cell.set(SelectionMetrics::default()));
                        let start = Instant::now();
                        let actual = black_box(pack_context(
                            black_box(input.as_slice()),
                            black_box(limit),
                            black_box(counter),
                        ));
                        raw_ns.push(u64::try_from(start.elapsed().as_nanos()).unwrap());
                        measured_metrics.push(SELECTION_METRICS.with(|cell| cell.get()));
                        // Correctness checks are outside the timed interval.
                        assert_eq!(actual, expected);
                    }
                    assert!(measured_metrics.iter().all(|m| *m == measured_metrics[0]));
                    let (used, selected, retained_lines) = match &expected {
                        Some(raw) => {
                            let used = counter.count(raw);
                            assert!(used <= limit);
                            let packet: Packet = serde_json::from_str(raw).unwrap();
                            let lines: usize =
                                packet.evidence.iter().map(|e| e.text.lines().count()).sum();
                            (Some(used), packet.evidence.len(), lines)
                        }
                        None => (None, 0, 0),
                    };
                    let mut sorted = raw_ns.clone();
                    sorted.sort_unstable();
                    println!(
                        "T13_SELECTION_BENCH {}",
                        serde_json::json!({
                            "schema":1,"scope":"pack_context","counter":counter,
                            "hits":hits,"lines_per_hit":lines,"snippet_bytes":lines*2,
                            "limit":limit,"samples":samples,"warmup_calls":2,
                            "debug_assertions":cfg!(debug_assertions),"instrumented":true,
                            "timestamp_ms":started,"os":std::env::consts::OS,
                            "arch":std::env::consts::ARCH,
                            "logical_cpus":std::thread::available_parallelism().map(|v|v.get()).ok(),
                            "cpu":std::env::var("PROCESSOR_IDENTIFIER").ok(),
                            "build_id":option_env!("DOCDEX_BUILD_ID"),
                            "git_commit":option_env!("DOCDEX_GIT_COMMIT"),
                            "tokenizer_package":"tiktoken-rs =0.12.1",
                            "source_sha256":source_hash,"benchmark_sha256":benchmark_hash,
                            "input_sha256":input_hash,"raw_ns":raw_ns,
                            "p50_ns":percentile(&sorted,50),"p95_ns":percentile(&sorted,95),
                            "min_ns":sorted[0],"max_ns":sorted[sorted.len()-1],
                            "metrics_per_call":measured_metrics[0],
                            "used":used,"selected":selected,"retained_lines":retained_lines,
                            "status":if expected.is_some() {"ok"} else {"budget_too_small"}
                        })
                    );
                }
            }
        }
    }
}
