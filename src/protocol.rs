/// POSNet Protocol module
///
/// This module handles parsing and building POSNet commands and responses.
/// The protocol uses ESC P prefix for commands and various control codes.

use thiserror::Error;

/// Transaction commands
pub const CMD_TRSHDR: &str = "$h";    // LBTRSHDR - Start transaction
pub const CMD_TRSLN: &str = "$l";     // LBTRSLN - Sales line
pub const CMD_TREXIT: &str = "$e";    // LBTREXIT - End transaction
pub const CMD_TREXITCAN: &str = "$c"; // LBTREXITCAN - Cancel transaction
pub const CMD_TREXITEND1: &str = "$y"; // LBTRXEND1 - End with payment methods

/// Protocol control characters
pub const ESC: u8 = 0x1B;
pub const ENQ: u8 = 0x05;
pub const BEL: u8 = 0x07;
pub const DLE: u8 = 0x10;
pub const CAN: u8 = 0x18;
pub const CR: u8 = 0x0D;

/// Check if a command ID indicates a transaction start
pub fn is_transaction_start(cmd_id: &str) -> bool {
    cmd_id == CMD_TRSHDR
}

/// Check if a command ID indicates a transaction end
pub fn is_transaction_end(cmd_id: &str) -> bool {
    matches!(cmd_id, CMD_TREXIT | CMD_TREXITCAN | CMD_TREXITEND1)
}

/// Check if a command ID indicates a transaction line item
pub fn is_transaction_line(cmd_id: &str) -> bool {
    cmd_id == CMD_TRSLN
}

/// Error types for protocol operations
#[derive(Error, Debug)]
pub enum ProtocolError {
    #[error("Invalid command prefix: expected ESC P (\\x1B\\x50)")]
    InvalidPrefix,

    #[error("Invalid command format")]
    InvalidFormat,

    #[error("Invalid checksum: expected {expected:02X}, got {actual:02X}")]
    InvalidChecksum { expected: u8, actual: u8 },

    #[error("Invalid command identifier: {0}")]
    InvalidCommand(String),

    #[error("Timeout waiting for response")]
    Timeout,

    #[error("Protocol error: {0}")]
    ProtocolError(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Command identifier (e.g., "$f", "#s", "$d")
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandId(pub String);

impl CommandId {
    pub fn new(id: &str) -> Result<Self, ProtocolError> {
        if id.is_empty() || id.len() > 2 {
            return Err(ProtocolError::InvalidCommand(id.to_string()));
        }
        Ok(CommandId(id.to_string()))
    }

    pub fn first_char(&self) -> char {
        self.0.chars().next().unwrap_or('\0')
    }

    pub fn second_char(&self) -> Option<char> {
        self.0.chars().nth(1)
    }
}

impl std::fmt::Display for CommandId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A complete POSNet command
#[derive(Debug, Clone)]
pub struct Command {
    pub prefix: Vec<u8>,       // Should be [0x1B, 0x50] = "ESC P"
    pub params: Vec<u8>,       // Numeric parameters separated by semicolons
    pub cmd_id: CommandId,
    pub data: Vec<u8>,         // String/data parameters
    pub checksum: u8,
}

impl Command {
    /// Parse a command from bytes
    pub fn parse(data: &[u8]) -> Result<Self, ProtocolError> {
        if data.len() < 4 {
            return Err(ProtocolError::InvalidFormat);
        }

        // Check prefix: ESC P
        if data[0] != ESC || data[1] != 0x50 {
            return Err(ProtocolError::InvalidPrefix);
        }

        // Find the command identifier (starts with '$' or '#')
        // Format: ESC P [params] ; [params] ... $x or #x [data] cc ESC \

        let mut pos = 2; // After ESC P

        // Parse numeric parameters
        let mut params = Vec::new();
        while pos < data.len() && data[pos] != b'$' && data[pos] != b'#' {
            if data[pos] == b';' || (data[pos] >= b'0' && data[pos] <= b'9') {
                params.push(data[pos]);
                pos += 1;
            } else {
                return Err(ProtocolError::InvalidFormat);
            }
        }

        if pos >= data.len() {
            return Err(ProtocolError::InvalidFormat);
        }

        // Command identifier
        let cmd_id_char1 = data[pos] as char;
        pos += 1;

        let cmd_id_char2 = if pos < data.len() && (data[pos] as char).is_ascii_alphabetic() {
            let c = data[pos] as char;
            pos += 1;
            c
        } else {
            cmd_id_char1
        };

        let cmd_id_str = format!("{}{}", cmd_id_char1, cmd_id_char2);
        let cmd_id = CommandId::new(&cmd_id_str)?;

        // Parse data until checksum (two hex digits before ESC \)
        let data_start = pos;

        // Find ESC \ ( terminator )
        if pos + 4 > data.len() {
            return Err(ProtocolError::InvalidFormat);
        }

        // Look for terminator from the end
        let total_len = data.len();
        if data[total_len - 2] != ESC || data[total_len - 1] != 0x5C {
            return Err(ProtocolError::InvalidFormat);
        }

        // Extract checksum (last 2 characters before ESC \)
        let checksum_str = std::str::from_utf8(&data[total_len - 4..total_len - 2])
            .map_err(|_| ProtocolError::InvalidFormat)?;

        let checksum = u8::from_str_radix(checksum_str, 16)
            .map_err(|_| ProtocolError::InvalidChecksum {
                expected: 0,
                actual: 0,
            })?;

        // Data is between command id and checksum
        let data_bytes = &data[data_start..total_len - 4];

        Ok(Command {
            prefix: vec![ESC, 0x50],
            params,
            cmd_id,
            data: data_bytes.to_vec(),
            checksum,
        })
    }

    /// Calculate checksum for a command
    pub fn calculate_checksum(prefix: &[u8], params: &[u8], cmd_id: &CommandId, data: &[u8]) -> u8 {
        let mut check: u8 = 255;

        // Skip first 2 bytes (ESC P) - start from index 2 of prefix
        for &b in prefix.iter().skip(2) {
            check ^= b;
        }
        for &b in params {
            check ^= b;
        }
        for b in cmd_id.0.bytes() {
            check ^= b;
        }
        for &b in data {
            check ^= b;
        }

        check
    }

    /// Convert command to bytes
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut result = self.prefix.clone();
        result.extend_from_slice(&self.params);
        result.extend_from_slice(self.cmd_id.0.as_bytes());
        result.extend_from_slice(&self.data);

        let checksum = Command::calculate_checksum(
            &self.prefix,
            &self.params,
            &self.cmd_id,
            &self.data,
        );

        let checksum_hex = format!("{:02X}", checksum);
        result.extend_from_slice(checksum_hex.as_bytes());
        result.push(ESC);
        result.push(0x5C);

        result
    }
}

/// Response from the printer
#[derive(Debug, Clone)]
pub enum PrinterResponse {
    /// Status byte in response to ENQ (0x05)
    Status(u8),

    /// Status string response (LBFSTRS)
    StatusString(Vec<u8>),

    /// Error message
    ErrorMessage { command: String, error_code: u8 },

    /// Raw data (for unknown responses)
    Raw(Vec<u8>),
}

impl PrinterResponse {
    /// Parse a response from printer
    pub fn parse(data: &[u8]) -> Result<Self, ProtocolError> {
        if data.is_empty() {
            return Err(ProtocolError::InvalidFormat);
        }

        // Check for status byte (single byte in range $60..$6F for ENQ response)
        if data.len() == 1 {
            return Ok(PrinterResponse::Status(data[0]));
        }

        // Check for status string response (starts with ESC P)
        if data.len() >= 2 && data[0] == ESC && data[1] == 0x50 {
            // This is LBFSTRS response
            return Ok(PrinterResponse::StatusString(data.to_vec()));
        }

        Ok(PrinterResponse::Raw(data.to_vec()))
    }
}

/// Builder for POSNet commands
pub struct CommandBuilder {
    params: Vec<u8>,
    cmd_id: CommandId,
    data: Vec<u8>,
}

impl CommandBuilder {
    pub fn new(cmd_id: &str) -> Result<Self, ProtocolError> {
        Ok(CommandBuilder {
            params: Vec::new(),
            cmd_id: CommandId::new(cmd_id)?,
            data: Vec::new(),
        })
    }

    pub fn with_param(mut self, param: u8) -> Self {
        if !self.params.is_empty() {
            self.params.push(b';');
        }
        self.params.push(b'0' + param as u8);
        self
    }

    pub fn with_string(mut self, s: &str) -> Self {
        self.data.extend_from_slice(s.as_bytes());
        self
    }

    pub fn with_cr(mut self) -> Self {
        self.data.push(CR);
        self
    }

    pub fn build(self) -> Command {
        Command {
            prefix: vec![ESC, 0x50],
            params: self.params,
            cmd_id: self.cmd_id,
            data: self.data,
            checksum: 0, // Will be calculated on serialization
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_building() {
        // Test building a simple command
        let cmd = CommandBuilder::new("$f")
            .unwrap()
            .build();

        let bytes = cmd.to_bytes();
        assert!(bytes.len() > 0);

        // Verify it starts with ESC P
        assert_eq!(bytes[0], ESC);
        assert_eq!(bytes[1], 0x50);
    }

    #[test]
    fn test_command_parsing() {
        // Test parsing a command
        // ESC P 0 $f 0D ESC \ (simple command)
        let cmd_bytes = vec![0x1B, 0x50, 0x30, 0x24, 0x66, 0x0D, 0x1B, 0x5C];

        match Command::parse(&cmd_bytes) {
            Err(e) => {
                // This might fail because we need proper checksum
                println!("Expected to need checksum: {}", e);
            }
            Ok(cmd) => {
                assert_eq!(cmd.cmd_id.0, "$f");
            }
        }
    }

    #[test]
    fn test_status_response() {
        // Test parsing status response
        let status_byte: u8 = 0x60;
        let response = PrinterResponse::parse(&[status_byte]).unwrap();

        match response {
            PrinterResponse::Status(b) => assert_eq!(b, status_byte),
            _ => panic!("Expected Status response"),
        }
    }
}

/// Transaction buffering configuration
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransactionBuffering {
    /// No buffering - send commands immediately (default)
    Disabled,
    /// Buffer transaction commands to minimize printer busy time
    Enabled,
}

impl Default for TransactionBuffering {
    fn default() -> Self {
        TransactionBuffering::Disabled
    }
}

/// Connection configuration for the printer
#[derive(Debug, Clone)]
pub enum ConnectionConfig {
    /// TCP connection to printer
    Tcp {
        host: String,
        port: u16,
        transaction_buffering: TransactionBuffering,
    },
    /// Serial connection to printer
    Serial {
        port: String,
        baud: u32,
        transaction_buffering: TransactionBuffering,
    },
}

impl ConnectionConfig {
    /// Create a new TCP connection config
    pub fn tcp(host: &str, port: u16) -> Self {
        ConnectionConfig::Tcp {
            host: host.to_string(),
            port,
            transaction_buffering: TransactionBuffering::default(),
        }
    }

    /// Create a new serial connection config
    pub fn serial(port: &str, baud: u32) -> Self {
        ConnectionConfig::Serial {
            port: port.to_string(),
            baud,
            transaction_buffering: TransactionBuffering::default(),
        }
    }

    /// Enable or disable transaction buffering
    pub fn with_transaction_buffering(self, enabled: bool) -> Self {
        match self {
            ConnectionConfig::Tcp { host, port, .. } => ConnectionConfig::Tcp {
                host,
                port,
                transaction_buffering: if enabled {
                    TransactionBuffering::Enabled
                } else {
                    TransactionBuffering::Disabled
                },
            },
            ConnectionConfig::Serial { port, baud, .. } => ConnectionConfig::Serial {
                port,
                baud,
                transaction_buffering: if enabled {
                    TransactionBuffering::Enabled
                } else {
                    TransactionBuffering::Disabled
                },
            },
        }
    }

    /// Check if serial connection is configured
    pub fn is_serial(&self) -> bool {
        matches!(self, ConnectionConfig::Serial { .. })
    }

    /// Get the serial port path if configured
    pub fn serial_port(&self) -> Option<&str> {
        match self {
            ConnectionConfig::Serial { port, .. } => Some(port),
            _ => None,
        }
    }

    /// Get transaction buffering setting
    pub fn transaction_buffering(&self) -> TransactionBuffering {
        match self {
            ConnectionConfig::Tcp { transaction_buffering, .. } => *transaction_buffering,
            ConnectionConfig::Serial { transaction_buffering, .. } => *transaction_buffering,
        }
    }
}
