#!/bin/bash
# Installation script for POSNet Printer Broker
# This script installs the broker as a systemd service

set -e

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

# Default configuration
BROKER_PORT="${POSNET_BROKER_PORT:-9000}"
PRINTER_HOST="${POSNET_PRINTER_HOST:-localhost}"
PRINTER_PORT="${POSNET_PRINTER_PORT:-9100}"
SERIAL_PORT="${POSNET_SERIAL_PORT:-}"
SERIAL_BAUD="${POSNET_SERIAL_BAUD:-9600}"
TRANSACTION_BUFFERING="${POSNET_TRANSACTION_BUFFERING:-true}"
PRINTER_USER="${POSNET_USER:-posnet}"

# Detect printer connection type
if [ -n "$SERIAL_PORT" ]; then
    PRINTER_TYPE="serial"
    PRINTER_ARG="--serial-port $SERIAL_PORT --serial-baud $SERIAL_BAUD"
else
    PRINTER_TYPE="tcp"
    PRINTER_ARG="--printer-host $PRINTER_HOST --printer-port $PRINTER_PORT"
fi

# Transaction buffering flag
if [ "$TRANSACTION_BUFFERING" = "true" ]; then
    TRANSACTION_BUFFERING_ARG="--transaction-buffering"
else
    TRANSACTION_BUFFERING_ARG=""
fi

echo -e "${GREEN}=== POSNet Printer Broker Installation ===${NC}"

# Check if running as root
if [ "$EUID" -ne 0 ]; then
    echo -e "${RED}Error: This script must be run as root${NC}"
    echo "Usage: sudo ./install.sh"
    exit 1
fi

# Check if posnet-broker binary exists
if [ ! -f "./target/release/posnet-broker" ]; then
    echo -e "${YELLOW}Binary not found at ./target/release/posnet-broker${NC}"
    echo -e "${YELLOW}Building release version...${NC}"
    cargo build --release
fi

if [ ! -f "./target/release/posnet-broker" ]; then
    echo -e "${RED}Error: Failed to build posnet-broker${NC}"
    exit 1
fi

echo -e "${GREEN}✓ Binary found${NC}"

# Create posnet user if it doesn't exist
if ! id "$PRINTER_USER" &>/dev/null; then
    echo -e "${GREEN}Creating user '$PRINTER_USER'...${NC}"
    useradd -r -s /bin/false "$PRINTER_USER"
    echo -e "${GREEN}✓ User created${NC}"
else
    echo -e "${GREEN}✓ User '$PRINTER_USER' already exists${NC}"
fi

# Copy binary to system location
echo -e "${GREEN}Installing binary to /usr/local/bin/...${NC}"
cp ./target/release/posnet-broker /usr/local/bin/
chmod +x /usr/local/bin/posnet-broker
echo -e "${GREEN}✓ Binary installed${NC}"

# Check if service file already exists
if [ -f "/etc/systemd/system/posnet-broker.service" ]; then
    echo -e "${YELLOW}Service file already exists at /etc/systemd/system/posnet-broker.service${NC}"
    read -p "Do you want to overwrite it? (y/N) " -n 1 -r
    echo
    if [[ ! $REPLY =~ ^[Yy]$ ]]; then
        echo -e "${YELLOW}Skipping service installation${NC}"
    else
        INSTALL_SERVICE=true
    fi
else
    INSTALL_SERVICE=true
fi

if [ "$INSTALL_SERVICE" = "true" ]; then
    # Create service file
    echo -e "${GREEN}Creating systemd service file...${NC}"
    
    # Get the absolute path to the service file
    SERVICE_FILE="/etc/systemd/system/posnet-broker.service"
    
    # Create the service file content
    cat > "$SERVICE_FILE" << EOF
[Unit]
Description=POSNet Printer Broker - Share a thermal printer among multiple clients
Documentation=https://github.com/yourorg/posnet-broker
After=network.target
Wants=network.target

[Service]
Type=simple
User=$PRINTER_USER
Group=$PRINTER_USER
ExecStart=/usr/local/bin/posnet-broker \\
    --broker-port $BROKER_PORT \\
    $PRINTER_ARG \\
    $TRANSACTION_BUFFERING_ARG
Restart=on-failure
RestartSec=5
StandardOutput=journal
StandardError=journal
SyslogIdentifier=posnet-broker

[Install]
WantedBy=multi-user.target
EOF

    chmod 644 "$SERVICE_FILE"
    echo -e "${GREEN}✓ Service file created at $SERVICE_FILE${NC}"

    # Reload systemd daemon
    echo -e "${GREEN}Reloading systemd daemon...${NC}"
    systemctl daemon-reload
    echo -e "${GREEN}✓ Daemon reloaded${NC}"

    # Enable the service
    echo -e "${GREEN}Enabling service...${NC}"
    systemctl enable posnet-broker
    echo -e "${GREEN}✓ Service enabled${NC}"

    # Start the service
    echo -e "${GREEN}Starting service...${NC}"
    systemctl start posnet-broker
    echo -e "${GREEN}✓ Service started${NC}"
fi

# Handle serial port permissions
if [ "$PRINTER_TYPE" = "serial" ]; then
    echo -e "${GREEN}Configuring serial port permissions...${NC}"
    
    # Find the serial port device group
    SERIAL_GROUP=""
    if [ -e "$SERIAL_PORT" ]; then
        SERIAL_GROUP=$(stat -c '%G' "$SERIAL_PORT" 2>/dev/null || echo "dialout")
    else
        SERIAL_GROUP="dialout"
    fi
    
    echo -e "${YELLOW}Adding user '$PRINTER_USER' to group '$SERIAL_GROUP'...${NC}"
    usermod -a -G "$SERIAL_GROUP" "$PRINTER_USER"
    echo -e "${GREEN}✓ Permissions configured${NC}"
fi

# Show service status
echo ""
echo -e "${GREEN}=== Installation Complete ===${NC}"
echo ""
echo -e "${GREEN}Service Status:${NC}"
systemctl status posnet-broker --no-pager
echo ""
echo -e "${GREEN}Service Logs:${NC}"
journalctl -u posnet-broker -n 10 --no-pager
echo ""
echo -e "${YELLOW}To view logs in real-time:${NC}"
echo "  journalctl -u posnet-broker -f"
echo ""
echo -e "${YELLOW}To check service status:${NC}"
echo "  systemctl status posnet-broker"
echo ""
echo -e "${YELLOW}To restart the service:${NC}"
echo "  systemctl restart posnet-broker"
echo ""
echo -e "${YELLOW}To stop the service:${NC}"
echo "  systemctl stop posnet-broker"
echo ""
echo -e "${YELLOW}To disable the service:${NC}"
echo "  systemctl disable posnet-broker"
