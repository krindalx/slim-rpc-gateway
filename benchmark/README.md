# SLIM-RPC Benchmark Tool

High-precision benchmark tool for comparing SLIM-RPC vs JSON-RPC performance.

## Features

- **HDR Histogram** for accurate latency percentiles (p50, p95, p99)
- **Concurrent requests** with configurable parallelism
- **Multiple output formats**: table, JSON, markdown
- **Bandwidth measurement** per request

## Quick Start

```bash
# Build
docker build -t slim-benchmark .

# Run benchmark
docker run --rm --network host slim-benchmark \
  --gateway http://localhost:3100 \
  --requests 100 \
  --concurrency 10

# Output as markdown
docker run --rm --network host slim-benchmark --output markdown
```

## Options

| Option | Default | Description |
|--------|---------|-------------|
| `-g, --gateway` | `http://localhost:3100` | SLIM-RPC Gateway URL |
| `-d, --direct` | `https://eth.llamarpc.com` | Direct JSON-RPC endpoint |
| `-r, --requests` | `100` | Requests per test |
| `-c, --concurrency` | `10` | Concurrent requests |
| `-o, --output` | `table` | Output format (table/json/markdown) |

## Test Cases

The benchmark runs these Ethereum JSON-RPC methods:

1. `eth_blockNumber` - Get current block number
2. `eth_chainId` - Get chain ID
3. `eth_getBalance` - Get account balance
4. `eth_getBlockByNumber` - Get block by number
5. `net_version` - Get network version

## Sample Results

```
══════════════════════════════════════════════════════════════════════
  BANDWIDTH COMPARISON (per request)
══════════════════════════════════════════════════════════════════════

  Test                       JSON-RPC     SLIM-RPC      Saved    Savings
  ──────────────────────────────────────────────────────────────────
  eth_blockNumber                63 B         28 B      -35 B      55.6%
  eth_chainId                    59 B         24 B      -35 B      59.3%
  eth_getBalance                115 B         76 B      -39 B      33.9%
  eth_getBlockByNumber           82 B         42 B      -40 B      48.8%
  net_version                    59 B         24 B      -35 B      59.3%
  ──────────────────────────────────────────────────────────────────
  AVERAGE                        75 B         38 B      -36 B      51.4%
```

## Building from Source

```bash
cargo build --release
./target/release/benchmark --help
```

## License

MIT - FRUX
