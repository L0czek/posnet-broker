#!/bin/bash
# Example script showing how to use the POSNet broker

# Set environment variables for configuration
export POSNET_BROKER_PORT=9000
export POSNET_PRINTER_HOST=localhost
export POSNET_PRINTER_PORT=9100

# Start the broker (with transaction buffering enabled for better performance)
cargo run -- --broker-port $POSNET_BROKER_PORT \
    --printer-host $POSNET_PRINTER_HOST \
    --printer-port $POSNET_PRINTER_PORT \
    --transaction-buffering
