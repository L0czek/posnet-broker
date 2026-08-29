#!/bin/bash
# Cross-compilation script for Raspberry Pi 5 (ARM64)
# This script builds the posnet-broker binary for Raspberry Pi 5

set -e

echo "=== POSNet Broker Cross-Compilation for Raspberry Pi 5 ==="
echo "Target: aarch64-unknown-linux-gnu"
echo ""

# Check if rustup is available
if ! command -v rustup &> /dev/null; then
    echo "Error: rustup is not installed"
    echo "Install it with: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
    exit 1
fi

# Check if Docker is available (required for cross)
if ! command -v docker &> /dev/null; then
    echo "Error: Docker is not installed"
    echo "Install Docker: https://docs.docker.com/get-docker/"
    echo ""
    echo "Alternatively, build natively on Raspberry Pi:"
    echo "  1. Clone this repository to the Pi"
    echo "  2. Run: cargo build --release"
    exit 1
fi

# Check for cross tool
if ! command -v cross &> /dev/null; then
    echo "Installing cross..."
    cargo install cross --no-default-features
fi

# Add the target if not already present
if ! rustup target list --installed | grep -q "aarch64-unknown-linux-gnu"; then
    echo "Adding aarch64-unknown-linux-gnu target..."
    rustup target add aarch64-unknown-linux-gnu
    echo "✓ Target added"
else
    echo "✓ Target aarch64-unknown-linux-gnu already installed"
fi

echo ""

# Clean previous build
echo "Cleaning previous build..."
cargo clean

# Build with cross (uses Docker containers for cross-compilation)
echo "Building for Raspberry Pi 5 using cross..."
echo ""

cross build --target aarch64-unknown-linux-gnu --release

# Copy binary to current directory
BINARY_NAME="posnet-broker"
BINARY_PATH="target/aarch64-unknown-linux-gnu/release/$BINARY_NAME"

if [ -f "$BINARY_PATH" ]; then
    # Get version from Cargo.toml
    VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
    
    OUTPUT_NAME="${BINARY_NAME}-${VERSION}-rpi5"
    cp "$BINARY_PATH" "$OUTPUT_NAME"
    
    echo ""
    echo "✓ Build successful!"
    echo ""
    echo "Binary: $OUTPUT_NAME"
    echo "Size: $(du -h "$OUTPUT_NAME" | cut -f1)"
    file "$OUTPUT_NAME" | head -1
    echo ""
    echo "To transfer to Raspberry Pi:"
    echo "  scp $OUTPUT_NAME pi@<pi-ip>:/tmp/"
    echo ""
    echo "Then on Raspberry Pi:"
    echo "  sudo mv /tmp/$OUTPUT_NAME /usr/local/bin/posnet-broker"
    echo "  sudo chmod +x /usr/local/bin/posnet-broker"
    echo ""
    echo "To install as systemd service on Raspberry Pi:"
    echo "  sudo cp posnet-broker.service /etc/systemd/system/"
    echo "  sudo systemctl daemon-reload"
    echo "  sudo systemctl enable posnet-broker"
    echo "  sudo systemctl start posnet-broker"
else
    echo ""
    echo "✗ Build failed - binary not found at $BINARY_PATH"
    exit 1
fi
