#!/bin/bash
# Test the TCP client with the broker

echo "Starting POSNet broker in background..."
export POSNET_BROKER_PORT=9000
export POSNET_PRINTER_HOST=localhost
export POSNET_PRINTER_PORT=9100

# Start the broker with transaction buffering enabled
cargo run -- --transaction-buffering &

BROKER_PID=$!
echo "Broker PID: $BROKER_PID"

# Wait for broker to start
sleep 2

echo "Running TCP client test..."
python3 examples/tcp_client.py localhost 9000

echo "Stopping broker..."
kill $BROKER_PID 2>/dev/null

echo "Done!"
