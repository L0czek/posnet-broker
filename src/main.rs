//! POSNet Printer Broker
//!
//! This broker allows sharing a single POSNet thermal printer between multiple
//! computers via TCP/IP. It manages the connection to the printer and ensures
//! each client receives the answer to its queries.
//!
//! # Protocol
//!
//! The POSNet protocol uses:
//! - ESC P ($1B $50) as command prefix
//! - Command identifiers like $f, #s, $d (first char is $ or #, second is letter)
//! - ESC \ ($1B $5C) as command terminator
//! - Two hex digits for checksum before terminator
//!
//! # Control Codes
//!
//! - ENQ ($05) - Request status
//! - DLE ($10) - Request status (always available)
//! - BEL ($07) - Bell sound
//! - CAN ($18) - Cancel current command
//!
//! # Examples
//!
//! Run with TCP connection to printer:
//! ```bash
//! posnet-broker --broker-port 9000 --printer-host 192.168.1.100 --printer-port 9100
//! ```
//!
//! Run with serial connection to printer:
//! ```bash
//! posnet-broker --broker-port 9000 --serial-port /dev/ttyUSB0 --serial-baud 9600
//! ```

mod protocol;
mod broker;
mod printer;

use clap::Parser;
use tracing::{info, error};
use crate::protocol::ConnectionConfig;

/// POSNet Printer Broker - Share a single thermal printer among multiple clients
#[derive(Parser, Debug)]
#[command(name = "posnet-broker")]
#[command(version = "0.1.0")]
#[command(about = "POSNet Printer Broker - Share a thermal printer among multiple clients", long_about = None)]
struct Args {
    /// Port for the broker to listen on
    #[arg(short, long, default_value = "9000")]
    broker_port: u16,

    /// Printer host (use with --printer-port for TCP connection)
    #[arg(short, long, default_value = "localhost")]
    printer_host: String,

    /// Printer port (use with --printer-host for TCP connection)
    #[arg(short, long, default_value = "9100")]
    printer_port: u16,

    /// Serial port device (use for serial connection to printer)
    #[arg(long)]
    serial_port: Option<String>,

    /// Serial port baud rate (use with --serial-port)
    #[arg(long, default_value = "9600")]
    serial_baud: u32,

    /// Enable transaction buffering to minimize printer busy time
    #[arg(long, default_value = "false")]
    transaction_buffering: bool,
}

#[tokio::main]
async fn main() {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = Args::parse();

    info!("POSNet Broker starting...");
    info!("Broker port: {}", args.broker_port);

    // Determine printer connection type
    let result = if let Some(serial_port) = args.serial_port {
        info!("Printer: serial port {} @ {} baud", serial_port, args.serial_baud);
        broker::run(args.broker_port, &ConnectionConfig::serial(&serial_port, args.serial_baud)
            .with_transaction_buffering(args.transaction_buffering)).await
    } else {
        info!("Printer: {}:{}", args.printer_host, args.printer_port);
        broker::run(args.broker_port, &ConnectionConfig::tcp(&args.printer_host, args.printer_port)
            .with_transaction_buffering(args.transaction_buffering)).await
    };

    match result {
        Ok(_) => info!("Broker finished"),
        Err(e) => {
            error!("Broker error: {}", e);
            std::process::exit(1);
        }
    }
}
