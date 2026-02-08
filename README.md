# SLIM-RPC Gateway

[![Rust CI](https://github.com/krindalx/slim-rpc-gateway/workflows/Rust%20CI/badge.svg)](https://github.com/krindalx/slim-rpc-gateway/actions)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Rust](https://img.shields.io/badge/rust-1.75%2B-orange.svg)](https://www.rust-lang.org/)
[![Docker](https://img.shields.io/badge/docker-ready-blue.svg)](https://www.docker.com/)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](CONTRIBUTING.md)

A high-performance proxy that translates between SLIM-RPC and JSON-RPC, enabling **40-50% bandwidth savings** for blockchain communication.

## What is SLIM-RPC?

SLIM-RPC is a compact RPC protocol that achieves significant bandwidth reduction compared to standard JSON-RPC:

**JSON-RPC (127 bytes):**
```json
{"jsonrpc":"2.0","method":"eth_getBalance","params":["0x407d73d8a49eeb85d32cf465507dd71d507100c1","latest"],"id":1}
```

**SLIM-RPC (83 bytes, -35%):**
```
{1.0|eth_getBalance|@[0x407d73d8a49eeb85d32cf465507dd71d507100c1;latest]|#1}
```

## Quick Start

### Using Docker

```bash
# Start gateway pointing to Ethereum mainnet
docker-compose up -d

# Or with custom target
TARGET_RPC_URL=https://mainnet.infura.io/v3/YOUR_KEY docker-compose up -d
```

### Using Cargo (Development)

```bash
# Install dependencies
cargo build --release

# Run with environment variables
TARGET_RPC_URL=https://eth.llamarpc.com ./target/release/slim-gateway
```

## API Endpoints

| Endpoint | Method | Content-Type | Description |
|----------|--------|--------------|-------------|
| `/rpc` | POST | auto-detect | Accepts both SLIM-RPC and JSON-RPC |
| `/slim` | POST | application/slim-rpc | SLIM-RPC only |
| `/json` | POST | application/json | JSON-RPC passthrough |
| `/health` | GET | - | Health check |
| `/metrics` | GET | - | Prometheus metrics |

## Usage Examples

### SLIM-RPC Request

```bash
# Get block number
curl -X POST http://localhost:3100/slim \
  -H "Content-Type: application/slim-rpc" \
  -d '{1.0|eth_blockNumber|{}|#1}'

# Response: {1.0|0x123abc|#1}
```

### Get Balance

```bash
# SLIM-RPC
curl -X POST http://localhost:3100/slim \
  -d '{1.0|eth_getBalance|@[0x407d73d8a49eeb85d32cf465507dd71d507100c1;latest]|#1}'

# Equivalent JSON-RPC (for comparison)
curl -X POST http://localhost:3100/json \
  -d '{"jsonrpc":"2.0","method":"eth_getBalance","params":["0x407d73d8a49eeb85d32cf465507dd71d507100c1","latest"],"id":1}'
```

### Auto-detect Mode

```bash
# The /rpc endpoint auto-detects the format
curl -X POST http://localhost:3100/rpc \
  -d '{1.0|eth_chainId|{}|#1}'
```

## SLIM-RPC Format Reference

### Types

| Type | SLIM Syntax | Example |
|------|-------------|---------|
| Number | `#value` | `#42`, `#3.14` |
| Boolean | `?T` / `?F` | `?T` (true) |
| Null | `!null` | `!null` |
| String | unquoted or `"quoted"` | `hello`, `"hello, world"` |
| Array | `@[elem;elem;...]` | `@[#1;#2;#3]` |
| Object | `{key:value,...}` | `{name:Alice,age:#30}` |

### Request Format

```
{version|method|params|id}
```

### Response Format

Success:
```
{version|result|id}
```

Error:
```
{version|!error|{code:#-32600,message:Invalid request}|id}
```

## Configuration

| Variable | Default | Description |
|----------|---------|-------------|
| `PORT` | `3100` | Gateway listen port |
| `TARGET_RPC_URL` | `https://eth.llamarpc.com` | Target JSON-RPC endpoint |
| `CACHE_TTL_SECS` | `12` | Cache TTL (~1 Ethereum block) |
| `RUST_LOG` | `slim_gateway=info` | Log level |

## Caching

The gateway automatically caches responses for read-only methods:

**Cached methods:**
- `eth_chainId`
- `eth_blockNumber`
- `eth_getBlockByNumber`
- `eth_getBlockByHash`
- `eth_getTransactionByHash`
- `eth_getTransactionReceipt`
- `eth_getCode`
- `net_version`
- `web3_clientVersion`

**Never cached:**
- `eth_sendTransaction`
- `eth_sendRawTransaction`
- `eth_estimateGas`
- `eth_call`
- `eth_getBalance`
- `eth_getTransactionCount`

## Metrics

Prometheus metrics available at `/metrics`:

```
slim_gateway_requests_total          # Total requests
slim_gateway_requests_slim           # SLIM-RPC requests
slim_gateway_requests_json           # JSON-RPC requests
slim_gateway_bytes_received_slim     # Bytes received via SLIM
slim_gateway_bytes_sent_slim         # Bytes sent via SLIM
slim_gateway_cache_hits              # Cache hits
slim_gateway_cache_misses            # Cache misses
slim_gateway_bandwidth_savings_percent # Estimated savings
```

## Supported Networks

The gateway works with **any** JSON-RPC compatible blockchain:

| Network | Example RPC URL |
|---------|-----------------|
| Ethereum | `https://eth.llamarpc.com` |
| Polygon | `https://polygon-rpc.com` |
| Arbitrum | `https://arb1.arbitrum.io/rpc` |
| Optimism | `https://mainnet.optimism.io` |
| BSC | `https://bsc-dataseed.binance.org` |
| Avalanche | `https://api.avax.network/ext/bc/C/rpc` |
| Base | `https://mainnet.base.org` |

## Architecture

```
┌─────────────┐     SLIM-RPC      ┌─────────────────┐     JSON-RPC     ┌─────────────┐
│   Client    │ ────────────────► │  SLIM-GATEWAY   │ ───────────────► │  Infura/    │
│  (mobile)   │   (~55% size)     │                 │                  │  Alchemy/   │
└─────────────┘                   │ - Parse SLIM    │                  │  Any RPC    │
                                  │ - Cache         │                  └─────────────┘
                                  │ - Forward       │
                                  │ - Convert back  │
                                  └─────────────────┘
```

## Performance

Benchmark on typical Ethereum operations:

| Operation | JSON-RPC | SLIM-RPC | Savings |
|-----------|----------|----------|---------|
| eth_blockNumber | 82 bytes | 45 bytes | 45% |
| eth_getBalance | 127 bytes | 83 bytes | 35% |
| eth_getTransactionReceipt | ~2KB | ~1.1KB | 45% |
| Large batch (100 calls) | ~15KB | ~8KB | 47% |

## License

MIT - FRUX
