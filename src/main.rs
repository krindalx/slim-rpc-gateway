//! SLIM-RPC Gateway
//!
//! A high-performance gateway that translates SLIM-RPC requests to JSON-RPC,
//! enabling bandwidth-efficient blockchain communication.

mod slim_rpc;

use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use moka::future::Cache;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tower_http::cors::{Any, CorsLayer};
use tracing::{error, info, warn};

use slim_rpc::{calculate_savings, JsonRpcRequest, JsonRpcResponse, SlimRpcRequest, SlimRpcResponse};

/// Gateway configuration
#[derive(Clone)]
struct GatewayConfig {
    /// Target JSON-RPC endpoint (e.g., Infura, Alchemy)
    target_url: String,
    /// Cache TTL for cacheable methods
    cache_ttl_secs: u64,
    /// Maximum cache entries
    cache_max_entries: u64,
}

/// Gateway metrics
#[derive(Default)]
struct Metrics {
    requests_total: AtomicU64,
    requests_slim: AtomicU64,
    requests_json: AtomicU64,
    bytes_received_slim: AtomicU64,
    bytes_received_json: AtomicU64,
    bytes_sent_slim: AtomicU64,
    bytes_sent_json: AtomicU64,
    cache_hits: AtomicU64,
    cache_misses: AtomicU64,
    errors: AtomicU64,
}

/// Application state shared across handlers
struct AppState {
    config: GatewayConfig,
    client: Client,
    cache: Cache<String, String>,
    metrics: Metrics,
}

/// Methods that can be cached (read-only, deterministic)
const CACHEABLE_METHODS: &[&str] = &[
    "eth_chainId",
    "eth_blockNumber",
    "eth_getBlockByNumber",
    "eth_getBlockByHash",
    "eth_getTransactionByHash",
    "eth_getTransactionReceipt",
    "eth_getCode",
    "net_version",
    "web3_clientVersion",
];

/// Methods that should NEVER be cached
const NON_CACHEABLE_METHODS: &[&str] = &[
    "eth_sendTransaction",
    "eth_sendRawTransaction",
    "eth_estimateGas",
    "eth_call",
    "eth_getBalance",       // Balance changes
    "eth_getTransactionCount", // Nonce changes
];

#[tokio::main]
async fn main() {
    // Force stdout to be line-buffered
    use std::io::Write;
    println!("SLIM-RPC Gateway v0.1.0 starting...");
    std::io::stdout().flush().ok();

    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("slim_gateway=info".parse().unwrap()),
        )
        .with_writer(std::io::stdout)
        .init();

    println!("Logging initialized");

    // Load configuration from environment
    dotenvy::dotenv().ok();

    let target_url = std::env::var("TARGET_RPC_URL")
        .unwrap_or_else(|_| "https://eth.llamarpc.com".to_string());
    let port = std::env::var("PORT")
        .unwrap_or_else(|_| "3100".to_string())
        .parse::<u16>()
        .unwrap_or(3100);
    let cache_ttl = std::env::var("CACHE_TTL_SECS")
        .unwrap_or_else(|_| "12".to_string())
        .parse::<u64>()
        .unwrap_or(12);

    info!("Starting SLIM-RPC Gateway");
    info!("Target RPC: {}", target_url);
    info!("Cache TTL: {}s", cache_ttl);

    let config = GatewayConfig {
        target_url,
        cache_ttl_secs: cache_ttl,
        cache_max_entries: 10000,
    };

    // Build cache
    let cache = Cache::builder()
        .max_capacity(config.cache_max_entries)
        .time_to_live(Duration::from_secs(config.cache_ttl_secs))
        .build();

    // Build HTTP client
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("Failed to create HTTP client");

    let state = Arc::new(AppState {
        config,
        client,
        cache,
        metrics: Metrics::default(),
    });

    // Build router
    let app = Router::new()
        .route("/", get(health_handler))
        .route("/health", get(health_handler))
        .route("/metrics", get(metrics_handler))
        .route("/rpc", post(rpc_handler))
        .route("/slim", post(slim_rpc_handler))
        .route("/json", post(json_rpc_handler))
        .layer(CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{}", port))
        .await
        .expect("Failed to bind");

    info!("SLIM-RPC Gateway listening on port {}", port);
    info!("Endpoints:");
    info!("  POST /rpc   - Auto-detect SLIM or JSON-RPC");
    info!("  POST /slim  - SLIM-RPC only");
    info!("  POST /json  - JSON-RPC only (passthrough)");
    info!("  GET  /metrics - Prometheus metrics");

    axum::serve(listener, app).await.expect("Server failed");
}

/// Health check endpoint
async fn health_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "gateway": "slim-rpc",
        "version": "0.1.0",
        "target": state.config.target_url,
    }))
}

/// Prometheus-style metrics endpoint
async fn metrics_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let m = &state.metrics;

    let total = m.requests_total.load(Ordering::Relaxed);
    let slim = m.requests_slim.load(Ordering::Relaxed);
    let json = m.requests_json.load(Ordering::Relaxed);
    let bytes_in_slim = m.bytes_received_slim.load(Ordering::Relaxed);
    let bytes_in_json = m.bytes_received_json.load(Ordering::Relaxed);
    let bytes_out_slim = m.bytes_sent_slim.load(Ordering::Relaxed);
    let bytes_out_json = m.bytes_sent_json.load(Ordering::Relaxed);
    let cache_hits = m.cache_hits.load(Ordering::Relaxed);
    let cache_misses = m.cache_misses.load(Ordering::Relaxed);
    let errors = m.errors.load(Ordering::Relaxed);

    // Calculate bandwidth savings
    let total_bytes_in = bytes_in_slim + bytes_in_json;
    let equivalent_json_in = bytes_in_slim * 180 / 100; // Estimate: SLIM is ~55% of JSON
    let savings_in = if equivalent_json_in > 0 {
        ((equivalent_json_in - bytes_in_slim) as f64 / equivalent_json_in as f64) * 100.0
    } else {
        0.0
    };

    let body = format!(
        r#"# HELP slim_gateway_requests_total Total number of requests
# TYPE slim_gateway_requests_total counter
slim_gateway_requests_total {total}

# HELP slim_gateway_requests_slim SLIM-RPC requests
# TYPE slim_gateway_requests_slim counter
slim_gateway_requests_slim {slim}

# HELP slim_gateway_requests_json JSON-RPC requests
# TYPE slim_gateway_requests_json counter
slim_gateway_requests_json {json}

# HELP slim_gateway_bytes_received_slim Bytes received via SLIM-RPC
# TYPE slim_gateway_bytes_received_slim counter
slim_gateway_bytes_received_slim {bytes_in_slim}

# HELP slim_gateway_bytes_received_json Bytes received via JSON-RPC
# TYPE slim_gateway_bytes_received_json counter
slim_gateway_bytes_received_json {bytes_in_json}

# HELP slim_gateway_bytes_sent_slim Bytes sent via SLIM-RPC
# TYPE slim_gateway_bytes_sent_slim counter
slim_gateway_bytes_sent_slim {bytes_out_slim}

# HELP slim_gateway_bytes_sent_json Bytes sent via JSON-RPC
# TYPE slim_gateway_bytes_sent_json counter
slim_gateway_bytes_sent_json {bytes_out_json}

# HELP slim_gateway_cache_hits Cache hits
# TYPE slim_gateway_cache_hits counter
slim_gateway_cache_hits {cache_hits}

# HELP slim_gateway_cache_misses Cache misses
# TYPE slim_gateway_cache_misses counter
slim_gateway_cache_misses {cache_misses}

# HELP slim_gateway_errors Total errors
# TYPE slim_gateway_errors counter
slim_gateway_errors {errors}

# HELP slim_gateway_bandwidth_savings_percent Estimated bandwidth savings from SLIM-RPC
# TYPE slim_gateway_bandwidth_savings_percent gauge
slim_gateway_bandwidth_savings_percent {savings_in:.1}
"#
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(body))
        .unwrap()
}

/// Auto-detect handler - accepts both SLIM-RPC and JSON-RPC
async fn rpc_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: String,
) -> impl IntoResponse {
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    // Detect format
    let is_slim = content_type.contains("slim-rpc") || body.trim().starts_with('{') && body.contains('|');
    let looks_like_json = body.trim().starts_with('{') && body.contains("jsonrpc");

    if is_slim && !looks_like_json {
        handle_slim_request(&state, body).await
    } else {
        handle_json_request(&state, body).await
    }
}

/// SLIM-RPC only handler
async fn slim_rpc_handler(
    State(state): State<Arc<AppState>>,
    body: String,
) -> impl IntoResponse {
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    handle_slim_request(&state, body).await
}

/// JSON-RPC only handler (passthrough)
async fn json_rpc_handler(
    State(state): State<Arc<AppState>>,
    body: String,
) -> impl IntoResponse {
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    handle_json_request(&state, body).await
}

/// Handle SLIM-RPC request
async fn handle_slim_request(state: &Arc<AppState>, body: String) -> Response {
    state.metrics.requests_slim.fetch_add(1, Ordering::Relaxed);
    state.metrics.bytes_received_slim.fetch_add(body.len() as u64, Ordering::Relaxed);

    // Parse SLIM-RPC
    let slim_req = match SlimRpcRequest::from_slim(&body) {
        Ok(req) => req,
        Err(e) => {
            state.metrics.errors.fetch_add(1, Ordering::Relaxed);
            error!("Failed to parse SLIM-RPC: {}", e);
            let error_resp = json!({
                "1.0": "!error",
                "code": -32700,
                "message": format!("Parse error: {}", e)
            });
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .header(header::CONTENT_TYPE, "application/slim-rpc")
                .body(Body::from(format!("{{1.0|!error|{{code:#-32700,message:{}}}|#0}}", e)))
                .unwrap();
        }
    };

    // Check cache
    let cache_key = format!("{}:{}", slim_req.method, serde_json::to_string(&slim_req.params).unwrap_or_default());
    if is_cacheable(&slim_req.method) {
        if let Some(cached) = state.cache.get(&cache_key).await {
            state.metrics.cache_hits.fetch_add(1, Ordering::Relaxed);
            state.metrics.bytes_sent_slim.fetch_add(cached.len() as u64, Ordering::Relaxed);
            info!("Cache HIT for {}", slim_req.method);
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/slim-rpc")
                .body(Body::from(cached))
                .unwrap();
        }
        state.metrics.cache_misses.fetch_add(1, Ordering::Relaxed);
    }

    // Convert to JSON-RPC and forward
    let json_req = slim_req.to_json_rpc();
    let json_body = serde_json::to_string(&json_req).unwrap();

    info!("Forwarding {} to {}", slim_req.method, state.config.target_url);

    match forward_request(state, &json_body).await {
        Ok(json_resp) => {
            // Convert response back to SLIM
            let slim_resp = SlimRpcResponse::from_json_rpc(&json_resp);
            let slim_body = slim_resp.to_slim();

            // Cache if applicable
            if is_cacheable(&slim_req.method) && json_resp.error.is_none() {
                state.cache.insert(cache_key, slim_body.clone()).await;
            }

            // Log savings
            let json_resp_str = serde_json::to_string(&json_resp).unwrap_or_default();
            let (slim_size, json_size, savings) = calculate_savings(&slim_body, &json_resp_str);
            info!(
                "Response: {} bytes SLIM vs {} bytes JSON ({:.1}% savings)",
                slim_size, json_size, savings
            );

            state.metrics.bytes_sent_slim.fetch_add(slim_body.len() as u64, Ordering::Relaxed);

            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/slim-rpc")
                .body(Body::from(slim_body))
                .unwrap()
        }
        Err(e) => {
            state.metrics.errors.fetch_add(1, Ordering::Relaxed);
            error!("Forward error: {}", e);
            Response::builder()
                .status(StatusCode::BAD_GATEWAY)
                .header(header::CONTENT_TYPE, "application/slim-rpc")
                .body(Body::from(format!(
                    "{{1.0|!error|{{code:#-32603,message:{}}}|{}}}",
                    e,
                    slim_rpc::value_to_slim(&slim_req.id)
                )))
                .unwrap()
        }
    }
}

/// Handle JSON-RPC request (passthrough with optional SLIM response)
async fn handle_json_request(state: &Arc<AppState>, body: String) -> Response {
    state.metrics.requests_json.fetch_add(1, Ordering::Relaxed);
    state.metrics.bytes_received_json.fetch_add(body.len() as u64, Ordering::Relaxed);

    // Parse to extract method for caching
    let json_req: Result<JsonRpcRequest, _> = serde_json::from_str(&body);

    if let Ok(ref req) = json_req {
        let cache_key = format!("{}:{}", req.method, serde_json::to_string(&req.params).unwrap_or_default());

        if is_cacheable(&req.method) {
            if let Some(cached) = state.cache.get(&cache_key).await {
                state.metrics.cache_hits.fetch_add(1, Ordering::Relaxed);
                state.metrics.bytes_sent_json.fetch_add(cached.len() as u64, Ordering::Relaxed);
                info!("Cache HIT for {}", req.method);
                return Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(cached))
                    .unwrap();
            }
            state.metrics.cache_misses.fetch_add(1, Ordering::Relaxed);
        }
    }

    match forward_request(state, &body).await {
        Ok(json_resp) => {
            let resp_body = serde_json::to_string(&json_resp).unwrap();

            // Cache if applicable
            if let Ok(ref req) = json_req {
                if is_cacheable(&req.method) && json_resp.error.is_none() {
                    let cache_key = format!("{}:{}", req.method, serde_json::to_string(&req.params).unwrap_or_default());
                    state.cache.insert(cache_key, resp_body.clone()).await;
                }
            }

            state.metrics.bytes_sent_json.fetch_add(resp_body.len() as u64, Ordering::Relaxed);

            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(resp_body))
                .unwrap()
        }
        Err(e) => {
            state.metrics.errors.fetch_add(1, Ordering::Relaxed);
            let error_resp = json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32603,
                    "message": e.to_string()
                },
                "id": null
            });
            Response::builder()
                .status(StatusCode::BAD_GATEWAY)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_string(&error_resp).unwrap()))
                .unwrap()
        }
    }
}

/// Forward request to target RPC endpoint
async fn forward_request(state: &Arc<AppState>, body: &str) -> Result<JsonRpcResponse, String> {
    let response = state
        .client
        .post(&state.config.target_url)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("Request failed: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("Target returned {}", response.status()));
    }

    let resp_body = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response: {}", e))?;

    serde_json::from_str(&resp_body)
        .map_err(|e| format!("Invalid JSON response: {}", e))
}

/// Check if a method is cacheable
fn is_cacheable(method: &str) -> bool {
    // Explicit non-cacheable methods
    if NON_CACHEABLE_METHODS.contains(&method) {
        return false;
    }
    // Explicit cacheable methods
    CACHEABLE_METHODS.contains(&method)
}
