# POSNet Printer Broker

A TCP/IP broker that allows multiple computers to share a single POSNet thermal printer.

## Overview

This Rust application acts as a proxy between multiple client computers and a single POSNet thermal printer. It handles the POSNet protocol and ensures each client receives the answers to their queries.

## Protocol

The POSNet protocol uses:
- **ESC P** (`\x1B\x50`) as command prefix
- **Command identifiers** like `$f`, `#s`, `$d` (first char is `$` or `#`, second is a letter)
- **ESC \\** (`\x1B\x5C`) as command terminator
- **Two hex digits** for checksum before terminator

### Control Codes
- **ENQ** (`\x05`) - Request status
- **DLE** (`\x10`) - Request status (always available)
- **BEL** (`\x07`) - Bell sound / Error notification
- **CAN** (`\x18`) - Cancel current command

## Installation

```bash
cargo build --release
```

## Usage

### Command Line Interface

The broker supports both TCP and serial port connections to the printer.

#### TCP Connection

```bash
# Default: broker on port 9000, printer on localhost:9100
posnet-broker

# Custom broker port, printer at specific host:port
posnet-broker --broker-port 9000 --printer-host 192.168.1.100 --printer-port 9100
```

#### Serial Port Connection

```bash
# Default baud rate 9600
posnet-broker --serial-port /dev/ttyUSB0

# Custom baud rate
posnet-broker --serial-port /dev/ttyUSB0 --serial-baud 19200
```

### Command Line Options

| Option | Default | Description |
|--------|---------|-------------|
| `-b, --broker-port` | `9000` | Port for broker to listen on |
| `-p, --printer-host` | `localhost` | Hostname/IP of the printer (TCP mode) |
| `-p, --printer-port` | `9100` | Port of the printer (TCP mode) |
| `--serial-port` | - | Serial port device path (e.g., `/dev/ttyUSB0`, `/dev/ttyS0`) |
| `--serial-baud` | `9600` | Serial port baud rate |
| `--transaction-buffering` | `false` | Enable transaction buffering to minimize printer busy time |

### Transaction Buffering

When `--transaction-buffering` is enabled, the broker buffers sales lines (`$l` commands) between transaction start (`$h`) and end (`$e`, `$c`, or `$y`) commands. This minimizes the time the printer is in "busy" transaction mode, allowing other clients to use the printer between transactions.

**Example:**
```bash
# Enable transaction buffering for better performance
posnet-broker --printer-host 192.168.1.100 --transaction-buffering
```

### Help

```bash
posnet-broker --help
posnet-broker --version
```

## Example Client

See `examples/tcp_client.py` for an example Python client that demonstrates how to connect to the broker and send commands.

## Examples

Run the example client:

```bash
python3 examples/tcp_client.py
```

Or use the test script:

```bash
chmod +x examples/test.sh
./examples/test.sh
```

## Cross-Compilation for Raspberry Pi

### Using Docker (Recommended)

The `cross-compile.sh` script uses Docker to cross-compile for Raspberry Pi 5 (ARM64):

```bash
# Install Docker (if not already installed)
# https://docs.docker.com/get-docker/

# Run the cross-compilation script
chmod +x cross-compile.sh
./cross-compile.sh
```

This will produce a binary named `posnet-broker-x.x.x-rpi5` in the current directory.

### Native Build on Raspberry Pi

Alternatively, build directly on the Raspberry Pi:

```bash
# On the Raspberry Pi
git clone <repo-url>
cd posnet-broker
cargo build --release
sudo cp target/release/posnet-broker /usr/local/bin/
```

## Documentation

| Document | Description |
|----------|-------------|
| `README.md` | User-facing documentation (installation, usage, examples) |
| `ARCHITECTURE.md` | Technical documentation for developers (protocol, architecture, testing) |

### Quick Reference

**Protocol Format:**
```
ESC P [params] $x[data] cc ESC \
```
- `ESC` (0x1B): Escape character
- `P` (0x50): Command prefix
- `$x`: Command identifier (e.g., `$h`, `$l`, `$e`)
- `cc`: Two-digit hex checksum
- `ESC \` (0x1B 0x5C): Command terminator

**Command Line Options:**
```
-b, --broker-port PORT          Port for broker (default: 9000)
-p, --printer-host HOST         Printer host (default: localhost)
-p, --printer-port PORT         Printer port (default: 9100)
--serial-port PATH              Serial port device path
--serial-baud RATE              Serial baud rate (default: 9600)
--transaction-buffering         Enable transaction buffering
```

## Architecture

See `ARCHITECTURE.md` for detailed technical documentation including:
- Protocol specification and command format
- Broker state management and task architecture
- Response routing mechanism
- Reliability features and error handling
- Testing approach and test cases

```
┌─────────────────┐     ┌─────────────────┐     ┌─────────────────┐
│   Client 1      │     │   Client 2      │     │   Client N      │
│  (TCP Port)     │     │  (TCP Port)     │     │  (TCP Port)     │
└────────┬────────┘     └────────┬────────┘     └────────┬────────┘
         │                       │                       │
         └───────────────────────┼───────────────────────┘
                                 │
                         ┌───────▼───────┐
                         │  POSNet       │
                         │  Broker       │
                         │  (this app)   │
                         └───────┬───────┘
                                 │
                         ┌───────▼───────┐
                         │   Printer     │
                         │  (TCP/Serial) │
                         └───────────────┘
```

### Core Components

- **Broker State**: Shared `Arc<Mutex<BrokerState>>` managing clients, pending requests, and statistics
- **Client Forwarder Tasks**: Per-client tasks reading from TCP streams and forwarding to broker
- **Printer Forwarder Task**: Single shared task handling all printer communication
- **Response Router**: Routes printer responses to correct clients based on pending client tracking

### Reliability Features

- Single shared printer connection with automatic reconnection
- Client disconnection handling with proper cleanup
- Transaction buffering to minimize printer busy time
- Buffer overflow protection (2048 byte limit)
- Timeout-based response reading (2 seconds)
- Starvation detection with logging warnings

## Features

- Multiple simultaneous client connections
- Automatic reconnection to printer on connection loss
- Broadcasts all printer responses to all connected clients
- Protocol parsing and validation
- Supports both TCP and serial port printer connections

## Reliability Testing

The broker includes comprehensive protocol-aware tests covering:

| Test | Description |
|------|-------------|
| `test_client_disconnect_mid_transaction` | Verifies graceful handling of mid-transaction disconnects |
| `test_printer_unavailability` | Tests broker behavior when printer is temporarily unavailable |
| `test_response_timeout_handling` | Verifies timeout scenarios are handled properly |
| `test_queue_clearing_on_disconnect` | Ensures pending commands are cleared on disconnect |
| `test_buffer_overflow_protection` | Tests protection against large buffers (>2048 bytes) |
| `test_checksum_verification` | Validates checksum calculation is correct |
| `test_incomplete_command_detection` | Verifies incomplete commands are detected and rejected |
| `test_concurrent_clients_with_disconnections` | Simulates concurrent clients disconnecting |
| `test_protocol_state_machine` | Verifies protocol state machine (ESC P start, ESC \ end) |
| `test_transaction_boundaries` | Tests complete transaction sequences |

### Running Tests

```bash
# All tests
cargo test

# Protocol reliability tests only
cargo test --test integration_tests protocol_reliability

# With debug logging
RUST_LOG=debug cargo test -- --nocapture

# Single test
cargo test --test integration_tests protocol_reliability_tests::test_checksum_verification -- --nocapture
```

All tests pass (16 total: 5 unit + 11 integration).

## Reliability Features

| Feature | Description |
|---------|-------------|
| Client disconnection handling | Graceful cleanup when clients disconnect mid-transaction |
| Printer reconnection | Automatic retry on connection loss |
| Response routing | Correctly routes responses to requesting clients |
| Buffer overflow protection | Limits per-client buffer to 2048 bytes |
| Timeout handling | 2-second timeout for printer responses |
| Starvation detection | Warns if responses not sent for 2+ seconds |
| Queue clearing | Pending commands cleared on client disconnect |

## Deployment

### Building for Production

```bash
cargo build --release
```

The binary will be at `target/release/posnet-broker`.

### Quick Installation Script

The repository includes an automated installation script:

```bash
# Clone and enter the repository
git clone <repo-url>
cd posnet-broker

# Run the installation script (requires sudo)
sudo ./install.sh
```

The script will:
- Build the release binary (if needed)
- Create the `posnet` user
- Install the binary to `/usr/local/bin/`
- Create and enable the systemd service
- Configure serial port permissions (if using serial)

**Environment Variables:**
- `POSNET_BROKER_PORT` - Broker port (default: 9000)
- `POSNET_PRINTER_HOST` - Printer host for TCP (default: localhost)
- `POSNET_PRINTER_PORT` - Printer port for TCP (default: 9100)
- `POSNET_SERIAL_PORT` - Serial port device (e.g., `/dev/ttyUSB0`)
- `POSNET_SERIAL_BAUD` - Serial baud rate (default: 9600)
- `POSNET_TRANSACTION_BUFFERING` - Enable transaction buffering (default: true)
- `POSNET_USER` - User to run as (default: posnet)

**Examples:**
```bash
# Install with TCP connection
sudo ./install.sh

# Install with serial connection
sudo POSNET_SERIAL_PORT=/dev/ttyUSB0 ./install.sh

# Install with custom options
sudo POSNET_BROKER_PORT=9001 POSNET_TRANSACTION_BUFFERING=false ./install.sh
```

### Systemd Service

Copy the service file and binary to your system:

```bash
# Copy the binary
sudo cp target/release/posnet-broker /usr/local/bin/

# Copy the service file
sudo cp posnet-broker.service /etc/systemd/system/
```

Edit `/etc/systemd/system/posnet-broker.service` to match your configuration:

```ini
[Service]
Type=simple
User=posnet
Group=posnet
ExecStart=/usr/local/bin/posnet-broker \
    --broker-port 9000 \
    --printer-host localhost \
    --printer-port 9100 \
    --transaction-buffering
Restart=on-failure
```

Create the posnet user (if it doesn't exist):

```bash
sudo useradd -r -s /bin/false posnet
```

Enable and start the service:

```bash
sudo systemctl daemon-reload
sudo systemctl enable posnet-broker
sudo systemctl start posnet-broker
```

### Service Management Commands

```bash
# Check service status
sudo systemctl status posnet-broker

# View logs
sudo journalctl -u posnet-broker -f

# Restart the service
sudo systemctl restart posnet-broker

# Stop the service
sudo systemctl stop posnet-broker
```

### Serial Port Access

If using serial port, add the posnet user to the dialout group:

```bash
sudo usermod -a -G dialout posnet
sudo systemctl restart posnet-broker
```

## License

MIT
