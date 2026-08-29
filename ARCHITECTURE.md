# POSNet Broker Architecture

> **Note**: This document is for developers working on or extending the POSNet Broker codebase. For user-facing documentation, see `README.md`.

## Overview

POSNet Broker is a TCP proxy that connects POS (Point of Sale) clients to a thermal printer using the POSNet protocol. It enables multiple clients to share a single printer connection while maintaining protocol compliance and ensuring reliable message delivery.

### Design Goals

- **Reliability**: Handle client disconnections gracefully without crashing
- **Correctness**: Properly route responses to correct clients
- **Performance**: Minimize printer busy time via transaction buffering
- **Maintainability**: Clear separation of concerns and comprehensive logging

## Protocol Specification

### Command Format
```
ESC P [params] $x[data] cc ESC \
```

- `ESC` (0x1B): Escape character
- `P` (0x50): Command prefix
- `[params]`: Numeric parameters separated by semicolons
- `$x`: Command identifier (e.g., `$h` start transaction, `$l` sales line, `$e` end transaction)
- `[data]`: String/data parameters
- `cc`: Two-digit hexadecimal checksum
- `ESC \` (0x1B 0x5C): Command terminator

### Checksum Calculation
```rust
let mut check: u8 = 255;
for &b in params {
    check ^= b;
}
for b in cmd_id.bytes() {
    check ^= b;
}
for &b in data {
    check ^= b;
}
```

### Response Format
Printer responses follow the same format as commands, starting with `ESC P` and ending with `ESC \`.

## Architecture

### Overview

The broker acts as a transparent proxy between multiple TCP clients and a single printer. Each client connection is handled independently, while all clients share a single connection to the printer.

```
┌─────────────┐    ┌─────────────┐    ┌─────────────┐
│   Client    │    │   Client    │    │   Client    │
│    (TCP)    │    │    (TCP)    │    │    (TCP)    │
└──────┬──────┘    └──────┬──────┘    └──────┬──────┘
       │                 │                 │
       └─────────────────┴─────────────────┘
                         │
              ┌──────────▼──────────┐
              │     Broker State    │
              │  (shared, locked)   │
              └──────────┬──────────┘
                         │
              ┌──────────▼──────────┐
              │   Printer (TCP)     │
              │   (shared connection)│
              └─────────────────────┘
```

### Core Components

Shared state managed via `Arc<Mutex<BrokerState>>`:

| Field | Type | Purpose |
|-------|------|---------|
| `clients` | `HashMap<u64, Client>` | Active client connections |
| `next_client_id` | `u64` | Monotonically incrementing client ID |
| `pending_client` | `Option<u64>` | Client expecting next response |
| `command_counter` | `HashMap<u64, u64>` | Per-client command count |
| `response_counter` | `HashMap<u64, u64>` | Per-client response count |
| `last_response_time` | `Instant` | For starvation detection |

### Client Structure (`Client`)

| Field | Type | Purpose |
|-------|------|---------|
| `tx` | `UnboundedSender<Vec<u8>>` | Channel for sending responses to client |
| `connected_at` | `Instant` | Connection timestamp |

### Task Architecture

The broker spawns three main tasks per client:

1. **Client Forwarder Task**
   - Reads from client TCP stream
   - Buffers incoming bytes
   - Detects complete commands (ESC \ terminator)
   - Forwards to broker via `cmd_tx` channel
   - Registers client ID for response routing
   - Cleans up on disconnect

2. **Printer Forwarder Task**
   - Single shared task for all clients
   - Reads from broker TCP stream
   - Routes responses to correct client via `pending_client`
   - Implements timeout for response reading (2 seconds)
   - Detects client starvation (warns after 2+ seconds without responses)

3. **Client Response Sender Task**
   - Receives from `client_rx` channel
   - Writes responses to client TCP stream
   - Flushes after each response

4. **Broker Handler Task**
   - Main task accepting client connections
   - Spawns per-client tasks
   - Maintains shared printer connection

### Response Routing

1. Client sends command → broker stores client_id in `pending_client`
2. Printer responds with command result
3. Router extracts command ID from response
4. Router looks up `pending_client` to find recipient
5. Response sent to correct client's `client_rx` channel

## Reliability Features

### 1. Client Disconnection Handling
- Detects disconnect via `read()` returning 0 bytes
- Removes client from state immediately
- Clears pending commands for disconnected client
- Logs per-client statistics

### 2. Printer Unavailability
- Single shared printer connection
- Retries on connection loss
- Timeout-based response reading (2 seconds)
- Starvation detection with warnings

### 3. Buffer Management
- Per-client buffer with 2048 byte limit
- Buffer cleared on overflow
- Incomplete commands wait for more data

### 4. Transaction Buffering
- Commands buffered until transaction end
- Reduces printer busy time
- Configurable via `ConnectionConfig`

## Data Flow

### Command Flow
```
Client → TCP Reader → Buffer → Complete Command → cmd_tx Channel
                                                ↓
                                          Printer Writer
```

### Response Flow
```
Printer Reader → Response → pending_client lookup → client_tx Channel → Client
```

## Testing

### Test Categories

1. **Protocol Reliability Tests** (`tests/integration_tests.rs`)
   - Client disconnect mid-transaction
   - Printer temporary unavailability
   - Response timeout handling
   - Queue clearing on disconnect
   - Buffer overflow protection
   - Checksum verification
   - Incomplete command detection
   - Concurrent client handling
   - Protocol state machine verification
   - Transaction boundary validation

2. **Unit Tests** (`src/broker.rs`, `src/protocol.rs`)
   - Request ID generation
   - Command building
   - Command parsing
   - Status response parsing

### Running Tests
```bash
# All tests
cargo test

# Protocol reliability tests only
cargo test --test integration_tests protocol_reliability

# With debug logging
RUST_LOG=debug cargo test -- --nocapture
```

## Configuration

### Connection Types

**TCP Connection:**
```rust
ConnectionConfig::Tcp {
    host: "192.168.1.100".to_string(),
    port: 18001,
    transaction_buffering: TransactionBuffering::Disabled,
}
```

**Serial Connection:**
```rust
ConnectionConfig::Serial {
    port: "/dev/ttyUSB0".to_string(),
    baud: 9600,
    transaction_buffering: TransactionBuffering::Enabled,
}
```

### Transaction Buffering

- **Disabled**: Commands sent immediately (default)
- **Enabled**: Transaction commands buffered until transaction end

## Error Handling

### Client Errors
- Disconnect: Graceful cleanup, statistics logged
- Write error: Logged, task terminates
- Channel send failure: Logged, response dropped

### Printer Errors
- Connection loss: Retries with backoff
- Read timeout: 2-second timeout, starvation warning
- Write failure: Command dropped, error logged

### Protocol Errors
- Invalid checksum: Response rejected
- Invalid prefix: Command rejected
- Timeout: Error returned to client

## Debug Logging

Log levels:
- `trace`: Fine-grained operation details
- `debug`: Normal operations, client connections
- `warn`: Potential issues (starvation, routing failures)
- `error`: Errors (write failures, connection issues)

Key log messages:
- Client connected/disconnected with statistics
- Command received from client
- Response routed to client
- Transaction buffering state
- Starvation detection warnings

## Developer Guide

### Adding New Tests

Tests are located in `tests/integration_tests.rs`. Add new tests in the `protocol_reliability_tests` module:

```rust
#[test]
fn test_your_new_scenario() {
    println!("\n=== Test: Your New Scenario ===\n");
    println!("Describe what this test validates\n");
    
    // Add your test assertions here
    assert!(true);
}
```

### Modifying Broker Architecture

When modifying the broker:

1. **Shared State**: Use `Arc<Mutex<BrokerState>>` for thread-safe shared state
2. **Task Spawning**: Spawn tasks with `tokio::spawn` for async operations
3. **Channels**: Use `mpsc::unbounded_channel` for fire-and-forget messaging
4. **Logging**: Use `debug!`, `warn!`, `error!` macros with `tracing` style
5. **Error Handling**: Return `Result` types, handle disconnections gracefully

### Common Patterns

**Client Connection Handling:**
```rust
// Spawn per-client tasks
tokio::spawn(async move {
    if let Err(e) = handle_client(stream, state.clone(), cmd_tx).await {
        debug!("Client {} error: {}", client_id, e);
    }
});
```

**Response Routing:**
```rust
{
    let mut s = state.lock().await;
    s.set_pending_client(client_id);  // Mark who's expecting response
}
// ... send command to printer ...
// ... when response received ...
{
    let mut s = state.lock().await;
    if let Some(client_id) = s.get_pending_client() {
        // Route to correct client
    }
}
```

### Debugging

Enable all logging:
```bash
RUST_LOG=trace cargo run
```

Filter specific modules:
```bash
RUST_LOG=broker=debug cargo run
```

Run with specific test:
```bash
cargo test --test integration_tests protocol_reliability_tests::test_name -- --nocapture
```
