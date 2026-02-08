//! SLIM-RPC vs JSON-RPC Benchmark Tool
//!
//! Measures bandwidth savings and latency differences between
//! SLIM-RPC and JSON-RPC protocols.

use clap::Parser;
use hdrhistogram::Histogram;
use reqwest::Client;
use serde::Serialize;
use std::time::{Duration, Instant};

/// SLIM-RPC Benchmark Tool
#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// SLIM-RPC Gateway URL
    #[arg(short, long, default_value = "http://localhost:3100")]
    gateway: String,

    /// Direct JSON-RPC endpoint for comparison
    #[arg(short, long, default_value = "https://eth.llamarpc.com")]
    direct: String,

    /// Number of requests per test
    #[arg(short, long, default_value = "100")]
    requests: usize,

    /// Concurrent requests
    #[arg(short, long, default_value = "10")]
    concurrency: usize,

    /// Output format (table, json, markdown)
    #[arg(short, long, default_value = "table")]
    output: String,
}

/// Test case definition
#[derive(Clone)]
struct TestCase {
    name: &'static str,
    json_rpc: &'static str,
    slim_rpc: &'static str,
}

/// Benchmark results for a single test
#[derive(Debug, Clone, Serialize)]
struct BenchmarkResult {
    test_name: String,
    protocol: String,
    requests: usize,
    successful: usize,
    failed: usize,
    bytes_sent: usize,
    bytes_received: usize,
    total_bytes: usize,
    latency_min_ms: f64,
    latency_max_ms: f64,
    latency_mean_ms: f64,
    latency_p50_ms: f64,
    latency_p95_ms: f64,
    latency_p99_ms: f64,
    requests_per_sec: f64,
}

/// Comparison between SLIM and JSON
#[derive(Debug, Serialize)]
struct Comparison {
    test_name: String,
    json_bytes: usize,
    slim_bytes: usize,
    bytes_saved: usize,
    savings_percent: f64,
    json_latency_p50: f64,
    slim_latency_p50: f64,
    latency_diff_ms: f64,
}

fn main() {
    use std::io::Write;

    // Force unbuffered output
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let mut stdout_lock = stdout.lock();
    let mut stderr_lock = stderr.lock();

    writeln!(stderr_lock, "SLIM-RPC Benchmark starting...").unwrap();
    stderr_lock.flush().unwrap();

    // Use standard synchronous runtime to avoid buffering issues
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async_main()).unwrap();
}

async fn async_main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    eprintln!("══════════════════════════════════════════════════════════════════════");
    eprintln!("       SLIM-RPC vs JSON-RPC Benchmark");
    eprintln!("══════════════════════════════════════════════════════════════════════");
    eprintln!();

    // Define test cases
    let test_cases = vec![
        TestCase {
            name: "eth_blockNumber",
            json_rpc: r#"{"jsonrpc":"2.0","method":"eth_blockNumber","params":[],"id":1}"#,
            slim_rpc: "{1.0|eth_blockNumber|@[]|#1}",
        },
        TestCase {
            name: "eth_chainId",
            json_rpc: r#"{"jsonrpc":"2.0","method":"eth_chainId","params":[],"id":1}"#,
            slim_rpc: "{1.0|eth_chainId|@[]|#1}",
        },
        TestCase {
            name: "eth_getBalance",
            json_rpc: r#"{"jsonrpc":"2.0","method":"eth_getBalance","params":["0x742d35Cc6634C0532925a3b844Bc454e4438f44e","latest"],"id":1}"#,
            slim_rpc: "{1.0|eth_getBalance|@[0x742d35Cc6634C0532925a3b844Bc454e4438f44e;latest]|#1}",
        },
        TestCase {
            name: "eth_getBlockByNumber",
            json_rpc: r#"{"jsonrpc":"2.0","method":"eth_getBlockByNumber","params":["latest",false],"id":1}"#,
            slim_rpc: "{1.0|eth_getBlockByNumber|@[latest;?F]|#1}",
        },
        TestCase {
            name: "net_version",
            json_rpc: r#"{"jsonrpc":"2.0","method":"net_version","params":[],"id":1}"#,
            slim_rpc: "{1.0|net_version|@[]|#1}",
        },
    ];

    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;

    let mut all_results: Vec<BenchmarkResult> = Vec::new();
    let mut comparisons: Vec<Comparison> = Vec::new();

    for test_case in &test_cases {
        eprintln!("▶ Testing: {}", test_case.name);

        // Test JSON-RPC direct
        eprintln!("  → JSON-RPC (direct)...");
        let json_direct = run_benchmark(
            &client,
            &args.direct,
            test_case.json_rpc,
            "application/json",
            args.requests,
            args.concurrency,
            &format!("{} (JSON-RPC direct)", test_case.name),
        )
        .await?;

        // Test JSON-RPC via gateway
        eprintln!("  → JSON-RPC (via gateway)...");
        let json_gateway = run_benchmark(
            &client,
            &format!("{}/json", args.gateway),
            test_case.json_rpc,
            "application/json",
            args.requests,
            args.concurrency,
            &format!("{} (JSON-RPC gateway)", test_case.name),
        )
        .await?;

        // Test SLIM-RPC via gateway
        eprintln!("  → SLIM-RPC (via gateway)...");
        let slim_gateway = run_benchmark(
            &client,
            &format!("{}/slim", args.gateway),
            test_case.slim_rpc,
            "application/slim-rpc",
            args.requests,
            args.concurrency,
            &format!("{} (SLIM-RPC gateway)", test_case.name),
        )
        .await?;

        // Calculate comparison (SLIM via gateway vs JSON via gateway)
        // This gives a fair comparison as both go through the same gateway
        let bytes_saved = json_gateway.total_bytes.saturating_sub(slim_gateway.total_bytes);
        let savings_percent = if json_gateway.total_bytes > 0 {
            (bytes_saved as f64 / json_gateway.total_bytes as f64) * 100.0
        } else {
            0.0
        };

        comparisons.push(Comparison {
            test_name: test_case.name.to_string(),
            json_bytes: json_gateway.total_bytes,
            slim_bytes: slim_gateway.total_bytes,
            bytes_saved,
            savings_percent,
            json_latency_p50: json_gateway.latency_p50_ms,
            slim_latency_p50: slim_gateway.latency_p50_ms,
            latency_diff_ms: slim_gateway.latency_p50_ms - json_gateway.latency_p50_ms,
        });

        all_results.push(json_direct);
        all_results.push(json_gateway);
        all_results.push(slim_gateway);

        eprintln!();
    }

    // Output results
    match args.output.as_str() {
        "json" => {
            let output = serde_json::json!({
                "results": all_results,
                "comparisons": comparisons,
                "config": {
                    "requests_per_test": args.requests,
                    "concurrency": args.concurrency,
                    "gateway": args.gateway,
                    "direct_endpoint": args.direct
                }
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        "markdown" => {
            print_markdown_report(&comparisons, &args);
        }
        _ => {
            print_table_report(&comparisons, &args);
        }
    }

    Ok(())
}

async fn run_benchmark(
    client: &Client,
    url: &str,
    body: &str,
    content_type: &str,
    total_requests: usize,
    concurrency: usize,
    name: &str,
) -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let mut histogram = Histogram::<u64>::new(3)?;
    let mut successful = 0usize;
    let mut failed = 0usize;
    let mut total_bytes_received = 0usize;

    let bytes_sent_per_request = body.len();

    let start_time = Instant::now();

    // Run requests in batches for concurrency
    for chunk_start in (0..total_requests).step_by(concurrency) {
        let chunk_end = (chunk_start + concurrency).min(total_requests);
        let mut handles = Vec::new();

        for _ in chunk_start..chunk_end {
            let client = client.clone();
            let url = url.to_string();
            let body = body.to_string();
            let content_type = content_type.to_string();

            handles.push(tokio::spawn(async move {
                let start = Instant::now();
                let result = client
                    .post(&url)
                    .header("Content-Type", &content_type)
                    .body(body)
                    .send()
                    .await;

                let elapsed = start.elapsed();

                match result {
                    Ok(resp) => {
                        let status = resp.status();
                        let body_bytes = resp.bytes().await.map(|b| b.len()).unwrap_or(0);
                        (status.is_success(), elapsed, body_bytes, None)
                    }
                    Err(e) => (false, elapsed, 0, Some(e.to_string())),
                }
            }));
        }

        for handle in handles {
            if let Ok((success, elapsed, bytes, err)) = handle.await {
                let micros = elapsed.as_micros() as u64;
                histogram.record(micros.max(1))?;

                if success {
                    successful += 1;
                    total_bytes_received += bytes;
                } else {
                    failed += 1;
                    if let Some(e) = err {
                        if failed <= 3 {
                            eprintln!("    Error: {}", e);
                        }
                    }
                }
            }
        }

        // Progress indicator
        eprint!(".");
    }
    eprintln!(" done ({}/{})", successful, total_requests);

    let total_time = start_time.elapsed();
    let requests_per_sec = successful as f64 / total_time.as_secs_f64();

    Ok(BenchmarkResult {
        test_name: name.to_string(),
        protocol: if body.contains("jsonrpc") {
            "JSON-RPC".to_string()
        } else {
            "SLIM-RPC".to_string()
        },
        requests: total_requests,
        successful,
        failed,
        bytes_sent: bytes_sent_per_request * total_requests,
        bytes_received: total_bytes_received,
        total_bytes: (bytes_sent_per_request * total_requests) + total_bytes_received,
        latency_min_ms: histogram.min() as f64 / 1000.0,
        latency_max_ms: histogram.max() as f64 / 1000.0,
        latency_mean_ms: histogram.mean() / 1000.0,
        latency_p50_ms: histogram.value_at_quantile(0.50) as f64 / 1000.0,
        latency_p95_ms: histogram.value_at_quantile(0.95) as f64 / 1000.0,
        latency_p99_ms: histogram.value_at_quantile(0.99) as f64 / 1000.0,
        requests_per_sec,
    })
}

fn print_table_report(comparisons: &[Comparison], args: &Args) {
    eprintln!("══════════════════════════════════════════════════════════════════════");
    eprintln!("  BANDWIDTH COMPARISON (per request)");
    eprintln!("══════════════════════════════════════════════════════════════════════");
    eprintln!();

    // Header
    eprintln!(
        "  {:<22} {:>12} {:>12} {:>10} {:>10}",
        "Test", "JSON-RPC", "SLIM-RPC", "Saved", "Savings"
    );
    eprintln!("  ──────────────────────────────────────────────────────────────────");

    let mut total_json = 0usize;
    let mut total_slim = 0usize;

    for comp in comparisons {
        let json_per_req = comp.json_bytes / args.requests;
        let slim_per_req = comp.slim_bytes / args.requests;
        let saved_per_req = json_per_req.saturating_sub(slim_per_req);

        total_json += json_per_req;
        total_slim += slim_per_req;

        eprintln!(
            "  {:<22} {:>10} B {:>10} B {:>8} B {:>9.1}%",
            comp.test_name,
            json_per_req,
            slim_per_req,
            format!("-{}", saved_per_req),
            comp.savings_percent
        );
    }

    eprintln!("  ──────────────────────────────────────────────────────────────────");

    // Total row
    let total_savings = if total_json > 0 {
        ((total_json - total_slim) as f64 / total_json as f64) * 100.0
    } else {
        0.0
    };

    eprintln!(
        "  {:<22} {:>10} B {:>10} B {:>8} B {:>9.1}%",
        "AVERAGE",
        total_json / comparisons.len(),
        total_slim / comparisons.len(),
        format!("-{}", (total_json - total_slim) / comparisons.len()),
        total_savings
    );

    eprintln!();

    // Latency comparison
    eprintln!("══════════════════════════════════════════════════════════════════════");
    eprintln!("  LATENCY COMPARISON (p50 median)");
    eprintln!("══════════════════════════════════════════════════════════════════════");
    eprintln!();

    eprintln!(
        "  {:<22} {:>15} {:>15} {:>12}",
        "Test", "JSON-RPC", "SLIM-RPC", "Diff"
    );
    eprintln!("  ──────────────────────────────────────────────────────────────────");

    for comp in comparisons {
        let diff_str = if comp.latency_diff_ms > 0.0 {
            format!("+{:.2} ms", comp.latency_diff_ms)
        } else {
            format!("{:.2} ms", comp.latency_diff_ms)
        };

        eprintln!(
            "  {:<22} {:>12.2} ms {:>12.2} ms {:>12}",
            comp.test_name, comp.json_latency_p50, comp.slim_latency_p50, diff_str
        );
    }

    eprintln!();

    // Summary
    let avg_savings: f64 =
        comparisons.iter().map(|c| c.savings_percent).sum::<f64>() / comparisons.len() as f64;

    eprintln!("══════════════════════════════════════════════════════════════════════");
    eprintln!("  ✓ Average bandwidth savings: {:.1}%", avg_savings);
    eprintln!("  • Requests per test: {}", args.requests);
    eprintln!("  • Concurrency: {}", args.concurrency);
    eprintln!("══════════════════════════════════════════════════════════════════════");
}

fn print_markdown_report(comparisons: &[Comparison], args: &Args) {
    println!("# SLIM-RPC vs JSON-RPC Benchmark Results\n");
    println!("## Configuration\n");
    println!("- **Requests per test:** {}", args.requests);
    println!("- **Concurrency:** {}", args.concurrency);
    println!("- **Gateway:** {}", args.gateway);
    println!("- **Direct endpoint:** {}\n", args.direct);

    println!("## Bandwidth Comparison\n");
    println!("| Test | JSON-RPC | SLIM-RPC | Saved | Savings |");
    println!("|------|----------|----------|-------|---------|");

    for comp in comparisons {
        let json_per_req = comp.json_bytes / args.requests;
        let slim_per_req = comp.slim_bytes / args.requests;
        let saved_per_req = json_per_req.saturating_sub(slim_per_req);

        println!(
            "| {} | {} B | {} B | -{} B | **{:.1}%** |",
            comp.test_name, json_per_req, slim_per_req, saved_per_req, comp.savings_percent
        );
    }

    let avg_savings: f64 =
        comparisons.iter().map(|c| c.savings_percent).sum::<f64>() / comparisons.len() as f64;

    println!("\n## Latency Comparison (p50)\n");
    println!("| Test | JSON-RPC | SLIM-RPC | Diff |");
    println!("|------|----------|----------|------|");

    for comp in comparisons {
        let diff_sign = if comp.latency_diff_ms > 0.0 { "+" } else { "" };
        println!(
            "| {} | {:.2} ms | {:.2} ms | {}{:.2} ms |",
            comp.test_name,
            comp.json_latency_p50,
            comp.slim_latency_p50,
            diff_sign,
            comp.latency_diff_ms
        );
    }

    println!("\n## Summary\n");
    println!("**Average bandwidth savings: {:.1}%**", avg_savings);
    println!("\n---\n*Generated by SLIM-RPC Benchmark Tool*");
}
